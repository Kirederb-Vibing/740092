use super::*;
use axum::extract::Query;
use axum::response::Redirect;

pub async fn asset(Path(name): Path<String>) -> Result<Response> {
    let (mime, bytes): (&str, &[u8]) = match name.as_str() {
        "da.js" => (
            "text/javascript",
            concat!("const da=", include_str!("../static/da.json")).as_bytes(),
        ),
        "app.css" => ("text/css", include_bytes!("../static/app.css")),
        "app.js" => ("text/javascript", include_bytes!("../static/app.js")),
        "icons.svg" => ("image/svg+xml", include_bytes!("../static/icons.svg")),
        "logo.svg" => ("image/svg+xml", include_bytes!("../static/logo.svg")),
        "192.png" => ("image/png", include_bytes!("../static/192.png")),
        "512.png" => ("image/png", include_bytes!("../static/512.png")),
        "manifest.webmanifest" => (
            "application/manifest+json",
            include_bytes!("../static/manifest.webmanifest"),
        ),
        _ => return Err(MISSING),
    };
    Ok(([(header::CONTENT_TYPE, mime)], bytes).into_response())
}

#[derive(Deserialize)]
pub struct Qr {
    body: String,
}
pub async fn qr(State(app): State<App>, h: HeaderMap, Json(q): Json<Qr>) -> Result<Response> {
    current(&app, &h).await?;
    required(&q.body, 1600)?;
    let image = qrcode::QrCode::new(q.body)
        .map_err(|_| BAD)?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(300, 300)
        .build();
    Ok(([(header::CONTENT_TYPE, "image/svg+xml")], image).into_response())
}
#[derive(FromRow)]
struct Note {
    id: i64,
    title: String,
    body: String,
    pinned: bool,
    version: i64,
    updated: i64,
}
#[derive(FromRow)]
struct Task {
    id: i64,
    body: String,
    deadline: String,
    done: bool,
    priority: i64,
    list: i64,
    name: String,
}
#[derive(FromRow)]
struct List {
    id: i64,
    uid: i64,
    name: String,
    members: String,
}
#[derive(FromRow)]
struct Shortcut {
    id: i64,
    uid: i64,
    name: String,
    url: String,
    icon: String,
    global: bool,
    position: i64,
}
#[derive(FromRow)]
struct Activity {
    action: String,
    label: String,
    created: i64,
}
impl Activity {
    fn event(&self) -> &str {
        t(&format!("event_{}", self.action))
    }
}
#[derive(FromRow)]
struct Snippet {
    id: i64,
    title: String,
    body: String,
}
#[derive(Template, Default)]
#[template(path = "app.html")]
struct Page {
    page: String,
    user: User,
    used: i64,
    notes: Vec<Note>,
    tasks: Vec<Task>,
    lists: Vec<List>,
    items: Vec<Item>,
    links: Vec<Shortcut>,
    recent: Vec<Activity>,
    users: Vec<User>,
    snippets: Vec<Snippet>,
    counts: (i64, i64, i64, i64),
    q: String,
    key: String,
    kind: String,
    locked: bool,
    check: String,
    quota: i64,
    cap: i64,
}
impl Page {
    fn shortcuts(&self) -> [(&'static str, &'static str, i64); 3] {
        [
            ("notes", "note", self.counts.0),
            ("tasks", "tasks", self.counts.1),
            ("clipboard", "clipboard", self.counts.2),
        ]
    }
    fn html(&self) -> Result<Response> {
        Ok(Html(self.render().map_err(|_| INTERNAL)?).into_response())
    }
    fn title(&self) -> &str {
        if self.page == "public" {
            t("receive")
        } else {
            t(&self.page)
        }
    }
    fn initial(&self) -> String {
        self.user.name.chars().take(2).collect::<String>().to_uppercase()
    }
    fn percent(&self) -> i64 {
        (100 * self.used / self.user.quota.max(1)).min(100)
    }
    fn navigation(&self) -> [(&'static str, &'static str, &'static str); 7] {
        [
            ("home", "home", "/"),
            ("shares", "swap", "/shares"),
            ("notes", "note", "/notes"),
            ("tasks", "tasks", "/tasks"),
            ("clipboard", "clipboard", "/clipboard"),
            ("shortcuts", "grid", "/shortcuts"),
            ("tools", "tool", "/tools"),
        ]
    }
}
pub async fn public(State(app): State<App>, Path(key): Path<String>) -> Result<Response> {
    app.limit("public", 120, 60)?;
    let mut p = Page {
        page: "public".into(),
        key,
        ..Default::default()
    };
    let item: Option<Item> = query_as(
        "SELECT * FROM items WHERE expires>unixepoch() AND NOT used AND ((token=? AND kind IN
          ('link','request')) OR claim=?)",
    )
    .bind(&p.key)
    .bind(&p.key)
    .fetch_optional(&app.db)
    .await?;
    if let Some(i) = item {
        p.locked = !i.hash.is_empty();
        p.kind = if i.kind == "code" && !i.approved {
            "waiting".into()
        } else {
            i.kind.clone()
        };
        p.check = i.check();
    } else {
        p.kind = "missing".into()
    }
    p.html()
}
pub async fn home(State(app): State<App>, h: HeaderMap) -> Result<Response> {
    page(State(app), h, Path("home".into()), Query(Search::default())).await
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Search {
    q: String,
}
pub async fn page(
    State(app): State<App>,
    h: HeaderMap,
    Path(page): Path<String>,
    Query(search): Query<Search>,
) -> Result<Response> {
    let db = &app.db;
    let mut p = Page {
        page: page.clone(),
        quota: app.quota / MB,
        cap: app.cap / MB,
        ..Default::default()
    };
    if page == "receive" {
        app.limit("public", 120, 60)?;
        return p.html();
    }
    if !matches!(
        page.as_str(),
        "home" | "notes" | "tasks" | "shares" | "clipboard" | "shortcuts" | "tools" | "admin" | "search"
    ) {
        return Err(MISSING);
    }
    p.user = match current(&app, &h).await {
        Ok(u) => u,
        Err(Error(Status::FORBIDDEN, _)) => {
            app.limit("public", 120, 60)?;
            if page != "home" {
                return Ok(Redirect::to("/").into_response());
            }
            p.page = if query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users)")
                .fetch_one(db)
                .await?
            {
                "login"
            } else {
                "setup"
            }
            .into();
            return p.html();
        }
        Err(e) => return Err(e),
    };
    let id = p.user.id;
    p.used = query_scalar("SELECT coalesce(sum(bytes),0) FROM storage WHERE uid=?")
        .bind(id)
        .fetch_one(db)
        .await?;
    p.counts = query_as(
        "SELECT (SELECT count(*) FROM notes WHERE uid=?1),(SELECT count(*) FROM tasks JOIN
          access USING(list) WHERE uid=?1 AND NOT done),(SELECT count(*) FROM items WHERE uid=?1
          AND kind='clip' AND expires>unixepoch()),(SELECT count(*) FROM items WHERE
          recipient=?1 AND expires>unixepoch() AND NOT used)",
    )
    .bind(id)
    .fetch_one(db)
    .await?;
    let home = page == "home";
    let searching = page == "search";
    if search.q.len() > 150 {
        return Err(BAD);
    }
    p.q = search.q;
    let pattern = format!(
        "%{}%",
        p.q.replace('Æ', "æ")
            .replace('Ø', "ø")
            .replace('Å', "å")
            .replace('!', "!!")
            .replace('%', "!%")
            .replace('_', "!_")
    );
    if home || searching || page == "notes" {
        p.notes = query_as(
            "SELECT * FROM notes WHERE uid=? AND (NOT ? OR pinned) AND
          (replace(replace(replace(title,'Æ','æ'),'Ø','ø'),'Å','å') LIKE ? ESCAPE '!' OR
          replace(replace(replace(body,'Æ','æ'),'Ø','ø'),'Å','å') LIKE ? ESCAPE '!') ORDER BY
          pinned DESC,updated DESC,id DESC LIMIT ?",
        )
        .bind(id)
        .bind(home)
        .bind(&pattern)
        .bind(&pattern)
        .bind(if home { 3 } else { -1 })
        .fetch_all(db)
        .await?;
    }
    p.lists = query_as(
        "SELECT l.*,coalesce((SELECT group_concat(name,', ') FROM users JOIN members ON
          users.id=members.uid WHERE members.list=l.id),'') members FROM lists l WHERE id IN
          (SELECT list FROM access WHERE uid=?) ORDER BY l.uid!=?,id",
    )
    .bind(id)
    .bind(id)
    .fetch_all(db)
    .await?;
    if home || searching || page == "tasks" {
        p.tasks = query_as(
            "SELECT tasks.*,lists.name FROM tasks JOIN lists ON lists.id=tasks.list WHERE
          tasks.list IN(SELECT list FROM access WHERE uid=?) AND (NOT ? OR NOT done) AND
          replace(replace(replace(body,'Æ','æ'),'Ø','ø'),'Å','å') LIKE ? ESCAPE '!' ORDER BY
          done,priority DESC,deadline='',deadline,tasks.id DESC LIMIT ?",
        )
        .bind(id)
        .bind(home)
        .bind(&pattern)
        .bind(if home { 5 } else { -1 })
        .fetch_all(db)
        .await?;
    }
    if home || page == "shortcuts" {
        p.links = query_as("SELECT * FROM shortcuts WHERE uid=? OR global ORDER BY position,id")
            .bind(id)
            .fetch_all(db)
            .await?;
    }
    if page == "shares" {
        p.items = query_as(
            "SELECT * FROM items WHERE (uid=? OR recipient=?) AND kind!='clip' AND NOT used AND
          expires>unixepoch() ORDER BY id DESC",
        )
        .bind(id)
        .bind(id)
        .fetch_all(db)
        .await?;
    }
    if page == "clipboard" || searching {
        p.items = query_as(
            "SELECT * FROM items WHERE uid=? AND kind='clip' AND expires>unixepoch() AND
          (replace(replace(replace(body,'Æ','æ'),'Ø','ø'),'Å','å') LIKE ? ESCAPE '!' OR
          replace(replace(replace(name,'Æ','æ'),'Ø','ø'),'Å','å') LIKE ? ESCAPE '!') ORDER BY id
          DESC",
        )
        .bind(id)
        .bind(&pattern)
        .bind(&pattern)
        .fetch_all(db)
        .await?;
    }
    if page == "tools" {
        p.snippets = query_as("SELECT * FROM snippets WHERE uid=? ORDER BY id DESC")
            .bind(id)
            .fetch_all(db)
            .await?;
    }
    if page == "admin" {
        if !p.user.admin {
            return Err(DENIED);
        }
        p.users = query_as("SELECT * FROM users ORDER BY id").fetch_all(db).await?;
    }
    if home {
        p.recent = query_as("SELECT * FROM activity WHERE uid=? ORDER BY id DESC LIMIT 5")
            .bind(id)
            .fetch_all(db)
            .await?;
    }
    p.html()
}
