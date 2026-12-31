use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use serde_json::{Map, Value};

use super::{
    QuotaError, QuotaErrorKind, QuotaFormat, QuotaResult, QuotaSnapshot, QuotaValue, QuotaWindow, SESSION_SECONDS,
    WEEK_SECONDS, assert_not_expired, clamp_percent, instant_value, number_value, record, request_json, string_value,
    title_case,
};
use crate::Core;
use crate::env::Env;
use crate::http::Request;
use crate::process::{Finished, RunError};
use crate::readers::paths::claude_home_dirs;
use crate::time::iso_millis;

const CLAUDE_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const KEYCHAIN_SERVICE: &str = "Claude Code-credentials";
/// An access prompt nobody answers would otherwise hang the fetch; long enough to read and allow it.
const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(30);
/// `security`'s exit status for errSecItemNotFound: nobody is signed in, which is worth asking again soon.
const KEYCHAIN_ITEM_NOT_FOUND: i32 = 44;
/// Every automatic retry of a blocked read puts the access prompt back on screen; a click still retries at once.
const KEYCHAIN_BLOCKED_RETRY_SECONDS: u64 = 6 * 60 * 60;
/// Killing Claude Code between trading the refresh token and saving the new one would sign the user out, so this is
/// far longer than a renewal takes.
const RENEW_TIMEOUT: Duration = Duration::from_secs(120);
/// Each attempt starts Claude Code, so a login it cannot renew is not tried every minute; a click still is.
const RENEW_RETRY_SECONDS: u64 = 5 * 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClaudeCredentials {
    pub access_token: String,
    pub expires_at: Option<f64>,
    pub scopes: Option<Vec<String>>,
    pub subscription_type: Option<String>,
    pub rate_limit_tier: Option<String>,
}

pub fn parse_claude_credentials(text: &str) -> Option<ClaudeCredentials> {
    let document: Value = serde_json::from_str(text).ok()?;
    let oauth = record(record(Some(&document))?.get("claudeAiOauth"))?;
    Some(ClaudeCredentials {
        access_token: string_value(oauth.get("accessToken"))?,
        expires_at: number_value(oauth.get("expiresAt")),
        scopes: oauth
            .get("scopes")
            .and_then(Value::as_array)
            .map(|scopes| scopes.iter().filter_map(Value::as_str).map(str::to_owned).collect()),
        subscription_type: string_value(oauth.get("subscriptionType")),
        rate_limit_tier: string_value(oauth.get("rateLimitTier")),
    })
}

/// What the Keychain answered. `Blocked` is a refused or unanswered access prompt, which asking again reopens.
#[derive(Debug, PartialEq)]
enum Keychain {
    Login(ClaudeCredentials),
    Absent,
    Blocked,
}

/// The file Claude Code writes, then on macOS the Keychain item it prefers there. A file left behind by an
/// earlier login is never refreshed, so an expired source only wins when none is still valid.
fn read_claude_credentials(
    env: &Env,
    now_ms: i64,
    keychain: impl FnOnce(&Env) -> Keychain,
) -> Result<Option<ClaudeCredentials>, QuotaError> {
    let files = claude_home_dirs(env, true).into_iter().filter_map(|dir| {
        std::fs::read_to_string(dir.join(".credentials.json")).ok().as_deref().and_then(parse_claude_credentials)
    });
    let mut latest: Option<ClaudeCredentials> = None;
    let mut newer = |credentials: ClaudeCredentials| {
        if assert_not_expired(credentials.expires_at, now_ms, "").is_ok() {
            return Some(credentials);
        }
        if latest.as_ref().is_none_or(|latest| latest.expires_at < credentials.expires_at) {
            latest = Some(credentials);
        }
        None
    };
    for credentials in files {
        if let Some(valid) = newer(credentials) {
            return Ok(Some(valid));
        }
    }
    match keychain(env) {
        Keychain::Login(credentials) => Ok(newer(credentials).or(latest)),
        Keychain::Absent => Ok(latest),
        Keychain::Blocked => Err(QuotaError {
            retry_after_seconds: Some(KEYCHAIN_BLOCKED_RETRY_SECONDS),
            ..QuotaError::new(
                QuotaErrorKind::NoCredentials,
                "macOS did not allow reading the Claude Code login. Retry and choose Always Allow in the Keychain prompt.",
            )
        }),
    }
}

