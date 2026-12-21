use std::cell::OnceCell;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use serde_json::{Map, Value, json};

use super::{
    QuotaError, QuotaErrorKind, QuotaFormat, QuotaResult, QuotaSnapshot, QuotaValue, QuotaWindow, SESSION_SECONDS,
    WEEK_SECONDS, assert_not_expired, clamp_percent, instant_value, number_value, record, request_json, string_value,
    title_case,
};
use crate::Core;
use crate::env::Env;
use crate::http::{HttpClient, Request};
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

/// Where Claude Code itself renews its login, as its own binary names them.
const CLAUDE_TOKEN_URL: &str = "https://platform.claude.com/v1/oauth/token";
const CLAUDE_CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
/// A refresh token the endpoint turned down stays turned down; asking every minute only adds requests.
const RENEW_FAILED_RETRY_SECONDS: u64 = 15 * 60;
/// `security -i` drops a longer command line with only a message, so longer ones go in the arguments instead.
const SECURITY_LINE_LIMIT: usize = 4000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClaudeCredentials {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<f64>,
    pub scopes: Option<Vec<String>>,
    pub subscription_type: Option<String>,
    pub rate_limit_tier: Option<String>,
    /// Where it was read, and so where a renewed login is saved.
    pub source: Option<LoginSource>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginSource {
    File(PathBuf),
    /// The macOS Keychain item Claude Code keeps its login in.
    Keychain,
}

pub fn parse_claude_credentials(text: &str) -> Option<ClaudeCredentials> {
    let document: Value = serde_json::from_str(text).ok()?;
    let oauth = record(record(Some(&document))?.get("claudeAiOauth"))?;
    Some(ClaudeCredentials {
        access_token: string_value(oauth.get("accessToken"))?,
        refresh_token: string_value(oauth.get("refreshToken")),
        source: None,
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
        let path = dir.join(".credentials.json");
        let credentials = std::fs::read_to_string(&path).ok().as_deref().and_then(parse_claude_credentials)?;
        Some(ClaudeCredentials { source: Some(LoginSource::File(path)), ..credentials })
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
        Ok(output) if output.status.success() => parse_claude_credentials(&String::from_utf8_lossy(&output.stdout))
            .map_or(Keychain::Absent, |c| {
                Keychain::Login(ClaudeCredentials { source: Some(LoginSource::Keychain), ..c })
            }),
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

#[derive(Debug, PartialEq)]
struct RenewedLogin {
    access_token: String,
    /// Absent when the endpoint kept the old one.
    refresh_token: Option<String>,
    expires_at: i64,
}

fn parse_renewal(body: &Map<String, Value>, now_ms: i64) -> Option<RenewedLogin> {
    let seconds = number_value(body.get("expires_in")).filter(|s| *s > 0.0)?;
    #[expect(clippy::cast_possible_truncation, reason = "a token lifetime in milliseconds is far below i64::MAX")]
    let lifetime_ms = (seconds * 1000.0).round() as i64;
    Some(RenewedLogin {
        access_token: string_value(body.get("access_token"))?,
        refresh_token: string_value(body.get("refresh_token")),
        expires_at: now_ms + lifetime_ms,
    })
}

/// Where a login is read and written back. A store keeps the login as it was before opentrack first wrote it, so a
/// broken one can be put back by hand.
trait LoginStore {
    fn read(&self) -> io::Result<String>;
    fn write(&self, text: &str) -> io::Result<()>;
    fn back_up_once(&self) -> io::Result<()>;
}

struct FileStore<'a>(&'a Path);

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".opentrack-backup");
    PathBuf::from(name)
}

impl LoginStore for FileStore<'_> {
    fn read(&self) -> io::Result<String> {
        std::fs::read_to_string(self.0)
    }

    fn write(&self, text: &str) -> io::Result<()> {
        crate::fs::write_file_atomic(self.0, text, Some(0o600))
    }

    fn back_up_once(&self) -> io::Result<()> {
        let backup = backup_path(self.0);
        if backup.exists() {
            return Ok(());
        }
        crate::fs::write_file_atomic(&backup, std::fs::read(self.0)?, Some(0o600))
    }
}

/// Runs `security` with these arguments, and the text on its stdin when given.
type Security<'a> = &'a dyn Fn(&[&str], Option<&str>) -> Result<Finished, RunError>;

