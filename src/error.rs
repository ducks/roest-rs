/// Errors from client operations and replay. Diagnostics exclude HTTP bodies.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("set ROEST_TOKEN_FILE or ROEST_TOKEN")]
    MissingToken,
    #[error("session expired, run roest auth login again")]
    Expired,
    #[error(
        "invalid or conflicting API key configuration, check credential sources and header settings"
    )]
    KeyConfiguration,
    #[error("expected a single credential without whitespace")]
    InvalidToken,
    #[error("use a private regular token file (chmod 600)")]
    TokenPermissions,
    #[error("ROEST access denied ({0}). Check permissions or replace the expired token.")]
    AccessDenied(u16),
    #[error("ROEST returned HTTP {0}")]
    Http(u16),
    #[error("ROEST rate limit reached (429), retry later")]
    RateLimited,
    #[error("ROEST request failed after retries. Check connectivity and timeouts.")]
    Transport,
    #[error("could not initialize ROEST client")]
    Initialization,
    #[error("unexpected JSON at line {line}, column {column}")]
    Decode { line: usize, column: usize },
    #[error("credential reflected in response")]
    CredentialReflection,
    #[error("invalid ROEST resource link")]
    InvalidLink,
    #[error("unsafe or inconsistent pagination")]
    Pagination,
    #[error("response does not match the requested record or machine")]
    Mismatch,
    #[error("expected an events array in the roast log")]
    InvalidEvents,
    #[error("invalid selection: {0}")]
    InvalidSelection(&'static str),
    #[error("ambiguous batch {0}")]
    AmbiguousBatch(u64),
    #[error("incomplete batch range, check filters and page limit")]
    IncompleteRange,
    #[error("local file error: {0}")]
    Io(#[from] std::io::Error),
}
