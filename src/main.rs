mod auth;
mod items;
mod organize;
mod pages;
mod uploads;

use askama::Template;
use auth::{User, current};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path, Request, State},
    http::{HeaderMap, StatusCode as Status, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use items::Item;
use rand::{Rng, rngs::OsRng};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{
    FromRow, Sqlite, SqlitePool, Transaction, query, query_as, query_scalar,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use std::{
    collections::{HashMap, VecDeque},
    env,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{fs, sync::Semaphore};

type App = Arc<Config>;
type Tx = Transaction<'static, Sqlite>;
type Result<T> = std::result::Result<T, Error>;
type Api = Result<Json<Value>>;
const MB: i64 = 1024 * 1024;
const MAX_TEXT: usize = 256 * 1024;
struct Config {
    db: SqlitePool,
    files: PathBuf,
    setup: String,
    secure: bool,
    quota: i64,
    cap: i64,
    rates: Mutex<HashMap<&'static str, VecDeque<Instant>>>,
    hashes: Arc<Semaphore>,
    uploads: Semaphore,
}
static DA: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../static/da.json")).unwrap());
fn t(key: &str) -> &'static str {
    DA.get(key).map(String::as_str).unwrap_or("PocketKit")
}
struct Error(Status, &'static str);
const BAD: Error = Error(Status::BAD_REQUEST, "invalid");
const DENIED: Error = Error(Status::FORBIDDEN, "denied");
const MISSING: Error = Error(Status::NOT_FOUND, "missing");
const TOO_BIG: Error = Error(Status::PAYLOAD_TOO_LARGE, "tooBig");
const BUSY: Error = Error(Status::TOO_MANY_REQUESTS, "slow");
const INTERNAL: Error = Error(Status::INTERNAL_SERVER_ERROR, "internal");
impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        match e {
            sqlx::Error::RowNotFound => MISSING,
            sqlx::Error::Database(d) if d.is_unique_violation() => Error(Status::CONFLICT, "duplicate"),
            _ => {
                eprintln!("Database operation failed");
                INTERNAL
            }
        }
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        INTERNAL
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, t(self.1)).into_response()
    }
}
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}
fn token() -> String {
    format!("{:032x}{:032x}", OsRng.r#gen::<u128>(), OsRng.r#gen::<u128>())
}
fn required(s: &str, max: usize) -> Result<&str> {
    if s.trim().is_empty() || s.len() > max || s.contains('\0') {
        Err(BAD)
    } else {
        Ok(s.trim())
    }
}
fn ok() -> Api {
    Ok(Json(json!({})))
}
fn changed(n: u64) -> Result<()> {
    if n == 0 { Err(MISSING) } else { Ok(()) }
}
impl Config {
    // Instance-wide windows also work behind a proxy without trusting forwarded IPs.
    fn limit(&self, key: &'static str, n: usize, seconds: u64) -> Result<()> {
        let mut map = self.rates.lock().unwrap();
        let window = map.entry(key).or_default();
        while window
            .front()
            .is_some_and(|x| x.elapsed() >= Duration::from_secs(seconds))
        {
            window.pop_front();
        }
        if window.len() >= n {
            return Err(BUSY);
        }
        window.push_back(Instant::now());
        Ok(())
    }
    async fn write(&self) -> Result<Tx> {
        Ok(self.db.begin_with("BEGIN IMMEDIATE").await?)
    }
}
async fn quota(tx: &mut Tx, uid: i64) -> Result<()> {
    let over: bool = query_scalar(
        "SELECT coalesce(sum(bytes),0)>(SELECT quota FROM users WHERE id=?) FROM storage WHERE
          uid=?",
    )
    .bind(uid)
    .bind(uid)
    .fetch_one(&mut **tx)
    .await?;
    if over {
        Err(Error(Status::INSUFFICIENT_STORAGE, "quotaError"))
    } else {
        Ok(())
    }
}
async fn log_action(tx: &mut Tx, uid: i64, action: &str, label: &str) -> Result<()> {
    query("INSERT INTO activity(uid,action,label) VALUES(?,?,substr(?,1,70))")
        .bind(uid)
        .bind(action)
        .bind(label)
        .execute(&mut **tx)
        .await?;
    query(
        "DELETE FROM activity WHERE uid=? AND id NOT IN(SELECT id FROM activity WHERE uid=?
          ORDER BY id DESC LIMIT 20)",
    )
    .bind(uid)
    .bind(uid)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
async fn protect(req: Request, next: Next) -> Response {
    // Non-simple POSTs require same-origin JavaScript. No CORS permissions are issued.
    if req.method() == "POST"
        && (req.headers().get("x-pocketkit").is_none_or(|v| v != "1")
            || req.headers().get("sec-fetch-site").is_some_and(|v| v != "same-origin"))
    {
        return DENIED.into_response();
    }
    let mut res = next.run(req).await;
    for (name, value) in [
        (
            "content-security-policy",
            "default-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'; img-src 'self' blob: data:",
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "private, no-store"),
        ("cross-origin-resource-policy", "same-origin"),
        ("x-frame-options", "DENY"),
    ] {
        res.headers_mut().insert(name, value.parse().unwrap());
    }
    res
}
async fn health(State(app): State<App>) -> Result<&'static str> {
    query("SELECT 1").execute(&app.db).await?;
    Ok("ok")
}
fn limit_env(key: &str, default: i64) -> i64 {
    let n = env::var(key)
        .map(|s| s.parse().expect("Invalid limit"))
        .unwrap_or(default);
    assert!((1..=1048576).contains(&n));
    n * MB
}
#[tokio::main(worker_threads = 2)]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let data = PathBuf::from(env::var("DATA_DIR").unwrap_or("/data".into()));
    let files = data.join("files");
    fs::create_dir_all(&files).await?;
    let db = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(data.join("pocketkit.db"))
                .create_if_missing(true)
                .foreign_keys(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(8)),
        )
        .await?;
    sqlx::migrate!().run(&db).await?;
    let setup = env::var("SETUP_TOKEN").unwrap_or_default();
    if setup.len() < 16
        && !query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users)")
            .fetch_one(&db)
            .await?
    {
        return Err("First run requires a random SETUP_TOKEN of at least 16 bytes".into());
    }
    let app = Arc::new(Config {
        db,
        files,
        setup,
        secure: env::var("SECURE_COOKIE").as_deref() != Ok("false"),
        quota: limit_env("QUOTA_MB", 1024),
        cap: limit_env("UPLOAD_MB", 100),
        rates: Mutex::default(),
        hashes: Arc::new(Semaphore::new(2)),
        uploads: Semaphore::new(4),
    });
    items::cleanup(&app, true).await.map_err(|_| "Storage cleanup failed")?;
    let worker = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            if items::cleanup(&worker, false).await.is_err() {
                eprintln!("Cleanup will retry");
            }
        }
    });
    let routes = Router::new()
        .route("/health", get(health))
        .route("/", get(pages::home))
        .route("/{page}", get(pages::page))
        .route("/s/{key}", get(pages::public))
        .route("/static/{name}", get(pages::asset))
        .route(
            "/sw.js",
            get(|| async { ([("content-type", "text/javascript")], include_str!("../static/sw.js")) }),
        )
        .route("/api/auth", post(auth::login))
        .route("/api/account", post(auth::account))
        .route("/api/devices", get(auth::devices))
        .route("/api/inbox", get(pages::inbox_status))
        .route("/api/edit", post(organize::edit))
        .route("/api/item", post(items::create).layer(DefaultBodyLimit::disable()))
        .route("/api/share", post(items::share))
        .route("/download/{key}", get(items::download))
        .route("/clip/{id}", get(items::clip))
        .route("/api/qr", post(pages::qr))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(middleware::from_fn(protect))
        .with_state(app.clone());
    let addr = env::var("BIND").unwrap_or("0.0.0.0:8080".into());
    axum::serve(tokio::net::TcpListener::bind(addr).await?, routes)
        .with_graceful_shutdown(shutdown())
        .await?;
    app.db.close().await;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("Cannot listen for SIGTERM");
        tokio::select! {
            _ = term.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