fn run_security(args: &[&str], input: Option<&str>) -> Result<Finished, RunError> {
    input.map_or_else(
        || crate::process::run("security", args, &[], None, Some(KEYCHAIN_TIMEOUT)),
        |input| crate::process::run_with_input("security", args, input.as_bytes(), Some(KEYCHAIN_TIMEOUT)),
    )
}

/// Claude Code's Keychain item, updated in place so its account and access list stay as Claude Code made them. The
/// backup is a second item beside it.
struct KeychainStore<'a> {
    service: &'a str,
    security: Security<'a>,
    account: OnceCell<String>,
}

fn security_failed(what: &str) -> io::Error {
    // Never the output: a refused `add-generic-password` echoes the secret.
    io::Error::other(format!("the Keychain refused to {what}"))
}

fn hex(text: &str) -> String {
    text.bytes().fold(String::with_capacity(text.len() * 2), |mut out, byte| {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
        out
    })
}

impl<'a> KeychainStore<'a> {
    fn new(service: &'a str, security: Security<'a>) -> Self {
        Self { service, security, account: OnceCell::new() }
    }

    fn run(&self, args: &[&str], input: Option<&str>, what: &str) -> io::Result<Finished> {
        match (self.security)(args, input) {
            Ok(output) => Ok(output),
            Err(RunError::Timeout) => {
                Err(io::Error::new(io::ErrorKind::TimedOut, format!("the Keychain did not answer to {what}")))
            }
            Err(RunError::Spawn(error)) => Err(error),
        }
    }

    fn read_service(&self, service: &str) -> io::Result<Option<String>> {
        let output = self.run(&["find-generic-password", "-s", service, "-w"], None, "read the login")?;
        match output.status.code() {
            Some(0) => {
                let text = String::from_utf8(output.stdout).map_err(|_| security_failed("read the login as text"))?;
                Ok(Some(text.strip_suffix('\n').unwrap_or(&text).to_owned()))
            }
            Some(KEYCHAIN_ITEM_NOT_FOUND) => Ok(None),
            _ => Err(security_failed("read the login")),
        }
    }

    /// The account of Claude Code's item: updating with another one would add a second item instead.
    fn account(&self) -> io::Result<&str> {
        if let Some(account) = self.account.get() {
            return Ok(account);
        }
        let output = self.run(&["find-generic-password", "-s", self.service], None, "describe the login")?;
        if !output.status.success() {
            return Err(security_failed("describe the login"));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let account = text
            .lines()
            .find_map(|line| line.trim().strip_prefix(r#""acct"<blob>=""#)?.strip_suffix('"'))
            .filter(|account| !account.is_empty() && !account.contains(['"', '\\', '\n']))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the Keychain item has no plain account name"))?;
        Ok(self.account.get_or_init(|| account.to_owned()))
    }

    fn write_service(&self, service: &str, text: &str) -> io::Result<()> {
        let account = self.account()?;
        let data = hex(text);
        let line = format!(r#"add-generic-password -U -a "{account}" -s "{service}" -X {data}"#);
        let output = if line.len() < SECURITY_LINE_LIMIT {
            self.run(&["-i"], Some(&format!("{line}\n")), "save the login")?
        } else {
            self.run(
                &["add-generic-password", "-U", "-a", account, "-s", service, "-X", &data],
                None,
                "save the login",
            )?
        };
        if !output.status.success() {
            return Err(security_failed("save the login"));
        }
        // `security -i` can report success for a line it dropped, so only what reads back counts as saved.
        if self.read_service(service)?.as_deref() != Some(text) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the saved login reads back differently"));
        }
        Ok(())
    }

    fn backup_service(&self) -> String {
        format!("{} (opentrack backup)", self.service)
    }
}

impl LoginStore for KeychainStore<'_> {
    fn read(&self) -> io::Result<String> {
        self.read_service(self.service)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the Keychain item is gone"))
    }

    fn write(&self, text: &str) -> io::Result<()> {
        self.write_service(self.service, text)
    }

    fn back_up_once(&self) -> io::Result<()> {
        let backup = self.backup_service();
        // Asked before trading the token too: a login that could not be saved would sign Claude Code out.
        self.account()?;
        if self.read_service(&backup)?.is_some() {
            return Ok(());
        }
        self.write_service(&backup, &self.read()?)
    }
}

/// Puts the new tokens into Claude Code's login in one write, keeping every other field, and refuses when it no
/// longer holds the refresh token that was traded, which means Claude Code renewed it meanwhile.
fn save_renewed_login(store: &dyn LoginStore, traded_refresh_token: &str, renewed: &RenewedLogin) -> io::Result<()> {
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidData, message.to_owned());
    let mut document: Value = serde_json::from_str(&store.read()?).map_err(|_| invalid("the login is not JSON"))?;
    let oauth = document
        .get_mut("claudeAiOauth")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| invalid("the login has no claudeAiOauth"))?;
    if oauth.get("refreshToken").and_then(Value::as_str).map(crate::js::trim) != Some(traded_refresh_token) {
        return Err(invalid("Claude Code changed the login meanwhile"));
    }
    oauth.insert("accessToken".into(), renewed.access_token.clone().into());
    if let Some(refresh_token) = &renewed.refresh_token {
        oauth.insert("refreshToken".into(), refresh_token.clone().into());
    }
    oauth.insert("expiresAt".into(), renewed.expires_at.into());
    let text = crate::js::stringify(&document);
    store.write(&text)?;
    if store.read()? != text {
        return Err(invalid("the saved login reads back differently"));
    }
    Ok(())
}

