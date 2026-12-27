use super::*;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use subtle::ConstantTimeEq;

#[derive(FromRow, Default)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub admin: bool,
    pub disabled: bool,
    pub quota: i64,
    pub cap: i64,
    #[sqlx(default)]
    pub device_id: String,
    #[sqlx(default)]
    pub device_name: String,
}

fn cookie(app: &Config) -> &'static str {
    if app.secure { "__Host-pocketkit" } else { "pocketkit" }
}
fn session<'a>(app: &Config, h: &'a HeaderMap) -> Result<&'a str> {
    h.get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            s.split(';')
                .filter_map(|p| p.trim().split_once('='))
                .find(|p| p.0 == cookie(app))
                .map(|p| p.1)
        })
        .ok_or(DENIED)
}
pub async fn current(app: &Config, h: &HeaderMap) -> Result<User> {
    query_as(
        "SELECT users.*,device_id,device_name FROM users JOIN sessions ON uid=users.id WHERE token=? AND
          expires>unixepoch() AND NOT disabled",
    )
    .bind(session(app, h)?)
    .fetch_optional(&app.db)
    .await?
    .ok_or(DENIED)
}
// A password check, upload or wait for SQLite can outlive the session that began it.
// Check again while holding the same write transaction as the protected operation.
pub async fn ensure_active(tx: &mut Tx, user: &User) -> Result<()> {
    query(
        "SELECT 1 FROM sessions JOIN users ON sessions.uid=users.id
           WHERE uid=? AND device_id=? AND expires>unixepoch() AND NOT disabled",
    )
    .bind(user.id)
    .bind(&user.device_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DENIED)?;
    Ok(())
}
pub async fn hash(app: &Config, password: String) -> Result<String> {
    if password.is_empty() || password.len() > 512 {
        return Err(BAD);
    }
    let permit = app.hashes.clone().try_acquire_owned().map_err(|_| BUSY)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        Argon2::default()
            .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|h| h.to_string())
            .map_err(|_| INTERNAL)
    })
    .await
    .map_err(|_| INTERNAL)?
}
pub async fn verify(app: &Config, password: String, hash: String) -> Result<()> {
    if password.len() > 512 {
        return Err(BAD);
    }
    let permit = app.hashes.clone().try_acquire_owned().map_err(|_| BUSY)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let parsed = PasswordHash::new(&hash).map_err(|_| INTERNAL)?;
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .map_err(|_| Error(Status::FORBIDDEN, "wrong"))
    })
    .await
    .map_err(|_| INTERNAL)?
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Input {
    op: String,
    name: String,
    password: String,
    setup: String,
    id: i64,
    quota: i64,
    cap: i64,
}
fn valid_name(s: &str) -> Result<()> {
    if s.len() > 40 || s.is_empty() || !s.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) {
        Err(Error(Status::BAD_REQUEST, "nameRule"))
    } else {
        Ok(())
    }
}
async fn new_password(app: &Config, p: String) -> Result<String> {
    if p.chars().count() < 10 {
        return Err(Error(Status::BAD_REQUEST, "passwordRule"));
    }
    hash(app, p).await
}
async fn create(tx: &mut Tx, name: &str, hash: String, admin: bool, quota: i64, cap: i64) -> Result<i64> {
    let id = query("INSERT INTO users(name,hash,admin,quota,cap) VALUES(?,?,?,?,?)")
        .bind(name)
        .bind(hash)
        .bind(admin)
        .bind(quota)
        .bind(cap)
        .execute(&mut **tx)
        .await?
        .last_insert_rowid();
    query("INSERT INTO lists(uid,name) VALUES(?,?)")
        .bind(id)
        .bind(t("inbox"))
        .execute(&mut **tx)
        .await?;
    Ok(id)
}
fn response(app: &Config, value: &str, age: i64) -> Response {
    (
        [(
            header::SET_COOKIE,
            format!(
                "{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{}",
                cookie(app),
                if app.secure { "; Secure" } else { "" }
            ),
        )],
        Json(json!({})),
    )
        .into_response()
}
fn device_label(headers: &HeaderMap) -> String {
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let os = ["iPad", "iPhone", "Android", "Windows", "Macintosh", "Linux"]
        .into_iter()
        .find(|os| ua.contains(os))
        .unwrap_or(t("device"));
    let browser = [
        ("Edg/", "Edge"),
        ("Firefox", "Firefox"),
        ("FxiOS", "Firefox"),
        ("Chrome", "Chrome"),
        ("CriOS", "Chrome"),
        ("Safari", "Safari"),
    ]
    .into_iter()
    .find(|(k, _)| ua.contains(k))
    .map(|(_, v)| v);
    browser.map_or_else(|| os.to_owned(), |b| format!("{os} · {b}"))
}
impl User {
    pub fn label(&self) -> String {
        let name = if self.device_name.is_empty() {
            t("device")
        } else {
            &self.device_name
        };
        format!("{} · {}", name, &self.device_id[..4])
    }
}
pub async fn devices(State(app): State<App>, h: HeaderMap) -> Api {
    let u = current(&app, &h).await?;
    let devices: Vec<User> = query_as(
        "SELECT users.*,device_id,device_name FROM sessions JOIN users ON users.id=uid
         WHERE uid=? AND expires>unixepoch() AND device_id!=? ORDER BY expires DESC",
    )
    .bind(u.id)
    .bind(&u.device_id)
    .fetch_all(&app.db)
    .await?;
    let devices = devices
        .iter()
        .map(|d| json!({"id":d.device_id, "name":d.label()}))
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"current":u.label(), "name":u.device_name, "devices":devices}),
    ))
}
pub async fn login(State(app): State<App>, h: HeaderMap, Json(i): Json<Input>) -> Result<Response> {
    app.limit("login", 10, 60)?;
    valid_name(&i.name)?;
    let (mut tx, uid) = if i.op == "setup" {
        if query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users)")
            .fetch_one(&app.db)
            .await?
        {
            return Err(DENIED);
        }
        if app.setup.len() < 16 || !bool::from(app.setup.as_bytes().ct_eq(i.setup.as_bytes())) {
            return Err(Error(Status::FORBIDDEN, "setupError"));
        }
        let hash = new_password(&app, i.password).await?;
        let mut tx = app.write().await?;
        if query_scalar::<_, i64>("SELECT count(*) FROM users")
            .fetch_one(&mut *tx)
            .await?
            != 0
        {
            return Err(DENIED);
        }
        let id = create(&mut tx, &i.name, hash, true, app.quota, app.cap).await?;
        (tx, id)
    } else {
        let row: Option<(i64, String)> = query_as("SELECT id,hash FROM users WHERE name=? AND NOT disabled")
            .bind(i.name)
            .fetch_optional(&app.db)
            .await?;
        let Some((id, stored)) = row else {
            hash(&app, "dummy".into()).await?;
            return Err(Error(Status::FORBIDDEN, "wrong"));
        };
        verify(&app, i.password, stored.clone()).await?;
        let mut tx = app.write().await?;
        query("SELECT 1 FROM users WHERE id=? AND hash=? AND NOT disabled")
            .bind(id)
            .bind(stored)
            .fetch_one(&mut *tx)
            .await?;
        (tx, id)
    };
    let key = token();
    let age = 30 * 86400;
    query("INSERT INTO sessions(token,uid,expires,device_id,device_name) VALUES(?,?,?,?,?)")
        .bind(&key)
        .bind(uid)
        .bind(now() + age)
        .bind(token())
        .bind(device_label(&h))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(response(&app, &key, age))
}
pub async fn account(State(app): State<App>, h: HeaderMap, Json(i): Json<Input>) -> Result<Response> {
    let u = current(&app, &h).await?;
    if i.op == "logout" || i.op == "all" {
        query("DELETE FROM sessions WHERE uid=? AND (token=? OR ?)")
            .bind(u.id)
            .bind(session(&app, &h)?)
            .bind(i.op == "all")
            .execute(&app.db)
            .await?;
        return Ok(response(&app, "", 0));
    }
    if i.op == "rename" {
        query("UPDATE sessions SET device_name=? WHERE uid=? AND device_id=?")
            .bind(required(&i.name, 100)?)
            .bind(u.id)
            .bind(&u.device_id)
            .execute(&app.db)
            .await?;
        return ok().map(IntoResponse::into_response);
    }
    if !u.admin {
        return Err(DENIED);
    }
    let limits = || -> Result<(i64, i64)> {
        if !(1..=1048576).contains(&i.quota) || !(1..=1048576).contains(&i.cap) {
            return Err(BAD);
        }
        Ok((i.quota * MB, i.cap * MB))
    };
    let hash = if matches!(i.op.as_str(), "user" | "reset") {
        new_password(&app, i.password).await?
    } else {
        String::new()
    };
    let mut tx = app.write().await?;
    ensure_active(&mut tx, &u).await?;
    match i.op.as_str() {
        "user" => {
            valid_name(&i.name)?;
            let (q, c) = limits()?;
            create(&mut tx, &i.name, hash, false, q, c).await?;
        }
        "limits" => {
            let (q, c) = limits()?;
            changed(
                query("UPDATE users SET quota=?,cap=? WHERE id=?")
                    .bind(q)
                    .bind(c)
                    .bind(i.id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected(),
            )?;
        }
        "reset" | "disable" | "enable" => {
            if i.op == "disable" && i.id == u.id {
                return Err(DENIED);
            }
            if i.op == "reset" {
                changed(
                    query("UPDATE users SET hash=? WHERE id=?")
                        .bind(hash)
                        .bind(i.id)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                )?;
            } else {
                changed(
                    query("UPDATE users SET disabled=? WHERE id=?")
                        .bind(i.op == "disable")
                        .bind(i.id)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                )?;
            }
            query("DELETE FROM sessions WHERE uid=?")
                .bind(i.id)
                .execute(&mut *tx)
                .await?;
            if i.op == "disable" {
                query("DELETE FROM items WHERE uid=? AND kind!='clip'")
                    .bind(i.id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        _ => return Err(BAD),
    }
    tx.commit().await?;
    ok().map(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn usernames_are_unambiguous() {
        assert!(valid_name("ole.larsen-2").is_ok());
        for s in ["", "ole larsen", "one,two", "<b>", "ole\n", &"x".repeat(41)] {
            assert!(valid_name(s).is_err());
        }
    }
}
