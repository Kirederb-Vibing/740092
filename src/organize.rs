use super::*;
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Edit {
    op: String,
    id: i64,
    version: i64,
    body: String,
    title: String,
    list: i64,
    deadline: String,
    priority: i64,
    url: String,
    icon: String,
    position: i64,
    global: bool,
}
pub async fn recipient(tx: &mut Tx, name: &str, uid: i64) -> Result<i64> {
    query_scalar("SELECT id FROM users WHERE name=? AND id!=? AND NOT disabled")
        .bind(name.trim())
        .bind(uid)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error(Status::BAD_REQUEST, "unknownUser"))
}
async fn list_access(tx: &mut Tx, list: i64, uid: i64) -> Result<i64> {
    Ok(
        query_scalar("SELECT lists.uid FROM lists JOIN access ON list=id WHERE id=? AND access.uid=?")
            .bind(list)
            .bind(uid)
            .fetch_one(&mut **tx)
            .await?,
    )
}
pub async fn edit(State(app): State<App>, h: HeaderMap, Json(i): Json<Edit>) -> Api {
    let u = current(&app, &h).await?;
    let uid = u.id;
    if i.body.len() > MAX_TEXT || i.title.chars().count() > 300 || i.body.contains('\0') || i.title.contains('\0') {
        return Err(TOO_BIG);
    }
    let mut tx = app.write().await?;
    auth::ensure_active(&mut tx, &u).await?;
    let mut payer = uid;
    let mut id = i.id;
    let mut version = 0;
    let label = match i.op.as_str() {
        "list" | "shortcut" => i.title.as_str(),
        _ => "",
    };
    let mut deleting = false;
    match i.op.as_str() {
        "note" => {
            if i.title.trim().is_empty() && i.body.trim().is_empty() {
                return Err(BAD);
            }
            if id == 0 {
                id = query("INSERT INTO notes(uid,title,body) VALUES(?,?,?)")
                    .bind(uid)
                    .bind(&i.title)
                    .bind(&i.body)
                    .execute(&mut *tx)
                    .await?
                    .last_insert_rowid();
                version = 1;
            } else {
                version = query_scalar(
                    "UPDATE notes SET title=?,body=?,updated=unixepoch(),version=version+1 WHERE id=? AND
          uid=? AND version=? RETURNING version",
                )
                .bind(&i.title)
                .bind(&i.body)
                .bind(id)
                .bind(uid)
                .bind(i.version)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(Error(Status::CONFLICT, "conflict"))?;
            }
        }
        "pin" => {
            changed(
                query("UPDATE notes SET pinned=NOT pinned WHERE id=? AND uid=?")
                    .bind(id)
                    .bind(uid)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected(),
            )?;
        }
        "list" => {
            required(&i.title, 100)?;
            id = query("INSERT INTO lists(uid,name) VALUES(?,?)")
                .bind(uid)
                .bind(&i.title)
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
        }
        "invite" | "remove" => {
            query("SELECT 1 FROM lists WHERE uid=? AND id=?")
                .bind(uid)
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
            if i.op == "invite" {
                let other = recipient(&mut tx, &i.title, uid).await?;
                query("INSERT INTO members VALUES(?,?)")
                    .bind(id)
                    .bind(other)
                    .execute(&mut *tx)
                    .await?;
            } else {
                changed(
                    query("DELETE FROM members WHERE list=? AND uid=(SELECT id FROM users WHERE name=?)")
                        .bind(id)
                        .bind(&i.title)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                )?;
                deleting = true;
            }
        }
        "lines" | "task" => {
            let list = if i.list == 0 {
                query_scalar("SELECT min(id) FROM lists WHERE uid=?")
                    .bind(uid)
                    .fetch_one(&mut *tx)
                    .await?
            } else {
                i.list
            };
            payer = list_access(&mut tx, list, uid).await?;
            if i.op == "lines" {
                let body: String = query_scalar("SELECT body FROM notes WHERE id=? AND uid=?")
                    .bind(id)
                    .bind(uid)
                    .fetch_one(&mut *tx)
                    .await?;
                let mut count = 0;
                for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    count += 1;
                    if count > 500 {
                        return Err(TOO_BIG);
                    }
                    query("INSERT INTO tasks(list,body) VALUES(?,?)")
                        .bind(list)
                        .bind(required(line, 2000)?)
                        .execute(&mut *tx)
                        .await?;
                }
                if count == 0 {
                    return Err(BAD);
                }
            } else {
                let body = required(&i.body, 2000)?;
                if !(0..=2).contains(&i.priority)
                    || (!i.deadline.is_empty()
                        && (i.deadline.len() != 10
                            || !query_scalar::<_, bool>("SELECT date(?) IS ?")
                                .bind(&i.deadline)
                                .bind(&i.deadline)
                                .fetch_one(&mut *tx)
                                .await?))
                {
                    return Err(BAD);
                }
                if id == 0 {
                    id = query("INSERT INTO tasks(list,body,deadline,priority) VALUES(?,?,?,?)")
                        .bind(list)
                        .bind(body)
                        .bind(&i.deadline)
                        .bind(i.priority)
                        .execute(&mut *tx)
                        .await?
                        .last_insert_rowid();
                } else {
                    changed(
                        query(
                            "UPDATE tasks SET body=?,deadline=?,priority=?,updated=unixepoch() WHERE id=? AND
          list=?",
                        )
                        .bind(body)
                        .bind(&i.deadline)
                        .bind(i.priority)
                        .bind(id)
                        .bind(list)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                    )?;
                }
            }
        }
        "toggle" => {
            changed(
                query(
                    "UPDATE tasks SET done=NOT done,updated=unixepoch() WHERE id=? AND list IN(SELECT list
          FROM access WHERE uid=?)",
                )
                .bind(id)
                .bind(uid)
                .execute(&mut *tx)
                .await?
                .rows_affected(),
            )?;
        }
        "shortcut" => {
            if i.global && !u.admin {
                return Err(DENIED);
            }
            let url = url::Url::parse(required(&i.url, 2048)?).map_err(|_| BAD)?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.has_host()
                || !matches!(
                    i.icon.as_str(),
                    "globe" | "photo" | "file" | "tool" | "cloud" | "star" | "grid" | "link"
                )
            {
                return Err(BAD);
            }
            let name = required(&i.title, 100)?;
            if id == 0 {
                id = query("INSERT INTO shortcuts(uid,name,url,icon,position,global) VALUES(?,?,?,?,?,?)")
                    .bind(uid)
                    .bind(name)
                    .bind(url.as_str())
                    .bind(&i.icon)
                    .bind(i.position)
                    .bind(i.global)
                    .execute(&mut *tx)
                    .await?
                    .last_insert_rowid();
            } else {
                changed(
                    query("UPDATE shortcuts SET name=?,url=?,icon=?,position=?,global=? WHERE id=? AND uid=?")
                        .bind(name)
                        .bind(url.as_str())
                        .bind(&i.icon)
                        .bind(i.position)
                        .bind(i.global)
                        .bind(id)
                        .bind(uid)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                )?;
            }
        }
        "snippet" => {
            required(&i.body, MAX_TEXT)?;
            if id == 0 {
                id = query("INSERT INTO snippets(uid,title,body) VALUES(?,?,?)")
                    .bind(uid)
                    .bind(&i.title)
                    .bind(&i.body)
                    .execute(&mut *tx)
                    .await?
                    .last_insert_rowid();
            } else {
                changed(
                    query("UPDATE snippets SET title=?,body=? WHERE id=? AND uid=?")
                        .bind(&i.title)
                        .bind(&i.body)
                        .bind(id)
                        .bind(uid)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                )?;
            }
        }
        "deleteTask" | "deleteNote" | "deleteSnippet" | "deleteShortcut" | "deleteList" => {
            if i.op == "deleteNote" && i.version != 0 {
                let current: i64 = query_scalar("SELECT version FROM notes WHERE id=? AND uid=?")
                    .bind(id)
                    .bind(uid)
                    .fetch_one(&mut *tx)
                    .await?;
                if current != i.version {
                    return Err(Error(Status::CONFLICT, "conflict"));
                }
            }
            let sql = match i.op.as_str() {
                "deleteTask" => "DELETE FROM tasks WHERE id=? AND list IN(SELECT list FROM access WHERE uid=?)",
                "deleteNote" => "DELETE FROM notes WHERE id=? AND uid=?",
                "deleteSnippet" => "DELETE FROM snippets WHERE id=? AND uid=?",
                "deleteShortcut" => "DELETE FROM shortcuts WHERE id=? AND uid=?",
                _ => {
                    "DELETE FROM lists WHERE id=? AND uid=? AND id!=(SELECT min(b.id) FROM lists b WHERE
          b.uid=lists.uid)"
                }
            };
            changed(query(sql).bind(id).bind(uid).execute(&mut *tx).await?.rows_affected())?;
            deleting = true;
        }
        _ => return Err(BAD),
    }
    if !deleting && !matches!(i.op.as_str(), "toggle" | "pin") {
        quota(&mut tx, payer).await?;
    }
    if version <= 1 {
        log_action(&mut tx, uid, &i.op, label).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"id":id,"version":version})))
}