/// An expired login traded for a new one, as Claude Code itself does. A new token is used only once it is saved:
/// the endpoint may retire the old refresh token, and Claude Code would then be signed out.
fn renew_claude_login(
    http: &dyn HttpClient,
    credentials: ClaudeCredentials,
    store: &dyn LoginStore,
    now_ms: i64,
) -> Result<ClaudeCredentials, QuotaError> {
    let Some(refresh_token) = credentials.refresh_token.clone() else {
        return Ok(credentials);
    };
    let failed = |reason: &str| QuotaError {
        retry_after_seconds: Some(RENEW_FAILED_RETRY_SECONDS),
        ..QuotaError::new(
            QuotaErrorKind::Expired,
            format!("Claude Code login expired and could not be renewed ({reason}). Open Claude Code to refresh it."),
        )
    };
    store.back_up_once().map_err(|e| failed(&format!("no backup could be made: {e}")))?;
    let mut body =
        json!({ "grant_type": "refresh_token", "refresh_token": refresh_token, "client_id": CLAUDE_CLIENT_ID });
    if let Some(scopes) = &credentials.scopes {
        body["scope"] = scopes.join(" ").into();
    }
    let request = Request::post(CLAUDE_TOKEN_URL, Duration::ZERO, crate::js::stringify(&body).into_bytes())
        .header("Content-Type", "application/json")
        .header("Accept", "application/json");
    let answer = request_json(http, "Claude", request, now_ms).map_err(|e| QuotaError {
        retry_after_seconds: e.retry_after_seconds.or(Some(RENEW_FAILED_RETRY_SECONDS)),
        ..failed(&e.message)
    })?;
    let renewed = parse_renewal(&answer, now_ms).ok_or_else(|| failed("unexpected answer"))?;
    if let Err(error) = save_renewed_login(store, &refresh_token, &renewed) {
        // Claude Code may have renewed it at the same moment; its own save is then the one to use.
        return store
            .read()
            .ok()
            .as_deref()
            .and_then(parse_claude_credentials)
            .filter(|saved| saved.access_token != credentials.access_token)
            .filter(|saved| assert_not_expired(saved.expires_at, now_ms, "").is_ok())
            .map(|saved| ClaudeCredentials { source: credentials.source.clone(), ..saved })
            .ok_or_else(|| failed(&format!("it could not be saved: {error}")));
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "millisecond times stay far below 2^53, like the JavaScript numbers 4.x used"
    )]
    let expires_at = Some(renewed.expires_at as f64);
    Ok(ClaudeCredentials {
        access_token: renewed.access_token,
        refresh_token: renewed.refresh_token.or(Some(refresh_token)),
        expires_at,
        ..credentials
    })
}

