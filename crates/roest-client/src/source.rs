//! Ingestion interfaces and ROEST implementations.
use crate::{Api, Capture, Error, Record, RoastQuery, Selection};
pub use roast_core::source::*;
use std::path::PathBuf;

impl ImportedRecord for Capture {
    fn record(&self) -> Record<'_> {
        self.record()
    }
    fn originals(&self) -> impl Iterator<Item = (&str, &[u8])> {
        [
            ("log.json", self.log.as_slice()),
            ("points.json", self.points.as_slice()),
        ]
        .into_iter()
    }
}
fn discovery(s: Selection) -> Discovery {
    Discovery {
        roasts: s.roasts,
        truncated: s.truncated,
        original_pages: s.raw_pages,
    }
}
fn numeric(id: &str) -> Result<u64, Error> {
    id.parse()
        .map_err(|_| Error::InvalidSelection("expected a numeric log ID"))
}
impl Source for Api {
    type Query = RoastQuery;
    type Item = Capture;
    type Error = Error;
    fn namespace(&self) -> &str {
        "roest"
    }
    async fn discover(&self, q: &RoastQuery) -> Result<Discovery, Error> {
        q.list(self).await.map(discovery)
    }
    async fn import(&self, id: &str) -> Result<Capture, Error> {
        Capture::fetch(self, numeric(id)?).await
    }
}
/// A raw directory shares identities with the corresponding live source.
pub struct Replay(pub PathBuf);
impl Source for Replay {
    type Query = RoastQuery;
    type Item = Capture;
    type Error = Error;
    fn namespace(&self) -> &str {
        "roest"
    }
    async fn discover(&self, q: &RoastQuery) -> Result<Discovery, Error> {
        q.replay(&self.0).await.map(discovery)
    }
    async fn import(&self, id: &str) -> Result<Capture, Error> {
        Capture::replay(&self.0, numeric(id)?)
    }
}

#[cfg(feature = "sqlite")]
impl Destination for crate::dataset::Store {
    type Error = anyhow::Error;
    fn save(&mut self, source: &str, item: &impl ImportedRecord) -> anyhow::Result<Change> {
        if source != "roest" {
            return Destination::save(self.journal_mut(), source, item);
        }
        let mut docs = item.originals();
        let (Some(("log.json", log)), Some(("points.json", points)), None) =
            (docs.next(), docs.next(), docs.next())
        else {
            anyhow::bail!("invalid ROEST documents")
        };
        let record = item.record();
        let capture = Capture::from_raw(numeric(&record.roast.id)?, log.to_vec(), points.to_vec())?;
        capture.check_summary(record.roast)?;
        self.journal_mut()
            .save_checked("", record.roast, capture.record(), log, points, None)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[derive(Default)]
    struct Sink(usize);
    impl Destination for Sink {
        type Error = std::convert::Infallible;
        fn save(
            &mut self,
            source: &str,
            item: &impl ImportedRecord,
        ) -> Result<Change, Self::Error> {
            assert_eq!(source, "roest");
            assert_eq!(item.originals().count(), 2);
            self.0 += 1;
            Ok(Change::Inserted)
        }
    }
    #[cfg(all(feature = "artisan", feature = "sqlite"))]
    #[tokio::test]
    async fn selected_artisan_file_in_shared_journal() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.alog");
        let bytes = br#"{"title":"Example","mode":"C","timex":[0,30,60,90],
            "temp1":[190,180,175,180],"temp2":[135,100,107,114],
            "timeindex":[0,1,2,0,0,0,3,0],"roastepoch":1700000000}"#;
        fs::write(&path, bytes)?;
        let src = roast_formats::artisan::Profiles(vec![path.clone(), path.clone()]);
        let selected = src.discover(&()).await?.roasts;
        assert_eq!(selected.len(), 1);
        let mut db = crate::dataset::Store::open(&dir.path().join("journal.db"))?;
        assert_eq!(sync(&src, &selected, &mut db).await?.inserted, 1);
        assert_eq!(sync(&src, &selected, &mut db).await?.unchanged, 1);
        let entry = db
            .journal_mut()
            .get("artisan", &selected[0].id, None)?
            .unwrap();
        assert_eq!(entry.samples.len(), 4);
        assert_eq!(entry.documents()?["original.alog"], bytes);
        assert!(db.journal_mut().list("", None)?.is_empty());
        fs::write(path, b"changed")?;
        assert!(sync(&src, &selected, &mut db).await.is_err());
        Ok(())
    }
    #[tokio::test]
    async fn explicit_replay_selection() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join("2.json"),
            include_bytes!("../tests/fixtures/log.json"),
        )
        .unwrap();
        fs::write(tmp.path().join("2-points.json"), br#"[{"msec":0,"bt":20}]"#).unwrap();
        let source = Replay(tmp.path().into());
        let mut rows = source.discover(&RoastQuery::new(1)).await.unwrap().roasts;
        let mut sink = Sink::default();
        assert!(sync(&source, &[], &mut sink).await.is_err());
        rows.push(rows[0].clone());
        assert_eq!(sync(&source, &rows, &mut sink).await.unwrap().inserted, 1);
        #[cfg(feature = "sqlite")]
        {
            let mut db = crate::dataset::Store::open(&tmp.path().join("roasts.sqlite")).unwrap();
            assert_eq!(sync(&source, &rows, &mut db).await.unwrap().inserted, 1);
            assert_eq!(sync(&source, &rows, &mut db).await.unwrap().unchanged, 1);
            assert_eq!(
                db.capture(2).unwrap().unwrap().points,
                br#"[{"msec":0,"bt":20}]"#
            );
            let mut neutral = roast_store::Store::open(std::path::Path::new(":memory:")).unwrap();
            assert_eq!(
                sync(&source, &rows, &mut neutral).await.unwrap().inserted,
                1
            );
            assert_eq!(
                sync(&source, &rows, &mut neutral).await.unwrap().unchanged,
                1
            );
            let entry = neutral.get("roest", "2", Some(1)).unwrap().unwrap();
            let docs = entry.documents().unwrap();
            assert_eq!(docs["points.json"], br#"[{"msec":0,"bt":20}]"#);
            assert_eq!(
                docs["log.json"],
                include_bytes!("../tests/fixtures/log.json")
            );
        }
        rows[0].machine_id = "other".into();
        assert!(matches!(
            sync(&source, &rows, &mut sink).await,
            Err(SyncError::Mismatch)
        ));
        assert_eq!(sink.0, 1);
    }
}