fn read_keychain(env: &Env) -> Keychain {
    // The Keychain item is the default account's, not the one CLAUDE_CONFIG_DIR points at.
    if !cfg!(target_os = "macos") || env.var("CLAUDE_CONFIG_DIR").is_some() {
        return Keychain::Absent;
    }
    let args = ["find-generic-password", "-s", KEYCHAIN_SERVICE, "-w"];
    keychain_answer(crate::process::run("security", &args, &[], None, Some(KEYCHAIN_TIMEOUT)))
}

fn keychain_answer(output: Result<Finished, RunError>) -> Keychain {
    match output {
        Ok(output) if output.status.success() => {
            parse_claude_credentials(&String::from_utf8_lossy(&output.stdout)).map_or(Keychain::Absent, Keychain::Login)
        }
        Ok(output) if output.status.code() != Some(KEYCHAIN_ITEM_NOT_FOUND) => Keychain::Blocked,
        Err(RunError::Timeout) => Keychain::Blocked,
        Ok(_) | Err(RunError::Spawn(_)) => Keychain::Absent,
    }
}

/// `pro` with `default_claude_max_5x` is "Pro 5x"; Max 5x now sells as Max and Max 20x as Ultra.
#[must_use]
pub fn format_claude_plan(subscription: Option<&str>, tier: Option<&str>) -> Option<String> {
    let lower = subscription?.to_lowercase();
    let multiplier = tier.and_then(|tier| {
        tier.split(|c: char| !c.is_ascii_alphanumeric()).find(|part| {
            part.len() >= 2 && part[..part.len() - 1].bytes().all(|b| b.is_ascii_digit()) && part.ends_with(['x', 'X'])
        })
    });
    if lower == "max" {
        return Some(
            if multiplier.is_some_and(|m| m.eq_ignore_ascii_case("20x")) { "Ultra" } else { "Max" }.to_owned(),
        );
    }
    let plan = title_case(&lower);
    Some(match multiplier {
        Some(m) => format!("{plan} {m}"),
        None => plan,
    })
}

fn percent_window(
    id: &str,
    label: &str,
    percent: Option<&Value>,
    resets_at: Option<&Value>,
    period: f64,
) -> Option<QuotaWindow> {
    Some(QuotaWindow {
        id: id.to_owned(),
        label: label.to_owned(),
        used_percent: number_value(percent)?,
        resets_at: instant_value(resets_at),
        period_seconds: period,
        format: QuotaFormat::Percent,
        used_value: None,
        limit_value: None,
    })
}

pub fn map_claude_usage(
    body: &Map<String, Value>,
    subscription: Option<&str>,
    tier: Option<&str>,
    now: Timestamp,
) -> QuotaSnapshot {
    let mut windows: Vec<QuotaWindow> = Vec::new();
    let mut values = Vec::new();
    // First source wins: a scoped "Sonnet" limit repeats seven_day_sonnet.
    let push = |windows: &mut Vec<QuotaWindow>, window: Option<QuotaWindow>| {
        if let Some(window) = window
            && !windows.iter().any(|w| w.id == window.id)
        {
            windows.push(window);
        }
    };
    for (key, id, label, period) in [
        ("five_hour", "session", "Session", SESSION_SECONDS),
        ("seven_day", "weekly", "Weekly", WEEK_SECONDS),
        ("seven_day_sonnet", "model:sonnet", "Sonnet", WEEK_SECONDS),
    ] {
        if let Some(window) = record(body.get(key)) {
            push(&mut windows, percent_window(id, label, window.get("utilization"), window.get("resets_at"), period));
        }
    }
    for limit in body.get("limits").and_then(Value::as_array).into_iter().flatten().filter_map(|e| e.as_object()) {
        if limit.get("kind").and_then(Value::as_str) != Some("weekly_scoped") {
            continue;
        }
        let Some(model) = string_value(
            record(record(limit.get("scope")).and_then(|s| s.get("model"))).and_then(|m| m.get("display_name")),
        ) else {
            continue;
        };
        let id = format!("model:{}", model.to_lowercase());
        push(&mut windows, percent_window(&id, &model, limit.get("percent"), limit.get("resets_at"), WEEK_SECONDS));
    }
    let extra = record(body.get("extra_usage"));
    if let Some(extra) = extra
        && extra.get("is_enabled").and_then(Value::as_bool) == Some(true)
        && let Some(cents) = number_value(extra.get("used_credits"))
    {
        let used = cents / 100.0;
        let limit = number_value(extra.get("monthly_limit")).unwrap_or(0.0) / 100.0;
        if limit > 0.0 {
            windows.push(QuotaWindow {
                id: "extra".into(),
                label: "Extra usage".into(),
                used_percent: clamp_percent((used / limit) * 100.0),
                resets_at: None,
                period_seconds: 0.0,
                format: QuotaFormat::Dollars,
                used_value: Some(used),
                limit_value: Some(limit),
            });
        } else if used > 0.0 {
            values.push(QuotaValue {
                id: "extra".into(),
                label: "Extra usage".into(),
                value: used,
                format: QuotaFormat::Dollars,
            });
        }
    }
    QuotaSnapshot {
        provider: "claude_code".into(),
        plan: format_claude_plan(subscription, tier),
        windows,
        values,
        fetched_at: iso_millis(now),
    }
}

