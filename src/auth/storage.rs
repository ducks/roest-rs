//! Resolve exactly one credential source. Keyring failures never fall back to disk.
use super::*;

pub(super) enum Storage {
    File(PathBuf),
    Keyring(String),
    Environment,
    ApiKey,
}

impl Storage {
    pub fn select(write: bool) -> Result<Self> {
        if Api::api_key_configured() {
            ensure!(!write, "unset API key settings before bearer login");
            return Ok(Self::ApiKey);
        }
        let account = env::var_os("ROEST_ACCOUNT")
            .unwrap_or_default()
            .into_string()
            .map_err(|_| anyhow::anyhow!("invalid ROEST_ACCOUNT"))?;
        let keyring = match env::var("ROEST_KEYRING").as_deref() {
            Ok("1") => true,
            Ok("0") | Err(env::VarError::NotPresent) => false,
            _ => bail!("ROEST_KEYRING must be 0 or 1"),
        };
        if !account.is_empty() || keyring {
            ensure!(
                env::var_os("ROEST_TOKEN").is_none() && env::var_os("ROEST_TOKEN_FILE").is_none(),
                "unset ROEST_TOKEN and ROEST_TOKEN_FILE when selecting an account or keyring"
            );
        }
        ensure!(
            account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
            "invalid ROEST_ACCOUNT"
        );
        if keyring {
            return Ok(Self::Keyring(if account.is_empty() {
                "default".into()
            } else {
                format!("named-{account}")
            }));
        }
        if !write && env::var_os("ROEST_TOKEN").is_some() {
            return Ok(Self::Environment);
        }
        let mut path = token_path()?;
        if !account.is_empty() {
            path.set_file_name(format!("auth-{account}"));
        }
        Ok(Self::File(path))
    }
    pub fn source(&self) -> &'static str {
        match self {
            Self::ApiKey => "API key",
            Self::File(_) => "file",
            Self::Keyring(_) => "keyring",
            Self::Environment => "ROEST_TOKEN",
        }
    }
    pub fn read(&self) -> Result<Api> {
        match self {
            Self::ApiKey | Self::Environment => Ok(Api::from_env()?),
            Self::File(path) => {
                ensure!(
                    path.try_exists()?,
                    "run roest auth login or set ROEST_TOKEN_FILE or ROEST_TOKEN"
                );
                Ok(Api::from_token_file(path)?)
            }
            Self::Keyring(name) => {
                let bytes = Zeroizing::new(keyring(name, "lookup", None)?);
                Ok(Api::from_session(
                    std::str::from_utf8(&bytes).context("invalid keyring entry")?,
                )?)
            }
        }
    }
    pub fn save(&self, value: &str) -> Result<()> {
        match self {
            Self::File(path) => save_private(path, value),
            Self::Keyring(name) => {
                keyring(name, "store", Some(value))?;
                Ok(())
            }
            Self::ApiKey => bail!("manage API keys outside the local login store"),
            Self::Environment => bail!("cannot write an environment variable"),
        }
    }
    pub fn clear(&self) -> Result<()> {
        match self {
            Self::ApiKey => bail!("manage API keys outside the local login store"),
            Self::Environment => bail!("unset ROEST_TOKEN in your shell"),
            Self::Keyring(name) => {
                keyring(name, "clear", None)?;
                Ok(())
            }
            Self::File(path) => {
                ensure!(
                    env::var_os("ROEST_TOKEN_FILE").is_none(),
                    "manage your explicit ROEST_TOKEN_FILE directly, or unset it for default logout"
                );
                let meta = fs::symlink_metadata(path)?;
                ensure!(
                    meta.is_file() && meta.permissions().mode() & 0o077 == 0,
                    "refusing to delete a shared file or symlink"
                );
                fs::remove_file(path)?;
                Ok(())
            }
        }
    }
}

fn keyring(account: &str, action: &str, value: Option<&str>) -> Result<Vec<u8>> {
    let mut cmd = Command::new("secret-tool");
    cmd.arg(action);
    if value.is_some() {
        cmd.arg("--label=roest-rs");
    }
    let mut child = cmd
        .args(["application", "roest-rs", "account", account])
        .stdin(if value.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("cannot start secret-tool")?;
    if let Some(secret) = value {
        child
            .stdin
            .take()
            .context("missing keyring input")?
            .write_all(secret.as_bytes())?;
    }
    let result = child.wait_with_output()?;
    ensure!(
        result.status.success(),
        "keyring operation failed, check the selected account and Secret Service"
    );
    Ok(result.stdout)
}
