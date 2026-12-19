use crate::Error;
use crate::adapter::{Log, Page, Point};
type Result<T> = std::result::Result<T, Error>;
use reqwest::{
    Client, Url,
    header::{ACCEPT, AUTHORIZATION, HeaderValue},
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{env, fs, os::unix::fs::PermissionsExt, path::Path, time::Duration};

pub struct Response<T> {
    pub raw: Vec<u8>,
    pub value: T,
}
impl<T: DeserializeOwned> Response<T> {
    pub fn parse(raw: Vec<u8>) -> Result<Self> {
        let value = serde_json::from_slice(&raw).map_err(|e| Error::Decode {
            line: e.line(),
            column: e.column(),
        })?;
        Ok(Self { raw, value })
    }
}
/// Reusable asynchronous client. Clones share the connection pool.
#[derive(Clone)]
pub struct Api {
    client: Client,
    base: Url,
    auth: HeaderValue,
    expires_at: Option<i64>,
}
impl Api {
    /// Read ROEST_TOKEN first, then ROEST_TOKEN_FILE if unset.
    pub fn from_env() -> Result<Self> {
        match env::var("ROEST_TOKEN") {
            Ok(s) => Self::from_token(&s),
            Err(env::VarError::NotUnicode(_)) => Err(Error::InvalidToken),
            Err(env::VarError::NotPresent) => {
                Self::from_token_file(env::var_os("ROEST_TOKEN_FILE").ok_or(Error::MissingToken)?)
            }
        }
    }
    /// Use a private regular file containing a single token.
    pub fn from_token_file(path: impl AsRef<Path>) -> Result<Self> {
        let file = fs::File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.permissions().mode() & 0o077 != 0 {
            return Err(Error::TokenPermissions);
        }
        Self::from_session(&std::io::read_to_string(file)?)
    }
    /// Accept a plain token or a CLI session containing an absolute Unix expiry.
    pub fn from_session(value: &str) -> Result<Self> {
        if !value.trim_start().starts_with('{') {
            return Self::from_token(value);
        }
        #[derive(serde::Deserialize)]
        struct Session<'a> {
            access_token: &'a str,
            expires_at: i64,
        }
        let session: Session = serde_json::from_str(value).map_err(|_| Error::InvalidToken)?;
        let mut api = Self::from_token(session.access_token)?;
        api.expires_at = Some(session.expires_at);
        api.check_expiry()?;
        Ok(api)
    }
    /// Unix timestamp, when returned by the login service.
    pub fn expires_at(&self) -> Option<i64> {
        self.expires_at
    }
    fn check_expiry(&self) -> Result<()> {
        if self
            .expires_at
            .is_some_and(|t| t <= chrono::Utc::now().timestamp())
        {
            return Err(Error::Expired);
        }
        Ok(())
    }
    /// Use a caller-provided token without changing process-wide variables.
    pub fn from_token(token: &str) -> Result<Self> {
        Self::new("https://api.roestcoffee.com/", token)
    }
    fn new(origin: &str, token: &str) -> Result<Self> {
        let token = token.trim();
        if token.is_empty() || token.contains(char::is_whitespace) {
            return Err(Error::InvalidToken);
        }
        let mut auth =
            HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| Error::InvalidToken)?;
        auth.set_sensitive(true);
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| Error::Initialization)?;
        Ok(Self {
            client,
            base: Url::parse(origin).map_err(|_| Error::Initialization)?,
            auth,
            expires_at: None,
        })
    }
    async fn get<T: DeserializeOwned>(&self, url: Url) -> Result<Response<T>> {
        for attempt in 0..3 {
            self.check_expiry()?;
            let mut wait = Duration::from_millis(300 << attempt);
            let response = self
                .client
                .get(url.clone())
                .header(AUTHORIZATION, self.auth.clone())
                .header(ACCEPT, "application/json; version=1.0")
                .send()
                .await;
            if let Ok(r) = response {
                let status = r.status();
                if status.is_success() {
                    if let Ok(b) = r.bytes().await {
                        let secret = &self.auth.as_bytes()[7..];
                        if b.windows(secret.len()).any(|w| w == secret) {
                            return Err(Error::CredentialReflection);
                        }
                        return Response::parse(b.to_vec());
                    }
                } else {
                    match status.as_u16() {
                        401 | 403 => return Err(Error::AccessDenied(status.as_u16())),
                        429 | 500..=599 => {
                            if attempt == 2 {
                                return Err(if status.as_u16() == 429 {
                                    Error::RateLimited
                                } else {
                                    Error::Http(status.as_u16())
                                });
                            }
                            if let Some(seconds) = r
                                .headers()
                                .get("retry-after")
                                .and_then(|h| h.to_str().ok()?.parse::<u64>().ok())
                            {
                                if seconds > 30 {
                                    return Err(if status.as_u16() == 429 {
                                        Error::RateLimited
                                    } else {
                                        Error::Http(status.as_u16())
                                    });
                                }
                                wait = Duration::from_secs(seconds);
                            }
                        }
                        _ => return Err(Error::Http(status.as_u16())),
                    }
                }
            }
            if attempt < 2 {
                tokio::time::sleep(wait).await;
            }
        }
        Err(Error::Transport)
    }
    fn endpoint(&self, path: &str) -> Result<Url> {
        self.base.join(path).map_err(|_| Error::Initialization)
    }
    // Only follow exact canonical links observed in ROEST logs. Comparing the
    // original string also rejects path normalization, queries and userinfo.
    async fn linked_object(
        &self,
        link: &str,
        collection: &str,
        expected: Option<u64>,
    ) -> Result<Response<Value>> {
        let id = link
            .strip_suffix('/')
            .and_then(|p| p.rsplit('/').next())
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(Error::InvalidLink)?;
        let url = self.endpoint(&format!("{collection}/{id}/"))?;
        if link != url.as_str() {
            return Err(Error::InvalidLink);
        }
        if expected.is_some_and(|expected| expected != id) {
            return Err(Error::Mismatch);
        }
        let response: Response<Value> = self.get(url).await?;
        if response.value["id"].as_u64() != Some(id) {
            return Err(Error::Mismatch);
        }
        Ok(response)
    }

    /// Fetch one explicitly configured inventory or cupping collection.
    /// The raw response is retained. Links in a response are never followed.
    pub async fn collection(
        &self,
        path: &crate::resources::CollectionPath,
    ) -> Result<Response<crate::resources::Collection>> {
        self.get(self.endpoint(path.path())?).await
    }

    /// Explicitly request the machine linked by this log. No enumeration.
    ///
    /// The link is observed in real logs. The response shape is provisional:
    /// only an object with a matching numeric ID is accepted. Retain the raw
    /// body privately, since machine settings can contain sensitive metadata.
    pub async fn machine_for(&self, log: &Log) -> Result<Response<Value>> {
        self.linked_object(&log.machine, "machines", None).await
    }

    /// Request the linked profile only if a link exists. For the profile
    /// recorded at roast time use [Log::profile_snapshot] instead.
    ///
    /// Uses the same provisional response checks as [Api::machine_for].
    /// No link means no request, even if the snapshot has an ID.
    ///
    /// ```no_run
    /// use roest_rs::{Api, Error};
    /// async fn profile(api:&Api, id:u64) -> Result<(), Error> {
    ///     let log=api.roast(id).await?.value;
    ///     if let Some(profile)=api.profile_for(&log).await? {
    ///         let _original_bytes=profile.raw;
    ///     }
    ///     Ok(())
    /// }
    /// ```
    pub async fn profile_for(&self, log: &Log) -> Result<Option<Response<Value>>> {
        let Some(link) = log.meta.profile.as_deref() else {
            return Ok(None);
        };
        let expected = log.profile_snapshot().and_then(|s| s.id);
        self.linked_object(link, "profiles", expected)
            .await
            .map(Some)
    }

    /// Read one page. Pass None initially, then the preceding page’s next link.
    pub async fn logs(&self, machine: u64, next: Option<&str>) -> Result<Response<Page>> {
        let url = if let Some(next) = next {
            let u = Url::parse(next).map_err(|_| Error::Pagination)?;
            if u.origin() != self.base.origin()
                || u.path() != "/logs/"
                || !u.username().is_empty()
                || u.password().is_some()
                || u.fragment().is_some()
            {
                return Err(Error::Pagination);
            }
            let pairs = u.query_pairs().collect::<Vec<_>>();
            for (key, value) in [
                ("machine", machine.to_string()),
                ("event_flags", "36".into()),
            ] {
                if !pairs
                    .iter()
                    .filter(|(k, _)| k == key)
                    .map(|(_, v)| v.as_ref())
                    .eq([value.as_str()])
                {
                    return Err(Error::Pagination);
                }
            }
            u
        } else {
            self.endpoint(&format!("logs/?event_flags=36&machine={machine}"))?
        };
        self.get(url).await
    }
    pub async fn roast(&self, id: u64) -> Result<Response<Log>> {
        let r: Response<Log> = self.get(self.endpoint(&format!("logs/{id}/"))?).await?;
        if r.value.id != id {
            return Err(Error::Mismatch);
        }
        Ok(r)
    }
    pub async fn datapoints(&self, id: u64) -> Result<Response<Vec<Point>>> {
        self.get(self.endpoint(&format!("datapoints/?page_size=all&log={id}"))?)
            .await
    }
}
#[cfg(test)]
mod tests;