/// Where Claude Code installs itself. An app started from the desktop often lacks these folders in its `PATH`.
fn claude_programs(home: &Path) -> Vec<PathBuf> {
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    let mut programs = vec![PathBuf::from("claude"), home.join(".local").join("bin").join(name)];
    if cfg!(windows) {
        programs.push("claude.cmd".into());
    } else {
        programs.extend(["/opt/homebrew/bin/claude".into(), "/usr/local/bin/claude".into()]);
    }
    programs
}

/// Has Claude Code renew its own login: `plugin list` does when it has expired, under its own lock, and sends no
/// prompt; `auth status` only reports it. Whether it worked shows only in the login it saved.
fn run_claude_code(programs: &[PathBuf], home: &Path) -> Result<(), String> {
    for program in programs {
        let program = program.to_string_lossy();
        match crate::process::run(&program, &["plugin", "list"], &[], Some(home), Some(RENEW_TIMEOUT)) {
            Ok(_) => return Ok(()),
            Err(RunError::Timeout) => return Err("Claude Code did not answer".into()),
            Err(RunError::Spawn(_)) => {}
        }
    }
    Err("the claude command was not found".into())
}

fn is_expired(credentials: &ClaudeCredentials, now_ms: i64) -> bool {
    assert_not_expired(credentials.expires_at, now_ms, "").is_err()
}

/// The saved login, read again after `renew` when it has expired.
fn current_login(
    read: impl Fn() -> Result<Option<ClaudeCredentials>, QuotaError>,
    now_ms: i64,
    renew: Option<&dyn Fn() -> Result<(), String>>,
) -> Result<Option<ClaudeCredentials>, QuotaError> {
    let login = read()?;
    let Some(renew) = renew.filter(|_| login.as_ref().is_some_and(|login| is_expired(login, now_ms))) else {
        return Ok(login);
    };
    let failed = |reason: &str| QuotaError {
        retry_after_seconds: Some(RENEW_RETRY_SECONDS),
        ..QuotaError::new(
            QuotaErrorKind::Expired,
            format!("Claude Code login expired and could not be renewed: {reason}. Open Claude Code to refresh it."),
        )
    };
    renew().map_err(|reason| failed(&reason))?;
    let login = read()?;
    if login.as_ref().is_some_and(|login| is_expired(login, now_ms)) {
        return Err(failed("Claude Code left it expired"));
    }
    Ok(login)
}

