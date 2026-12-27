use super::*;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

use tokio_util::io::ReaderStream;

#[derive(FromRow, Default)]
pub struct Item {
    pub id: i64,
    pub uid: i64,
    pub kind: String,
    pub body: String,
    pub path: String,
    pub name: String,
    pub size: i64,
    pub expires: i64,
    pub token: Option<String>,
    pub recipient: Option<i64>,
    pub hash: String,
    pub once: bool,
    pub code: Option<String>,
    pub claim: Option<String>,
    pub approved: bool,
    pub target_device: Option<String>,
    pub sender: String,
    pub request_name: String,
}
impl Item {
    pub fn label(&self) -> String {
        if self.kind == "request" && self.name.is_empty() {
            return t("request").into();
        }
        if self.name.is_empty() {
            self.body.chars().take(80).collect()
        } else {
            self.name.clone()
        }
    }
    pub fn method(&self) -> &str {
        if self.target_device.is_some() {
            t("device")
        } else {
            t(&self.kind)
        }
    }
    pub fn incoming_label(&self) -> String {
        if !self.hash.is_empty() {
            t("protected").to_owned()
        } else if self.once && self.path.is_empty() {
            t("text").to_owned()
        } else {
            self.label()
        }
    }
    pub fn check(&self) -> String {
        self.claim.as_deref().unwrap_or("").chars().take(6).collect()
    }
    pub fn key(&self) -> &str {
        self.token.as_deref().unwrap_or_default()
    }
    pub fn number(&self) -> &str {
        self.code.as_deref().unwrap_or_default()
    }
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Meta {
    kind: String,
    body: String,
    ttl: i64,
    once: bool,
    password: String,
    recipient: String,
    key: String,
    clip: i64,
    note: i64,
    files: usize,
    device: String,
    name: String,
}
fn expiry(ttl: i64) -> Result<i64> {
    if !matches!(ttl, 300 | 3600 | 86400 | 604800) {
        return Err(BAD);
    }
    Ok(now() + ttl)
}
struct Pending(Option<PathBuf>);
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}
async fn access(app: &Config, key: &str, user: i64, device: &str) -> Result<Item> {
    if key.len() != 64 {
        return Err(MISSING);
    }
    Ok(query_as(
        "SELECT items.* FROM items JOIN users ON users.id=uid WHERE NOT disabled AND
          expires>unixepoch() AND NOT used AND  ((token=? AND (kind IN ('link','request') OR
          (kind='user' AND recipient=? AND (target_device IS NULL OR target_device=?)))) OR (claim=? AND kind='code' AND approved))",
    )
    .bind(key)
    .bind(user).bind(device)
    .bind(key)
    .fetch_one(&app.db)
    .await?)
}
async fn check_password(app: &Config, item: &Item, pw: String) -> Result<()> {
    if !item.hash.is_empty() {
        app.limit("password", 10, 60)?;
        auth::verify(app, pw, item.hash.clone()).await.map_err(|e| match e {
            Error(Status::FORBIDDEN, _) => Error(Status::FORBIDDEN, "wrongShare"),
            other => other,
        })?;
    }
    Ok(())
}
pub async fn create(State(app): State<App>, h: HeaderMap, mut multipart: Multipart) -> Api {
    let account = match current(&app, &h).await {
        Ok(user) => Some(user),
        Err(Error(Status::FORBIDDEN, _)) => {
            app.limit("anonymousItem", 24, 60)?;
            None
        }
        Err(e) => return Err(e),
    };
    let _slot = app.uploads.try_acquire().map_err(|_| BUSY)?;
    let mut meta = tokio::time::timeout(Duration::from_secs(30), multipart.next_field())
        .await
        .map_err(|_| BAD)?
        .map_err(|_| BAD)?
        .ok_or(BAD)?;
    if meta.name() != Some("meta") {
        return Err(BAD);
    }
    let mut buf = Vec::new();
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(30), meta.chunk())
        .await
        .map_err(|_| BAD)?
        .map_err(|_| BAD)?
    {
        if buf.len() + chunk.len() > MAX_TEXT * 2 {
            return Err(TOO_BIG);
        }
        buf.extend_from_slice(&chunk);
    }
    drop(meta);
    let mut m: Meta = serde_json::from_slice(&buf).map_err(|_| BAD)?;
    let mut item = Item::default();
    let mut request = None;
    let user = if !m.key.is_empty() {
        app.limit("guestUpload", 12, 60)?;
        let link = access(&app, &m.key, 0, "").await?;
        if link.kind != "request" {
            return Err(DENIED);
        }
        check_password(&app, &link, std::mem::take(&mut m.password)).await?;
        let owner = link.uid;
        request = Some(link);
        m = Meta {
            kind: "clip".into(),
            files: m.files,
            ttl: 86400,
            ..Default::default()
        };
        query_as("SELECT * FROM users WHERE id=? AND NOT disabled")
            .bind(owner)
            .fetch_one(&app.db)
            .await?
    } else {
        account.ok_or(DENIED)?
    };
    if !matches!(
        m.kind.as_str(),
        "user" | "device" | "code" | "link" | "request" | "clip"
    ) {
        return Err(BAD);
    }
    item.uid = user.id;
    let direct = m.kind == "device";
    item.kind = if direct { "user".to_owned() } else { m.kind };
    if item.kind == "request" && !m.name.trim().is_empty() {
        item.name = required(&m.name, 100)?.to_string();
    }
    item.once = m.once && item.kind != "clip";
    let ttl = if item.kind == "code" { 300 } else { m.ttl };
    if item.kind != "clip" {
        if item.kind != "code" {
            item.token = Some(token());
        }
        if !m.password.is_empty() {
            item.hash = auth::hash(&app, m.password).await?;
        }
    }
    let mut guard = Pending(None);
    let expects_file =
        request.is_some() || m.files > 0 || (item.kind != "request" && m.body.is_empty() && m.note == 0 && m.clip == 0);
    if expects_file {
        if item.kind == "request" || m.clip != 0 || m.note != 0 {
            return Err(BAD);
        }
        item.path = token();
        let dest = app.files.join(&item.path);
        let out = fs::File::create_new(&dest).await?;
        guard.0 = Some(dest);
        (item.name, item.size) = uploads::write(&mut multipart, out, m.files.max(1), user.cap.min(user.quota)).await?;
    } else if uploads::next(&mut multipart).await?.is_some() {
        return Err(BAD);
    }
    // No-expiry is an explicit choice reserved for reusable upload requests.
    item.expires = if item.kind == "request" && !item.once && ttl == 0 {
        i64::MAX
    } else {
        expiry(ttl)?
    };
    let mut tx = app.write().await?;
    if request.is_none() {
        auth::ensure_active(&mut tx, &user).await?;
    }
    if let Some(r) = &request {
        item.request_name = r.label();
        changed(
            query("UPDATE items SET used=once WHERE id=? AND expires>unixepoch() AND NOT used")
                .bind(r.id)
                .execute(&mut *tx)
                .await?
                .rows_affected(),
        )?;
    }
    if direct {
        if m.device == user.device_id {
            return Err(BAD);
        }
        query("SELECT 1 FROM sessions WHERE uid=? AND device_id=? AND expires>unixepoch()")
            .bind(user.id)
            .bind(&m.device)
            .fetch_one(&mut *tx)
            .await?;
        item.target_device = Some(m.device);
        item.recipient = Some(user.id);
        item.sender = user.label();
    } else if item.kind == "user" {
        item.recipient = Some(organize::recipient(&mut tx, &m.recipient, user.id).await?);
        item.sender = user.name.clone();
    }
    if item.kind == "code" {
        item.code = Some(format!("{:06}", OsRng.gen_range(0..1_000_000)));
    }
    if m.clip != 0 {
        let src: Item = query_as("SELECT * FROM items WHERE id=? AND uid=? AND kind='clip' AND expires>unixepoch()")
            .bind(m.clip)
            .bind(user.id)
            .fetch_one(&mut *tx)
            .await?;
        item.body = src.body;
        item.name = src.name;
        item.path = src.path;
        item.size = src.size;
    } else if m.note != 0 {
        let (title, body): (String, String) = query_as("SELECT title,body FROM notes WHERE id=? AND uid=?")
            .bind(m.note)
            .bind(user.id)
            .fetch_one(&mut *tx)
            .await?;
        item.body = if title.is_empty() {
            body
        } else {
            format!("{title}\n\n{body}")
        };
    } else if item.path.is_empty() && item.kind != "request" {
        required(&m.body, MAX_TEXT)?;
        item.body = m.body;
    }
    if item.kind == "request" && (m.clip != 0 || m.note != 0) {
        return Err(BAD);
    }
    if item.path.is_empty() {
        item.size = item.body.len() as i64;
    }
    if item.size
        > query_scalar::<_, i64>("SELECT cap FROM users WHERE id=? AND NOT disabled")
            .bind(user.id)
            .fetch_one(&mut *tx)
            .await?
    {
        return Err(TOO_BIG);
    }
    let id = query(
        "INSERT INTO items(uid,kind,body,path,name,size,expires,token,recipient,hash,once,code,
          target_device,source_device,sender,request_name)
          VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(user.id)
    .bind(&item.kind)
    .bind(&item.body)
    .bind(&item.path)
    .bind(&item.name)
    .bind(item.size)
    .bind(item.expires)
    .bind(&item.token)
    .bind(item.recipient)
    .bind(&item.hash)
    .bind(item.once)
    .bind(&item.code)
    .bind(&item.target_device)
    .bind(direct.then_some(&user.device_id))
    .bind(&item.sender)
    .bind(&item.request_name)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    quota(&mut tx, user.id).await?;
    let action = if request.is_some() {
        "uploaded"
    } else if item.kind == "clip" {
        "clip"
    } else {
        "sent"
    };
    log_action(&mut tx, user.id, action, "").await?;
    // Keep the file if commit is interrupted. Startup sweeps any orphan.
    guard.0 = None;
    tx.commit().await?;
    Ok(Json(
        json!({"id":id,"key":item.token,"code":item.code,"expires":item.expires}),
    ))
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Action {
    op: String,
    id: i64,
    key: String,
    code: String,
    password: String,
    check: String,
}
pub async fn share(State(app): State<App>, h: HeaderMap, Json(a): Json<Action>) -> Api {
    match a.op.as_str() {
        "claim" => {
            app.limit("code", 5, 300)?;
            if a.code.len() != 6 || !a.code.bytes().all(|c| c.is_ascii_digit()) {
                return Err(BAD);
            }
            let claim = token();
            changed(
                query(
                    "UPDATE items SET claim=? WHERE code=? AND expires>unixepoch() AND claim IS NULL AND
          NOT used",
                )
                .bind(&claim)
                .bind(a.code)
                .execute(&app.db)
                .await?
                .rows_affected(),
            )?;
            Ok(Json(json!({"key":claim})))
        }
        "status" => {
            app.limit("poll", 180, 60)?;
            let approved: bool =
                query_scalar("SELECT approved FROM items WHERE claim=? AND expires>unixepoch() AND NOT used")
                    .bind(a.key)
                    .fetch_one(&app.db)
                    .await?;
            Ok(Json(json!({"approved":approved})))
        }
        "take" => {
            app.limit("take", 60, 60)?;
            let u = current(&app, &h).await.unwrap_or_default();
            let item = access(&app, &a.key, u.id, &u.device_id).await?;
            if item.kind == "request" {
                return Err(DENIED);
            }
            check_password(&app, &item, a.password).await?;
            let mut tx = app.write().await?;
            if item.kind == "user" {
                auth::ensure_active(&mut tx, &u).await?;
            }
            let response = if item.path.is_empty() {
                changed(
                    query("UPDATE items SET used=once WHERE id=? AND NOT used AND expires>unixepoch()")
                        .bind(item.id)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                )?;
                Json(json!({"body":item.body}))
            } else {
                let ticket = token();
                changed(
                    query(
                        "INSERT INTO tickets SELECT ?,id,unixepoch()+60 FROM items
                               WHERE id=? AND NOT used AND expires>unixepoch()",
                    )
                    .bind(&ticket)
                    .bind(item.id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected(),
                )?;
                Json(json!({"download":ticket}))
            };
            tx.commit().await?;
            Ok(response)
        }
        _ => {
            let u = current(&app, &h).await?;
            if a.op == "watch" {
                let i: Item = query_as(
                    "SELECT * FROM items WHERE uid=? AND id=? AND kind='code' AND expires>unixepoch() AND
          NOT used",
                )
                .bind(u.id)
                .bind(a.id)
                .fetch_one(&app.db)
                .await?;
                return Ok(Json(json!({"check":i.check(),"approved":i.approved})));
            }
            let mut tx = app.write().await?;
            auth::ensure_active(&mut tx, &u).await?;
            match a.op.as_str() {
                "dismiss" => changed(
                    query(
                        "UPDATE items SET dismissed=1 WHERE id IN
                           (SELECT id FROM deliveries WHERE id=? AND receiver=? AND
                            (target_device IS NULL OR target_device=?))",
                    )
                    .bind(a.id)
                    .bind(u.id)
                    .bind(&u.device_id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected(),
                )?,
                "revoke" => changed(
                    query("DELETE FROM items WHERE id=? AND uid=? AND (source_device IS NULL OR source_device=?)")
                        .bind(a.id)
                        .bind(u.id)
                        .bind(&u.device_id)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                )?,
                "approve" | "reject" => changed(
                    query(
                        "UPDATE items SET approved=?,claim=CASE WHEN ? THEN claim ELSE NULL END WHERE uid=? AND
          id=? AND kind='code' AND substr(claim,1,6)=? AND NOT approved AND expires>unixepoch()",
                    )
                    .bind(a.op == "approve")
                    .bind(a.op == "approve")
                    .bind(u.id)
                    .bind(a.id)
                    .bind(a.check)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected(),
                )?,
                _ => return Err(BAD),
            }
            tx.commit().await?;
            ok()
        }
    }
}
async fn stream(app: &Config, item: &Item) -> Result<Response> {
    let file = fs::File::open(app.files.join(&item.path)).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::CONTENT_LENGTH, item.size.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!(
                    "attachment; filename*=UTF-8''{}",
                    utf8_percent_encode(&item.name, NON_ALPHANUMERIC)
                ),
            ),
        ],
        Body::from_stream(ReaderStream::new(file)),
    )
        .into_response())
}
pub async fn download(
    State(app): State<App>,
    Path(key): Path<String>,
    h: HeaderMap,
    method: axum::http::Method,
) -> Result<Response> {
    if method != axum::http::Method::GET {
        return Err(BAD);
    }
    app.limit("downloads", 90, 60)?;
    let u = current(&app, &h).await.unwrap_or_default();
    let mut tx = app.write().await?;
    let id: i64 = query_scalar("DELETE FROM tickets WHERE token=? AND expires>unixepoch() RETURNING item")
        .bind(key)
        .fetch_one(&mut *tx)
        .await?;
    let item: Item = query_as(
        "UPDATE items SET used=once WHERE id=? AND NOT used AND expires>unixepoch() AND
        (kind!='user' OR (recipient=? AND (target_device IS NULL OR target_device=?))) RETURNING *",
    )
    .bind(id)
    .bind(u.id)
    .bind(&u.device_id)
    .fetch_one(&mut *tx)
    .await?;
    if item.kind == "user" {
        auth::ensure_active(&mut tx, &u).await?;
    }
    let response = stream(&app, &item).await?;
    tx.commit().await?;
    Ok(response)
}
pub async fn clip(State(app): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Result<Response> {
    let u = current(&app, &h).await?;
    let item: Item = query_as(
        "SELECT * FROM items WHERE id=? AND uid=? AND kind='clip' AND path!='' AND
          expires>unixepoch()",
    )
    .bind(id)
    .bind(u.id)
    .fetch_one(&app.db)
    .await?;
    stream(&app, &item).await
}
pub async fn cleanup(app: &Config, startup: bool) -> Result<()> {
    for sql in [
        "DELETE FROM sessions WHERE expires<=unixepoch()",
        "DELETE FROM tickets WHERE expires<=unixepoch()",
        "DELETE FROM items WHERE expires<=unixepoch() OR used",
    ] {
        query(sql).execute(&app.db).await?;
    }
    if startup {
        let mut files = fs::read_dir(&app.files).await?;
        while let Some(f) = files.next_entry().await? {
            let name = f.file_name().to_string_lossy().to_string();
            if name.len() == 64 && name.bytes().all(|c| c.is_ascii_hexdigit()) {
                query(
                    "INSERT OR IGNORE INTO trash SELECT ? WHERE NOT EXISTS(SELECT 1 FROM items WHERE
          path=?)",
                )
                .bind(&name)
                .bind(&name)
                .execute(&app.db)
                .await?;
            }
        }
    }
    for path in query_scalar::<_, String>("SELECT path FROM trash")
        .fetch_all(&app.db)
        .await?
    {
        if let Err(e) = fs::remove_file(app.files.join(&path)).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            continue;
        }
        query("DELETE FROM trash WHERE path=?")
            .bind(path)
            .execute(&app.db)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_ttl_allowlist() {
        for ttl in [300, 3600, 86400, 604800] {
            let start = now();
            let end = expiry(ttl).ok().unwrap();
            assert!((start + ttl..=now() + ttl).contains(&end));
        }
        for ttl in [-1, 0, 301, 604801, i64::MAX] {
            assert!(expiry(ttl).is_err());
        }
    }
}
