//! Explicit Windows file source. No CLI invocation, token refresh or WSL fallback.
use super::{Reading, Report};
use serde::Deserialize;
use std::{env, fs, io::Read, path::PathBuf, sync::Arc, time::Duration};

#[derive(Deserialize)]
struct Auth {
    auth_mode: Option<String>,
    tokens: Option<Tokens>,
}
#[derive(Deserialize)]
struct Tokens {
    access_token: Option<String>,
    account_id: Option<String>,
}
#[derive(Deserialize)]
struct Usage {
    account_id: Option<String>,
    rate_limit: Option<Limits>,
}
#[derive(Deserialize)]
struct Limits {
    primary_window: Option<Window>,
    secondary_window: Option<Window>,
}
#[derive(Deserialize)]
struct Window {
    used_percent: f64,
    reset_at: Option<u64>,
    limit_window_seconds: u64,
}

fn normalize(data: Usage, expected: &str) -> Result<Report, &'static str> {
    if data.account_id.as_deref() != Some(expected) {
        return Err("identity");
    }
    let limits = data.rate_limit.ok_or("no_windows")?;
    let mut report = Report {
        five_hour: None,
        seven_day: None,
        error: None,
    };
    for w in [limits.primary_window, limits.secondary_window]
        .into_iter()
        .flatten()
    {
        if !(0.0..=100.0).contains(&w.used_percent) {
            return Err("schema");
        }
        let value = Some(Reading {
            remaining: 100. - w.used_percent,
            reset: w.reset_at,
        });
        match w.limit_window_seconds {
            18000 => report.five_hour = value,
            604800 => report.seven_day = value,
            _ => {}
        }
    }
    if report.five_hour.is_none() && report.seven_day.is_none() {
        return Err("no_windows");
    }
    Ok(report)
}

pub fn probe() -> Result<Report, &'static str> {
    let root = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))
        .filter(|p| p.is_absolute())
        .ok_or("missing")?;
    match fs::read_to_string(root.join("config.toml")) {
        Ok(raw) => {
            let settings: toml::Value = toml::from_str(&raw).map_err(|_| "store")?;
            if settings
                .get("cli_auth_credentials_store")
                .is_some_and(|v| v.as_str() != Some("file"))
            {
                return Err("store");
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("store"),
    }
    let file = fs::File::open(root.join("auth.json")).map_err(|_| "missing")?;
    let auth: Auth = serde_json::from_reader(std::io::BufReader::new(file.take(1048576)))
        .map_err(|_| "schema")?;
    if auth.auth_mode.as_deref().is_some_and(|v| v != "chatgpt") {
        return Err("store");
    }
    let tokens = auth.tokens.ok_or("missing_token")?;
    let valid = |s: &String| !s.is_empty() && s.bytes().all(|c| c.is_ascii_graphic());
    let account = tokens.account_id.filter(valid).ok_or("missing_account")?;
    let token = tokens.access_token.filter(valid).ok_or("missing_token")?;
    let tls = native_tls::TlsConnector::new().map_err(|_| "io")?;
    let agent = ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .redirects(0)
        .timeout(Duration::from_secs(15))
        .build();
    let response = agent
        .get("https://chatgpt.com/backend-api/wham/usage")
        .set("Authorization", &format!("Bearer {token}"))
        .set("ChatGPT-Account-Id", &account)
        .set("User-Agent", "codex-cli")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(401, _) => "expired",
            ureq::Error::Status(403, _) => "forbidden",
            ureq::Error::Status(429, _) => "limited",
            ureq::Error::Status(_, _) => "http_error",
            _ => "io",
        })?;
    if response.status() != 200 {
        return Err("http_error");
    }
    let data = serde_json::from_reader(std::io::BufReader::new(
        response.into_reader().take(1048576),
    ))
    .map_err(|_| "schema")?;
    normalize(data, &account)
}

#[test]
fn windows_identity_and_usage() {
    let data = || {
        serde_json::from_str(r#"{"account_id":"a","rate_limit":{"secondary_window":{"limit_window_seconds":18000,"used_percent":34,"reset_at":5000}}}"#).unwrap()
    };
    assert!(matches!(normalize(data(), "b"), Err("identity")));
    let r = normalize(data(), "a").unwrap();
    assert!(r.seven_day.is_none());
    let short = r.five_hour.unwrap();
    assert_eq!(short.used(), 34.);
    assert_eq!(short.reset, Some(5000));
}

#[test]
fn native_source_must_be_explicit() {
    for (json, expected) in [
        (r#"{"label":"A","provider":"codex_windows"}"#, true),
        (
            r#"{"label":"A","provider":"codex_windows","distro":"Debian"}"#,
            false,
        ),
        (r#"{"label":"A","provider":"codex"}"#, false),
        (
            r#"{"label":"A","provider":"codex","location":"~/.codex","distro":"Debian"}"#,
            true,
        ),
    ] {
        assert_eq!(
            super::valid_source(&serde_json::from_str(json).unwrap()),
            expected
        );
    }
}