/// # Errors
///
/// When there is no usable login or the request fails.
pub fn fetch_claude_quota(core: &Core, now: Timestamp, renew: bool) -> QuotaResult {
    let now_ms = now.as_millisecond();
    let home = core.env.home();
    let run_claude = || run_claude_code(&claude_programs(home), home);
    let read = || read_claude_credentials(&core.env, now_ms, read_keychain);
    let credentials = current_login(read, now_ms, renew.then_some(&run_claude))?.ok_or_else(|| {
        QuotaError::new(QuotaErrorKind::NoCredentials, "No Claude Code login found. Run `claude` and sign in.")
    })?;
    if credentials.scopes.as_ref().is_some_and(|scopes| !scopes.iter().any(|s| s == "user:profile")) {
        return Err(QuotaError::new(
            QuotaErrorKind::NoCredentials,
            "This Claude Code login cannot read usage limits (missing user:profile scope).",
        ));
    }
    assert_not_expired(credentials.expires_at, now_ms, "Claude Code login expired. Open Claude Code to refresh it.")?;
    let request = Request::get(CLAUDE_USAGE_URL, Duration::ZERO)
        .header("Accept", "application/json")
        .header("Authorization", &format!("Bearer {}", credentials.access_token))
        .header("anthropic-beta", "oauth-2025-04-20");
    let body = request_json(core.http.as_ref(), "Claude", request, now_ms)?;
    Ok(map_claude_usage(&body, credentials.subscription_type.as_deref(), credentials.rate_limit_tier.as_deref(), now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_login_wins_over_an_expired_one_read_first() {
        let home = tempfile::tempdir().unwrap();
        for (dir, token, expires_at) in [(".config/claude", "stale", 1_000), (".claude", "fresh", 3_000)] {
            let dir = home.path().join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let body = format!(r#"{{"claudeAiOauth":{{"accessToken":"{token}","expiresAt":{expires_at}}}}}"#);
            std::fs::write(dir.join(".credentials.json"), body).unwrap();
        }
        let env = Env::new(home.path(), [("", ""); 0]);
        let unasked = |_: &Env| unreachable!("a valid file needs no Keychain");
        assert_eq!(read_claude_credentials(&env, 2_000, unasked).unwrap().unwrap().access_token, "fresh");
    }

    #[cfg(unix)]
    #[test]
    fn a_blocked_keychain_read_is_not_retried_as_soon_as_a_missing_login() {
        let home = tempfile::tempdir().unwrap();
        let env = Env::new(home.path(), [("", ""); 0]);
        let exits =
            |code: &str| keychain_answer(crate::process::run("sh", &["-c", &format!("exit {code}")], &[], None, None));
        assert_eq!(read_claude_credentials(&env, 0, |_| exits("44")), Ok(None));
        for blocked in [exits("128"), keychain_answer(Err(RunError::Timeout))] {
            let error = read_claude_credentials(&env, 0, |_| blocked).unwrap_err();
            assert_eq!(error.kind, QuotaErrorKind::NoCredentials);
            assert_eq!(error.retry_after_seconds, Some(KEYCHAIN_BLOCKED_RETRY_SECONDS));
        }
    }

    #[test]
    fn an_expired_login_is_read_again_after_claude_code_ran() {
        let login = |expires_at: f64| ClaudeCredentials { expires_at: Some(expires_at), ..Default::default() };
        let saved = std::cell::Cell::new(3_000.0);
        let read = || Ok(Some(login(saved.get())));
        let unneeded = || unreachable!("a valid login needs no renewal");
        assert_eq!(current_login(read, 2_000, Some(&unneeded)), Ok(Some(login(3_000.0))));

        saved.set(1_000.0);
        assert_eq!(current_login(read, 2_000, None), Ok(Some(login(1_000.0))));
        for failing in [Ok(()), Err("not found".to_owned())] {
            let error = current_login(read, 2_000, Some(&|| failing.clone())).unwrap_err();
            assert_eq!((error.kind, error.retry_after_seconds), (QuotaErrorKind::Expired, Some(RENEW_RETRY_SECONDS)));
        }
        let renew = || {
            saved.set(4_000.0);
            Ok(())
        };
        assert_eq!(current_login(read, 2_000, Some(&renew)), Ok(Some(login(4_000.0))));
    }

    #[cfg(unix)]
    #[test]
    fn claude_code_is_found_outside_the_path() {
        let home = tempfile::tempdir().unwrap();
        let (missing, claude) = (home.path().join("missing"), home.path().join("claude"));
        run_claude_code(std::slice::from_ref(&missing), home.path()).unwrap_err();
        // The shell runs `plugin` as a script; executing a script just written can fail with "text file busy".
        std::os::unix::fs::symlink("/bin/sh", &claude).unwrap();
        std::fs::write(home.path().join("plugin"), r#": > "ran-$1""#).unwrap();
        run_claude_code(&[missing, claude], home.path()).unwrap();
        assert!(home.path().join("ran-list").exists(), "ran `plugin list` at home");
    }
}
