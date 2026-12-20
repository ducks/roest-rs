//! Source-independent coffee roasting file formats.
#[cfg(feature = "artisan")]
pub mod artisan;
#[cfg(feature = "tables")]
mod formats;
#[cfg(feature = "tables")]
pub use formats::{ndjson, write_tables};

#[cfg(all(test, feature = "artisan", feature = "tables"))]
mod tests {
    use super::*;
    #[test]
    fn artisan_to_analysis_and_tables_without_a_machine_client() {
        let raw=br#"{"title":"Synthetic","mode":"C","timex":[0,30,60],"temp1":[180,181,183],"temp2":[120,125,132],"timeindex":[0,0,0,0,0,0,2,0],"roastepoch":1000}"#;
        let imported = artisan::Imported::from_alog(raw.to_vec()).unwrap();
        let record = imported.record();
        let analysis = roast_analysis::analyze(record, 30000).unwrap();
        assert_eq!(analysis.drop.unwrap().rise_per_minute, Some(14.));
        let mut files = std::collections::BTreeMap::new();
        write_tables(&[record], |name, data| {
            files.insert(name.to_owned(), data.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(files.len(), 6);
        assert!(files["samples.parquet"].starts_with(b"PAR1"));
        let rows = std::str::from_utf8(&files["samples.ndjson"]).unwrap();
        assert_eq!(rows.lines().count(), 3);
        let first: serde_json::Value = serde_json::from_str(rows.lines().next().unwrap()).unwrap();
        assert_eq!(first["roast_id"], record.roast.id);
        assert_eq!(
            artisan::convert(record, imported.scale)
                .unwrap()
                .profile
                .temp2,
            vec![120., 125., 132.]
        );
    }
}