/// # Errors
///
/// When there is no usable login or the request fails.
pub fn fetch_claude_quota(core: &Core, now: Timestamp, renew: bool) -> QuotaResult {
    let now_ms = now.as_millisecond();
    let mut credentials = read_claude_credentials(&core.env, now_ms, read_keychain)?.ok_or_else(|| {
        QuotaError::new(QuotaErrorKind::NoCredentials, "No Claude Code login found. Run `claude` and sign in.")
    })?;
    if credentials.scopes.as_ref().is_some_and(|scopes| !scopes.iter().any(|s| s == "user:profile")) {
        return Err(QuotaError::new(
            QuotaErrorKind::NoCredentials,
            "This Claude Code login cannot read usage limits (missing user:profile scope).",
        ));
    }
    if renew && assert_not_expired(credentials.expires_at, now_ms, "").is_err() {
        let http = core.http.as_ref();
        credentials = match credentials.source.clone() {
            Some(LoginSource::File(path)) => renew_claude_login(http, credentials, &FileStore(&path), now_ms)?,
            Some(LoginSource::Keychain) => {
                renew_claude_login(http, credentials, &KeychainStore::new(KEYCHAIN_SERVICE, &run_security), now_ms)?
            }
            None => credentials,
        };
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

    struct Granted(std::sync::Mutex<Vec<Request>>, &'static str);

    impl HttpClient for Granted {
        fn send(&self, request: &Request) -> Result<crate::http::Response, crate::http::HttpError> {
            self.0.lock().unwrap().push(request.clone());
            Ok(crate::http::Response { status: 200, headers: Vec::new(), body: self.1.as_bytes().to_vec() })
        }
    }

    #[test]
    fn a_renewed_login_is_saved_with_every_other_field_and_a_backup_first() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".credentials.json");
        let original = r#"{"claudeAiOauth":{"accessToken":"old","refreshToken":"r1","expiresAt":1000,"scopes":["user:profile","user:inference"],"subscriptionType":"pro"},"mcpOAuth":{"keep":true}}"#;
        std::fs::write(&path, original).unwrap();
        let env = Env::new(home.path(), [("", ""); 0]);
        let expired = read_claude_credentials(&env, 2_000, |_| Keychain::Absent).unwrap().unwrap();
        assert_eq!(
            (expired.refresh_token.as_deref(), expired.source.as_ref()),
            (Some("r1"), Some(&LoginSource::File(path.clone())))
        );

        let http =
            Granted(std::sync::Mutex::default(), r#"{"access_token":"new","refresh_token":"r2","expires_in":3600}"#);
        let renewed = renew_claude_login(&http, expired.clone(), &FileStore(&path), 2_000).unwrap();
        assert_eq!((renewed.access_token.as_str(), renewed.expires_at), ("new", Some(3_602_000.0)));
        let sent: Value = serde_json::from_slice(http.0.lock().unwrap()[0].body.as_deref().unwrap()).unwrap();
        assert_eq!(
            sent,
            json!({"grant_type":"refresh_token","refresh_token":"r1","client_id":CLAUDE_CLIENT_ID,"scope":"user:profile user:inference"})
        );
        assert_eq!(std::fs::read_to_string(backup_path(&path)).unwrap(), original);
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            saved,
            json!({"claudeAiOauth":{"accessToken":"new","refreshToken":"r2","expiresAt":3_602_000,"scopes":["user:profile","user:inference"],"subscriptionType":"pro"},"mcpOAuth":{"keep":true}})
        );

        // The file now holds r2, as if Claude Code renewed first: a grant traded with r1 is neither written nor used.
        let late =
            Granted(std::sync::Mutex::default(), r#"{"access_token":"late","refresh_token":"r3","expires_in":3600}"#);
        assert_eq!(renew_claude_login(&late, expired, &FileStore(&path), 2_000).unwrap().access_token, "new");
        assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(&path).unwrap()).unwrap(), saved);
        assert_eq!(std::fs::read_to_string(backup_path(&path)).unwrap(), original);
    }

    /// The words of a `security -i` line, as its own parser splits them.
    fn words(line: &str) -> Vec<String> {
        let (mut words, mut word, mut quoted, mut started) = (Vec::new(), String::new(), false, false);
        for c in line.trim_end().chars() {
            match c {
                '"' => (quoted, started) = (!quoted, true),
                ' ' if !quoted => {
                    if std::mem::take(&mut started) {
                        words.push(std::mem::take(&mut word));
                    }
                }
                c => (word, started) = (word + &c.to_string(), true),
            }
        }
        if started {
            words.push(word);
        }
        words
    }

    #[cfg(unix)]
    #[test]
    fn a_renewed_keychain_login_is_saved_in_place_only_after_a_backup() {
        use std::collections::BTreeMap;
        use std::os::unix::process::ExitStatusExt;

        let short = r#"{"claudeAiOauth":{"accessToken":"old","refreshToken":"r1","expiresAt":1000,"scopes":["user:profile"],"subscriptionType":"max"},"mcpOAuth":{"keep":true}}"#.to_owned();
        let long = short.replace("true", &format!(r#""{}""#, "k".repeat(3000)));
        let backup = format!("{KEYCHAIN_SERVICE} (opentrack backup)");
        for (original, refuse_saves) in [(short, false), (long, true)] {
            // Stands in for `security`, so no real Keychain is ever read or written.
            let items = std::sync::Mutex::new(BTreeMap::from([(
                KEYCHAIN_SERVICE.to_owned(),
                ("me".to_owned(), original.clone()),
            )]));
            let done = |code: i32, stdout: String| {
                Ok(Finished {
                    status: std::process::ExitStatus::from_raw(code << 8),
                    stdout: stdout.into_bytes(),
                    stderr: Vec::new(),
                })
            };
            let security = |args: &[&str], input: Option<&str>| -> Result<Finished, RunError> {
                let args = match input {
                    // Like the real one: a line this long is dropped, yet the exit status says nothing.
                    Some(line) if line.len() > 4096 => return done(0, String::new()),
                    Some(line) => words(line),
                    None => args.iter().map(|a| (*a).to_owned()).collect(),
                };
                let flag = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone()).unwrap();
                let found = items.lock().unwrap().get(&flag("-s")).cloned();
                match args[0].as_str() {
                    "find-generic-password" => match found {
                        None => done(KEYCHAIN_ITEM_NOT_FOUND, String::new()),
                        Some((_, data)) if args.iter().any(|a| a == "-w") => done(0, format!("{data}\n")),
                        Some((account, _)) => done(0, format!("attributes:\n    \"acct\"<blob>=\"{account}\"\n")),
                    },
                    "add-generic-password" if refuse_saves && flag("-s") == KEYCHAIN_SERVICE => done(1, String::new()),
                    "add-generic-password" => {
                        assert!(args.iter().any(|a| a == "-U"));
                        let hex = flag("-X");
                        let bytes = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
                        let item = (flag("-a"), String::from_utf8(bytes.collect()).unwrap());
                        items.lock().unwrap().insert(flag("-s"), item);
                        done(0, String::new())
                    }
                    other => panic!("unexpected security {other}"),
                }
            };
            let expired =
                match keychain_answer(security(&["find-generic-password", "-s", KEYCHAIN_SERVICE, "-w"], None)) {
                    Keychain::Login(credentials) => credentials,
                    other @ (Keychain::Absent | Keychain::Blocked) => panic!("{other:?}"),
                };
            assert_eq!(expired.source, Some(LoginSource::Keychain));
            let http = Granted(
                std::sync::Mutex::default(),
                r#"{"access_token":"new","refresh_token":"r2","expires_in":3600}"#,
            );
            let result = renew_claude_login(&http, expired, &KeychainStore::new(KEYCHAIN_SERVICE, &security), 2_000);

            let items = items.into_inner().unwrap();
            assert_eq!(items[&backup], ("me".to_owned(), original.clone()));
            let saved: Value = serde_json::from_str(&items[KEYCHAIN_SERVICE].1).unwrap();
            if refuse_saves {
                // The traded token was not saved, so it is not used, and the login stays as it was.
                assert_eq!(result.unwrap_err().kind, QuotaErrorKind::Expired);
                assert_eq!(items[KEYCHAIN_SERVICE], ("me".to_owned(), original));
            } else {
                assert_eq!(result.unwrap().access_token, "new");
                assert_eq!(items[KEYCHAIN_SERVICE].0, "me");
                assert_eq!(
                    saved,
                    json!({"claudeAiOauth":{"accessToken":"new","refreshToken":"r2","expiresAt":3_602_000,"scopes":["user:profile"],"subscriptionType":"max"},"mcpOAuth":{"keep":true}})
                );
            }
            assert_eq!(items.len(), 2);
        }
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
}
