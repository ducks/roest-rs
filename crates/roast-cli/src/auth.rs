//! CLI credential input and persistence. Verification uses the read-only library.
mod connect;
mod storage;
use crate::{Format, output};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use roest_client::Api;
use serde_json::json;
use std::{
    env, fs,
    io::{self, IsTerminal, Read, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use storage::Storage;
use zeroize::Zeroizing;

const SETTINGS: &str = "https://connect.roestcoffee.com/settings/api";

#[derive(Subcommand)]
pub enum Auth {
    /// Clear the selected local credential without server-side revocation
    Logout,
    /// Verify and save a bearer credential or sign in with --connect
    Login {
        /// Interactive ROEST Connect password login with optional one-time code
        #[arg(long, conflicts_with_all = ["open", "stdin"])]
        connect: bool,
        #[command(flatten)]
        target: Target,
        /// Open ROEST Connect API settings in the desktop browser
        #[arg(long, conflicts_with = "stdin")]
        open: bool,
        /// Read a credential from a pipe or redirected file, never a terminal
        #[arg(long)]
        stdin: bool,
    },
    /// Check local configuration, or verify access with --roast or --machine
    Status {
        #[command(flatten)]
        target: Target,
    },
}

#[derive(Args)]
pub struct Target {
    /// Verify access to one known roast without requesting telemetry
    #[arg(long, conflicts_with = "machine")]
    roast: Option<u64>,
    /// Verify access to a nonempty first page of machine summaries
    #[arg(long)]
    machine: Option<u64>,
}

impl Target {
    async fn verify(&self, api: &Api) -> Result<()> {
        if let Some(id) = self.roast {
            api.roast(id).await?;
        } else if let Some(id) = self.machine {
            let page = api.logs(id, None).await?.value;
            let expected = id.to_string();
            ensure!(
                !page.results.is_empty(),
                "no visible roasts for this machine, try --roast ID"
            );
            ensure!(
                page.results
                    .into_iter()
                    .all(|log| log.normalize().machine_id == expected),
                "unexpected machine in listing"
            );
        } else {
            bail!("specify --roast ID or --machine ID");
        }
        Ok(())
    }

    fn login_target(&self, piped: bool) -> Result<Self> {
        if self.roast.is_some() || self.machine.is_some() {
            return Ok(Self {
                roast: self.roast,
                machine: self.machine,
            });
        }
        if let Ok(value) = env::var("ROEST_MACHINE") {
            return Ok(Self {
                machine: Some(value.parse().context("invalid ROEST_MACHINE")?),
                roast: None,
            });
        }
        ensure!(
            !piped && io::stdin().is_terminal(),
            "specify --roast ID or --machine ID for verification"
        );
        eprint!("Known roast ID for verification: ");
        io::stderr().flush()?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        Ok(Self {
            roast: Some(line.trim().parse().context("expected a numeric roast ID")?),
            machine: None,
        })
    }
}

fn token_path() -> Result<PathBuf> {
    if let Some(file) = env::var_os("ROEST_TOKEN_FILE") {
        ensure!(!file.is_empty(), "ROEST_TOKEN_FILE is empty");
        return Ok(file.into());
    }
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".config"))
        })
        .context("set ROEST_TOKEN_FILE, XDG_CONFIG_HOME or HOME")?;
    Ok(config.join("roest/auth"))
}

/// CLI-only fallback. Library callers retain explicit control over file access.
pub fn client() -> Result<Api> {
    Storage::select(false)?.read()
}

fn read_secret(piped: bool, open: bool) -> Result<Zeroizing<String>> {
    if piped {
        ensure!(
            !io::stdin().is_terminal(),
            "--stdin requires a pipe or redirected file"
        );
        let mut secret = Zeroizing::new(String::new());
        io::stdin().take(16385).read_to_string(&mut secret)?;
        ensure!(secret.len() <= 16384, "credential input too long");
        return Ok(secret);
    }
    ensure!(
        io::stdin().is_terminal(),
        "use --stdin with a pipe or redirected file"
    );
    eprintln!("ROEST Connect API settings: {SETTINGS}");
    if open
        && !Command::new("xdg-open")
            .arg(SETTINGS)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    {
        eprintln!("Open the URL above in your browser.");
    }
    Ok(Zeroizing::new(rpassword::prompt_password(
        "Bearer token (hidden, never enter your account password): ",
    )?))
}

fn save_private(path: &Path, token: &str) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)?;
    match fs::symlink_metadata(path) {
        Ok(meta) => ensure!(
            meta.is_file() && meta.permissions().mode() & 0o077 == 0,
            "refusing to replace a symlink, non-regular file or shared credential file"
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))?;
    writeln!(file, "{token}")?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

async fn verify_and_save(
    storage: &Storage,
    secret: &str,
    verify: impl AsyncFnOnce(&Api) -> Result<()>,
) -> Result<()> {
    let api = Api::from_session(secret)?;
    verify(&api).await?;
    storage.save(secret.trim())
}

pub async fn run(command: &Auth, fmt: Format) -> Result<()> {
    let storage = Storage::select(matches!(command, Auth::Login { .. }))?;
    let source = storage.source();
    let mut expires_at = None;
    let state = match command {
        Auth::Logout => {
            storage.clear()?;
            "local credential removed"
        }
        Auth::Login {
            connect,
            target,
            open,
            stdin,
        } => {
            let check = target.login_target(*stdin)?;
            let secret = if *connect {
                connect::login().await?
            } else {
                read_secret(*stdin, *open)?
            };
            verify_and_save(&storage, &secret, async |api| check.verify(api).await).await?;
            if env::var_os("ROEST_TOKEN").is_some() {
                eprintln!("ROEST_TOKEN overrides the saved file. Unset it to use this login.");
            }
            "verified and saved"
        }
        Auth::Status { target } => {
            let api = storage.read()?;
            expires_at = api.expires_at();
            if target.roast.is_some() || target.machine.is_some() {
                target.verify(&api).await?;
                "verified"
            } else {
                "configured, unchecked"
            }
        }
    };
    output(
        fmt,
        vec![json!({"status":state,"source":source,"expires_at":expires_at})],
        true,
        || {
            println!("ROEST {state} ({source})");
            if let Some(t) = expires_at.and_then(|t| chrono::DateTime::from_timestamp(t, 0)) {
                println!("Expires {t}");
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[tokio::test]
    async fn only_verified_credentials_can_replace_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("roest/auth");
        let storage = Storage::File(path.clone());
        verify_and_save(&storage, "mock-first\n", async |_| Ok(()))
            .await
            .unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(
            path.parent()
                .unwrap()
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let previous = fs::read(&path).unwrap();
        let err = verify_and_save(&storage, "mock-second", async |_| {
            Err(roest_client::Error::AccessDenied(401).into())
        })
        .await
        .unwrap_err();
        assert!(!err.to_string().contains("mock-second"));
        assert!(previous == fs::read(&path).unwrap());
        verify_and_save(&storage, "mock-third", async |_| Ok(()))
            .await
            .unwrap();
        assert!(previous != fs::read(&path).unwrap());
        Api::from_token_file(&path).unwrap();
        let link = tmp.path().join("link");
        symlink(&path, &link).unwrap();
        assert!(save_private(&link, "mock-fourth").is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(save_private(&path, "mock-fifth").is_err());
    }
}
