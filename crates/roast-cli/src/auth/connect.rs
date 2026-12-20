//! Interactive compatibility with the observed ROEST Connect login request.
//! Keep the password grant out of the reusable read-only API and its retry loop.
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, header, redirect, retry};
use serde::{Deserialize, Serialize};
use std::{
    env,
    io::{self, IsTerminal},
    time::Duration,
};
use zeroize::Zeroizing;

const TOKEN_URL: &str = "https://api.roestcoffee.com/o/token/";

#[derive(Serialize)]
struct Grant<'a> {
    grant_type: &'static str,
    username: &'a str,
    password: &'a str,
    otp: &'a str,
    client_id: &'a str,
}

// Intentionally ignore other fields, including any refresh token.
#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    token_type: Option<String>,
    expires_in: Option<u64>,
}

fn prompt(message: &str) -> Result<Zeroizing<String>> {
    Ok(Zeroizing::new(rpassword::prompt_password(message)?))
}

pub(super) async fn login() -> Result<Zeroizing<String>> {
    ensure!(
        io::stdin().is_terminal(),
        "Connect login requires an interactive terminal"
    );
    eprintln!("Signing in to ROEST Connect at {TOKEN_URL}. All inputs are hidden.");
    let client_id = match env::var("ROEST_CLIENT_ID") {
        Ok(id) => Zeroizing::new(id),
        Err(env::VarError::NotPresent) => prompt("OAuth client ID: ")?,
        Err(_) => bail!("invalid ROEST_CLIENT_ID"),
    };
    ensure!(
        !client_id.trim().is_empty(),
        "a ROEST client ID is required"
    );
    let username = prompt("ROEST Connect username: ")?;
    ensure!(!username.trim().is_empty(), "a username is required");
    let password = prompt("Password: ")?;
    ensure!(!password.is_empty(), "a password is required");
    let otp = prompt("One-time code (Enter if unused): ")?;
    let grant = Grant {
        grant_type: "password",
        username: username.trim(),
        password: &password,
        otp: otp.trim(),
        client_id: client_id.trim(),
    };
    exchange(TOKEN_URL, &grant).await
}

// Only the fixed endpoint above is reachable outside this module's tests.
async fn exchange(url: &str, grant: &Grant<'_>) -> Result<Zeroizing<String>> {
    let client = Client::builder()
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .context("cannot initialize Connect login")?;
    let body = serde_json::to_vec(grant).context("could not encode login request")?;
    let mut response = client
        .post(url)
        .header(header::ACCEPT, "application/json, text/plain, */*")
        .header(header::CONTENT_TYPE, "application/json")
        // The observed request sends the bare scheme without a saved token.
        .header(header::AUTHORIZATION, "Bearer")
        .body(body)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Connect login request failed"))?;
    match response.status().as_u16() {
        200..=299 => {}
        400 | 401 | 403 => bail!(
            "Connect rejected login. Check the client ID, username, password and one-time code."
        ),
        429 => bail!("Connect rate limit reached. Try again later."),
        status => bail!("Connect login failed with HTTP {status}"),
    }

    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("incomplete Connect response"))?
    {
        ensure!(
            bytes.len() + chunk.len() <= 65536,
            "unexpectedly large Connect response"
        );
        bytes.extend_from_slice(&chunk);
    }
    let parsed: TokenResponse = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("unexpected Connect response, expected an access_token"))?;
    let token = Zeroizing::new(parsed.access_token);
    ensure!(
        parsed
            .token_type
            .as_deref()
            .is_none_or(|kind| kind.eq_ignore_ascii_case("bearer")),
        "unsupported Connect token type"
    );
    ensure!(
        !token.is_empty() && !token.contains(char::is_whitespace),
        "invalid Connect access token"
    );
    if let Some(seconds) = parsed.expires_in {
        let expiry = chrono::Utc::now()
            .timestamp()
            .checked_add(i64::try_from(seconds)?)
            .context("invalid session duration")?;
        #[derive(Serialize)]
        struct Session<'a> {
            access_token: &'a str,
            expires_at: i64,
        }
        return Ok(Zeroizing::new(serde_json::to_string(&Session {
            access_token: &token,
            expires_at: expiry,
        })?));
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::*};

    fn example(otp: &str) -> Grant<'_> {
        Grant {
            grant_type: "password",
            username: "sample",
            password: "  synthetic input  ",
            otp,
            client_id: "test-client",
        }
    }

    #[tokio::test]
    async fn sends_expected_json_and_persists_only_verified_access_token() {
        let server = MockServer::start().await;
        for otp in ["", "012345"] {
            Mock::given(method("POST")).and(path("/o/token/"))
                .and(header("Content-Type","application/json"))
                .and(header("Authorization","Bearer"))
                .and(body_json(json!({"grant_type":"password","username":"sample","password":"  synthetic input  ","otp":otp,"client_id":"test-client"})))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token":"synthetic-access","token_type":"Bearer","refresh_token":"discarded","expires_in":42})))
                .expect(1).mount(&server).await;
            let token = exchange(&format!("{}/o/token/", server.uri()), &example(otp))
                .await
                .unwrap();
            let tmp = tempfile::tempdir().unwrap();
            let dest = tmp.path().join("auth");
            super::super::verify_and_save(
                &super::super::storage::Storage::File(dest.clone()),
                &token,
                async |_| Ok(()),
            )
            .await
            .unwrap();
            let value = std::fs::read_to_string(dest).unwrap();
            assert!(!value.contains("discarded"));
            assert!(
                roest_client::Api::from_session(&value)
                    .unwrap()
                    .expires_at()
                    .is_some()
            );
        }
    }

    #[tokio::test]
    async fn no_retries_redirects_or_error_body_disclosure() {
        let server = MockServer::start().await;
        for (index, (status, body)) in [
            (400, "private-error"),
            (401, "private-error"),
            (403, "private-error"),
            (429, "private-error"),
            (503, "private-error"),
            (307, "private-error"),
            (200, "private-error"),
            (200, r#"{"refresh_token":"private-error"}"#),
            (
                200,
                r#"{"access_token":"private-error","token_type":"other"}"#,
            ),
            (200, r#"{"access_token":""}"#),
        ]
        .into_iter()
        .enumerate()
        {
            let route = format!("/case/{index}");
            Mock::given(method("POST"))
                .and(path(&route))
                .respond_with(
                    ResponseTemplate::new(status)
                        .insert_header("Location", "/redirect")
                        .set_body_string(body),
                )
                .expect(1)
                .mount(&server)
                .await;
            let error = exchange(&format!("{}{route}", server.uri()), &example(""))
                .await
                .err()
                .unwrap();
            let text = format!("{error:?}");
            for private in ["private-error", "synthetic input", "test-client"] {
                assert!(!text.contains(private));
            }
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 10);
    }
}
