//! Promise Factory の受け口 (axum)。
mod access;
mod agents;
mod factory;
mod live;
/// 関所は別のクレート (gate/)。Workers では同じコードを WASM で使う
mod lifecycle {
    pub use pf_gate::*;
}
mod runner;
mod store;

use axum::body::Bytes;
use axum::extract::{Path as P, State};
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use factory::{now, App, Job, Shared};
use lifecycle::{Event, Life, Role, Status};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use store::{Ch, Project, User};

struct ApiErr(StatusCode, String);
impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
impl From<anyhow::Error> for ApiErr {
    fn from(e: anyhow::Error) -> Self {
        ApiErr(StatusCode::BAD_REQUEST, e.to_string())
    }
}
fn bad(msg: &str) -> ApiErr {
    ApiErr(StatusCode::BAD_REQUEST, msg.to_string())
}
fn forbidden() -> ApiErr {
    ApiErr(StatusCode::FORBIDDEN, "この操作は管理者だけができます".into())
}
type Api = Result<Json<Value>, ApiErr>;

/// だれが操作しているか。
/// 公開するとき: Cloudflare Access が付ける署名つきの札 (JWT) を検証して、その中のメールを使う。
/// 手元で試すとき: PF_DEV_USER の人として扱う。見出しのメールだけを信じることはしない。
async fn user_of(app: &App, h: &HeaderMap) -> Result<User, ApiErr> {
    let login = || ApiErr(StatusCode::UNAUTHORIZED, "ログインが必要です".into());
    let email = match (&app.access, &app.dev_user) {
        (Some(access), _) => {
            let token = match h.get("cf-access-jwt-assertion").and_then(|v| v.to_str().ok()) {
                Some(t) => t,
                None if is_owner(app, h) => {
                    let email = app.admins.first().cloned().unwrap_or_else(|| "owner@local".into());
                    return Ok(store::user_get(&app.db, &email).await?.unwrap_or(User { name: "owner".into(), email, role: "admin".into() }));
                }
                None if guest_open(app) => return Ok(User { email: GUEST.into(), name: "ゲスト".into(), role: "employee".into() }),
                None => return Err(login()),
            };
            access.verify(token).await.map_err(|e| ApiErr(StatusCode::UNAUTHORIZED, format!("ログインを確かめられませんでした: {e}")))?
        }
        (None, Some(dev)) => dev.clone(),
        (None, None) => return Err(login()),
    };
    if let Some(u) = store::user_get(&app.db, &email).await? {
        return Ok(u);
    }
    // 初めての人。管理者の一覧にあるか、まだ管理者が 1 人もいなければ管理者にする
    let role = if app.admins.contains(&email) || store::admin_count(&app.db).await? == 0 { "admin" } else { "employee" };
    let u = User { name: email.split('@').next().unwrap_or(&email).to_string(), email, role: role.into() };
    store::user_put(&app.db, &u).await?;
    Ok(u)
}

const GUEST: &str = "guest@public";

/// 期限つきの公開の最中か
fn guest_open(app: &App) -> bool {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(u64::MAX);
    app.guest_until.is_some_and(|until| now < until)
}

fn is_owner(app: &App, h: &HeaderMap) -> bool {
    match (&app.owner_key, h.get("x-pf-key").and_then(|v| v.to_str().ok())) {
        (Some(key), Some(sent)) => key.len() >= 24 && key.len() == sent.len() && key.bytes().zip(sent.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0,
        _ => false,
    }
}

/// ログインなしの人 (ゲスト) が触れるのはデモのプロジェクトだけ
async fn guest_guard(State(app): State<Shared>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if app.access.is_some() && req.headers().get("cf-access-jwt-assertion").is_none() && !is_owner(&app, req.headers()) {
        let path = req.uri().path().to_string();
        if let Some(pid) = path.strip_prefix("/api/p/").or_else(|| path.strip_prefix("/p/")).and_then(|r| r.split('/').next()) {
            match store::project_get(&app.db, pid).await {
                Ok(Some(p)) if p.kind == "demo" && guest_open(&app) => {}
                _ => return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "ログインが必要です" }))).into_response(),
            }
        }
    }
    next.run(req).await
}

/// その画面での役割。デモでは見え方を切り替えられる。本番は登録された役割のまま
fn role_in(p: &Project, u: &User, h: &HeaderMap) -> Role {
    let as_admin = match (p.kind.as_str(), h.get("x-pf-view-as").and_then(|v| v.to_str().ok())) {
        ("demo", Some(v)) => v == "admin",
        _ => u.role == "admin",
    };
    if as_admin { Role::Admin } else { Role::Employee }
}

async fn project(app: &App, pid: &str) -> Result<Project, ApiErr> {
    store::project_get(&app.db, pid).await?.ok_or(ApiErr(StatusCode::NOT_FOUND, "プロジェクトがありません".into()))
}

/// 時間のかかる処理を裏で動かす。1 つのプロジェクトで同時に動くのは 1 つだけ
fn background<F>(app: &Shared, pid: &str, cid: Option<&str>, label: &str, fut: F) -> Result<(), ApiErr>
where
    F: Future<Output = anyhow::Result<()>> + Send + 'static,
{
    {
        let mut jobs = app.jobs.lock().unwrap();
        if jobs.contains_key(pid) {
            return Err(bad("別の処理が動いています。終わるまでお待ちください"));
        }
        jobs.insert(pid.to_string(), Job { label: label.to_string(), step: String::new(), started: Instant::now() });
    }
    let (app, pid, cid) = (app.clone(), pid.to_string(), cid.map(String::from));
    tokio::spawn(async move {
        if let Err(e) = fut.await {
            eprintln!("[{pid}] 失敗: {e}");
            match &cid {
                Some(c) => app.fail_change(&pid, c, &e.to_string()).await,
                None => {
                    if let Ok(Some(mut p)) = store::project_get(&app.db, &pid).await {
                        if p.version == 0 {
                            p.ingest = Some(json!({ "status": "失敗", "error": e.to_string() }));
                            let _ = store::project_put(&app.db, &p).await;
                        }
                    }
                }
            }
        }
        app.jobs.lock().unwrap().remove(&pid);
    });
    Ok(())
}

fn described(cases: &Value) -> Value {
    runner::describe_cases(&serde_json::from_value::<Vec<runner::Case>>(cases.clone()).unwrap_or_default())
}

// ================= 読む口 =================
async fn me(State(app): State<Shared>, h: HeaderMap) -> Api {
    let u = user_of(&app, &h).await?;
    Ok(Json(json!({ "email": u.email, "name": u.name, "role": u.role, "dev": app.access.is_none() })))
}

async fn projects(State(app): State<Shared>, h: HeaderMap) -> Api {
    user_of(&app, &h).await?;
    let list = store::projects_list(&app.db).await?;
    Ok(Json(json!(list.iter().map(|p| json!({ "id": p.id, "name": p.name, "kind": p.kind, "version": p.version })).collect::<Vec<_>>())))
}

async fn state(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap) -> Api {
    let u = user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    let role = role_in(&p, &u, &h);
    let promises = store::promises_list(&app.db, &pid).await?;
    let changes = store::changes_list(&app.db, &pid).await?;
    let job = app.jobs.lock().unwrap().get(&pid).map(|j| json!({ "label": j.label, "step": j.step, "seconds": j.started.elapsed().as_secs() }));
    let ingest = p.ingest.clone().map(|mut i| {
        if let Some(cs) = i["candidates"].as_array_mut() {
            for c in cs {
                c["described"] = described(&c["cases"]);
            }
        }
        i
    });
    let notebook = (p.version > 0).then(|| json!({
        "version": p.version, "acceptedBy": p.accepted_by, "acceptedAt": p.accepted_at, "general": p.general,
        "promises": promises.iter().map(|x| { let mut x = x.clone(); x["described"] = described(&x["cases"]); x }).collect::<Vec<_>>(),
    }));
    let changes: Vec<Value> = changes.iter().map(|c| {
        let mut d = c.data.clone();
        if let Some(ts) = d["plan"]["targets"].as_array_mut() {
            for t in ts {
                t["described"] = described(&t["cases"]);
                if !t["before"].is_null() {
                    t["beforeDescribed"] = described(&t["before"]["cases"]);
                }
            }
        }
        d["id"] = json!(c.id);
        d["request"] = json!(c.request);
        d["by"] = json!(c.by_name);
        d["at"] = json!(c.created_at);
        d["life"] = json!(c.life);
        d["status"] = json!(c.life.status.label());
        d["key"] = json!(c.life.status);
        d["inProgress"] = json!(c.life.status.in_progress());
        d
    }).collect();
    Ok(Json(json!({
        "me": { "email": u.email, "name": u.name, "role": role, "realRole": u.role },
        "project": { "id": p.id, "name": p.name, "kind": p.kind, "docName": p.doc_name, "docText": p.doc_text, "startCmd": p.start_cmd },
        "job": job, "live": live::recent(&pid, 80), "working": if job.is_none() { vec![] } else { live::working(&pid) }, "ingest": ingest, "notebook": notebook, "changes": changes,
        "strategy": p.strategy, "metrics": app.metrics(&p, None).await,
        "events": store::events_list(&app.db, &pid).await?, "runs": store::runs_list(&app.db, &pid).await?,
        "maxRepairs": lifecycle::MAX_REPAIRS,
    })))
}

async fn agent_cards() -> Json<Value> {
    Json(agents::cards())
}

// ================= 管理者の口 =================
async fn ingest(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap) -> Api {
    let u = user_of(&app, &h).await?;
    let mut p = project(&app, &pid).await?;
    if role_in(&p, &u, &h) != Role::Admin {
        return Err(forbidden());
    }
    if p.version > 0 {
        return Err(bad("約束はすでに登録されています"));
    }
    p.ingest = Some(json!({ "status": "読み込み中" }));
    store::project_put(&app.db, &p).await?;
    let (a, id) = (app.clone(), pid.clone());
    background(&app, &pid, None, "文書を読み込んでいます", async move { a.ingest(&id).await })?;
    Ok(Json(json!({ "ok": true })))
}

async fn accept(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap) -> Api {
    let u = user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    if role_in(&p, &u, &h) != Role::Admin {
        return Err(forbidden());
    }
    app.accept(&pid, &u.name).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn set_policy(State(app): State<Shared>, P((pid, prid)): P<(String, String)>, h: HeaderMap, Json(b): Json<Value>) -> Api {
    let u = user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    if role_in(&p, &u, &h) != Role::Admin {
        return Err(forbidden());
    }
    let mut pr = store::promises_list(&app.db, &pid).await?.into_iter().find(|x| x["id"] == prid.as_str()).ok_or(bad("約束がありません"))?;
    let level = |k: &str| if b[k] == "現場" { "現場" } else { "要確認" };
    let range = match (b["min"].as_u64(), b["max"].as_u64()) {
        (Some(lo), Some(hi)) if lo <= hi => json!({ "min": lo, "max": hi }),
        _ => Value::Null,
    };
    pr["policy"]["change"] = json!(level("change"));
    pr["policy"]["fix"] = json!(level("fix"));
    pr["policy"]["range"] = range;
    pr["policy"]["note"] = json!(format!("{} が {} に設定", u.name, now()));
    store::promise_put(&app.db, &pid, &pr).await?;
    store::event_add(&app.db, &pid, &now(), &u.name, "範囲の変更", &format!("{} の変えてよい範囲を変更しました: 中身の変更 = {}、文書どおりに直す = {}", prid, level("change"), level("fix"))).await?;
    app.export(&pid).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn reset_demo(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap) -> Api {
    let u = user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    if p.kind != "demo" {
        return Err(bad("やり直せるのはデモだけです"));
    }
    if role_in(&p, &u, &h) != Role::Admin {
        return Err(forbidden());
    }
    if app.jobs.lock().unwrap().contains_key(&pid) {
        return Err(bad("処理が終わってからやり直してください"));
    }
    app.stop_app(p.port_base + 2).await;
    store::project_clear(&app.db, &pid).await?;
    refresh_demo_doc(&app, &pid).await?;
    seed_demo_files(&app, &p).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn users(State(app): State<Shared>, h: HeaderMap) -> Api {
    if user_of(&app, &h).await?.role != "admin" {
        return Err(forbidden());
    }
    Ok(Json(json!(store::users_list(&app.db).await?)))
}

async fn put_user(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Value>) -> Api {
    let me = user_of(&app, &h).await?;
    if me.role != "admin" {
        return Err(forbidden());
    }
    let email = b["email"].as_str().unwrap_or("").trim().to_lowercase();
    if !email.contains('@') {
        return Err(bad("メールアドレスを入れてください"));
    }
    let role = if b["role"] == "admin" { "admin" } else { "employee" };
    if email == me.email && role != "admin" {
        return Err(bad("自分自身を管理者から外すことはできません"));
    }
    let name = b["name"].as_str().filter(|n| !n.trim().is_empty()).map(String::from).unwrap_or_else(|| email.split('@').next().unwrap_or("").to_string());
    store::user_put(&app.db, &User { email, name, role: role.into() }).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn create_project(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Value>) -> Api {
    let u = user_of(&app, &h).await?;
    if u.role != "admin" {
        return Err(forbidden());
    }
    let get = |k: &str| b[k].as_str().unwrap_or("").trim().to_string();
    let (name, source, cmd, doc_name, doc_text) = (get("name"), get("sourceDir"), get("startCmd"), get("docName"), get("docText"));
    if name.is_empty() || source.is_empty() || cmd.is_empty() || doc_text.is_empty() {
        return Err(bad("名前・アプリの場所・起動の命令・文書の本文を入れてください"));
    }
    let src = PathBuf::from(&source);
    if !src.is_absolute() || !src.is_dir() {
        return Err(bad("アプリの場所は、このサーバー上のフォルダを絶対パスで指定してください"));
    }
    let list = store::projects_list(&app.db).await?;
    let id = format!("live{}", list.iter().filter(|p| p.kind == "live").count() + 1);
    let p = Project { id: id.clone(), name, kind: "live".into(), start_cmd: cmd, port_base: store::next_port_base(&app.db, std::env::var("PF_PORT_FIRST").ok().and_then(|x| x.parse().ok()).unwrap_or(4210)).await?, doc_name: if doc_name.is_empty() { "引き継ぎ文書".into() } else { doc_name }, doc_text, version: 0, general: json!({}), accepted_by: None, accepted_at: None, ingest: None, strategy: json!({}) };
    let dir = app.app_dir(&id);
    let _ = std::fs::remove_dir_all(app.dir(&id));
    copy_tree(&src, &dir)?;
    store::project_put(&app.db, &p).await?;
    store::event_add(&app.db, &id, &now(), &u.name, "プロジェクトの登録", &format!("アプリ「{}」を登録しました (もとの場所: {source})", p.name)).await?;
    if let Err(e) = app.start_app(&dir, p.port_base + 1, &p.start_cmd).await {
        return Ok(Json(json!({ "ok": true, "id": id, "warning": format!("登録はしましたが、アプリを起動できませんでした。起動の命令と PORT の扱いを確かめてください ({e})") })));
    }
    Ok(Json(json!({ "ok": true, "id": id })))
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let name = e.file_name();
        if name == ".git" || name == "target" {
            continue;
        }
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &to.join(&name))?;
        } else {
            std::fs::copy(e.path(), to.join(&name))?;
        }
    }
    Ok(())
}

// ================= 変更依頼の口 =================
/// 変更依頼を 1 件作って、計画から検証までを裏で始める。効果の約束があれば data に入れて渡す
async fn new_change(app: &Shared, pid: &str, u: &User, request: String, data: Value) -> Result<String, ApiErr> {
    let p = project(app, pid).await?;
    if p.version == 0 {
        return Err(bad("まだ約束が登録されていません。管理者が文書を読み込むと、依頼を出せるようになります"));
    }
    if request.is_empty() {
        return Err(bad("依頼の内容を入れてください"));
    }
    let list = store::changes_list(&app.db, pid).await?;
    if list.iter().any(|c| c.life.status.in_progress()) {
        return Err(bad("進行中の変更があります。確定するか取り下げてから、次の依頼を出してください"));
    }
    if app.jobs.lock().unwrap().contains_key(pid) {
        return Err(bad("別の処理が動いています。終わるまでお待ちください"));
    }
    let seq = list.len() as i32 + 1;
    let ch = Ch { pid: pid.to_string(), id: format!("C{seq:03}"), seq, request, by_email: u.email.clone(), by_name: u.name.clone(), life: Life::initial(), data, created_at: now() };
    store::change_put(&app.db, &ch).await?;
    let (a, id, cid) = (app.clone(), pid.to_string(), ch.id.clone());
    background(app, pid, Some(&ch.id), "AI が計画を作り、直して、確かめています", async move { a.plan(&id, &cid).await })?;
    Ok(ch.id)
}

async fn create_change(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap, Json(b): Json<Value>) -> Api {
    let u = user_of(&app, &h).await?;
    let id = new_change(&app, &pid, &u, b["request"].as_str().unwrap_or("").trim().to_string(), json!({})).await?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

// ================= 戦略の口: 提案 → 効果の約束 → 判定 =================
async fn propose(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap) -> Api {
    user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    if p.version == 0 {
        return Err(bad("まだ約束が登録されていません"));
    }
    let (a, id) = (app.clone(), pid.clone());
    background(&app, &pid, None, "提案係が数字を読んでいます", async move { a.propose(&id).await })?;
    Ok(Json(json!({ "ok": true })))
}

/// 提案を選ぶ。提案の依頼文で変更を始め、基準と目標を「効果の約束」として変更に付ける
async fn adopt(State(app): State<Shared>, P((pid, oid)): P<(String, String)>, h: HeaderMap) -> Api {
    let u = user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    let empty = vec![];
    let o = p.strategy["proposal"]["opportunities"].as_array().unwrap_or(&empty).iter().find(|o| o["id"] == oid.as_str()).cloned().ok_or(bad("提案がありません"))?;
    let mut outcome = o.clone();
    outcome["adoptedBy"] = json!(u.name);
    let id = new_change(&app, &pid, &u, o["request"].as_str().unwrap_or("").to_string(), json!({ "outcome": outcome })).await?;
    store::event_add(&app.db, &pid, &now(), &u.name, "効果の約束", &format!("{}: 提案「{}」を選びました。{} を {} から {} にする約束です", id, o["title"].as_str().unwrap_or(""), o["label"].as_str().unwrap_or(""), o["baseline"], o["target"])).await?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

async fn advance_world(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap, Json(b): Json<Value>) -> Api {
    user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    if p.kind != "demo" {
        return Err(bad("日を進められるのはデモだけです"));
    }
    if store::changes_list(&app.db, &pid).await?.iter().any(|c| c.life.status.in_progress()) {
        return Err(bad("進行中の変更があります。確定するか取り下げてから進めてください"));
    }
    let days = b["days"].as_u64().unwrap_or(30).clamp(1, 60) as u32;
    let (a, id) = (app.clone(), pid.clone());
    background(&app, &pid, None, "架空の顧客を動かして、日を進めています", async move { a.advance_world(&id, days).await })?;
    Ok(Json(json!({ "ok": true })))
}

/// 見張り係を動かす: 業務アプリの今の設定を控えと比べる
async fn drift_check(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap) -> Api {
    user_of(&app, &h).await?;
    app.drift_check(&pid).await.map_err(|e| bad(&e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

/// デモ用: 現場 (営業企画部) が、業務アプリの設定で選択肢の名前を変える。そのあと見張り係を動かす
async fn demo_drift(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap, Json(b): Json<Value>) -> Api {
    user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    if p.kind != "demo" {
        return Err(bad("この操作はデモだけです"));
    }
    let body = json!({ "from": b["from"].as_str().unwrap_or("予算不足"), "to": b["to"].as_str().unwrap_or("予算・時期未定") });
    let res = reqwest::Client::new().post(format!("http://127.0.0.1:{}/api/config/lost-reasons/rename", p.port_base + 1)).header("x-user", "u_admin").json(&body).send().await.map_err(|e| bad(&e.to_string()))?;
    if !res.status().is_success() {
        return Err(bad("業務アプリが設定の変更を受け付けませんでした (すでに変更済みかもしれません)"));
    }
    store::event_add(&app.db, &pid, &now(), "営業企画部 (デモ)", "設定の変更", &format!("業務アプリの設定で、不成立の理由「{}」の名前を「{}」に変えました", body["from"].as_str().unwrap_or(""), body["to"].as_str().unwrap_or(""))).await?;
    app.drift_check(&pid).await.map_err(|e| bad(&e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

/// 検知した設定の変更に合わせる修正を、変更依頼として始める (計画・改修・検証・確定はいつもと同じ)
async fn drift_fix(State(app): State<Shared>, P(pid): P<String>, h: HeaderMap) -> Api {
    let u = user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    let empty = vec![];
    let items = p.strategy["drift"]["items"].as_array().unwrap_or(&empty);
    if items.is_empty() {
        return Err(bad("合わせる変更がありません"));
    }
    let mut lines = Vec::new();
    for it in items {
        let files: Vec<String> = it["files"].as_array().unwrap_or(&empty).iter().map(|f| format!("{} の {} 行目", f["file"].as_str().unwrap_or(""), f["line"])).collect();
        let ps: Vec<String> = it["promises"].as_array().unwrap_or(&empty).iter().map(|x| x["id"].as_str().unwrap_or("").to_string()).collect();
        lines.push(format!("業務アプリの設定で、不成立の理由の選択肢「{}」の名前が「{}」に変わりました。過去の商談の理由も新しい名前に置き換わっています。古い名前に頼っている機能 ({}) と約束 ({}) を、新しい名前「{}」で同じように動くように合わせてください。ほかの動きは変えないでください。",
            it["from"].as_str().unwrap_or(""), it["to"].as_str().unwrap_or("(無くなった)"), if files.is_empty() { "コードには見つからず".into() } else { files.join("、") }, if ps.is_empty() { "なし".into() } else { ps.join("、") }, it["to"].as_str().unwrap_or("")));
    }
    let id = new_change(&app, &pid, &u, lines.join("\n"), json!({ "drift": p.strategy["drift"] })).await?;
    let mut st = store::project_get(&app.db, &pid).await?.map(|x| x.strategy).unwrap_or(json!({}));
    st["drift"]["changeId"] = json!(id);
    store::strategy_put(&app.db, &pid, &st).await?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

async fn act(State(app): State<Shared>, P((pid, cid, action)): P<(String, String, String)>, h: HeaderMap) -> Api {
    let u = user_of(&app, &h).await?;
    let p = project(&app, &pid).await?;
    let role = role_in(&p, &u, &h);
    let mut ch = store::change_get(&app.db, &pid, &cid).await?.ok_or(bad("変更がありません"))?;
    if app.jobs.lock().unwrap().contains_key(&pid) {
        return Err(bad("別の処理が動いています。終わるまでお待ちください"));
    }
    // 確定したコードはこの PC で動くので、ログインなしの人には確定させない
    if u.email == GUEST && matches!(action.as_str(), "confirm" | "admin-approve") {
        return Err(bad("公開中のゲストは、確定と管理者の承認はできません (見本で確かめるところまでです)"));
    }
    let (a, id, c, by) = (app.clone(), pid.clone(), cid.clone(), u.name.clone());
    match action.as_str() {
        "approve" | "admin-approve" => {
            let e = if action == "approve" { Event::ApprovePlan } else { Event::AdminApprove };
            ch.life = App::advance(ch.life, role, e)?;
            ch.data[if action == "approve" { "planApprovedBy" } else { "adminApprovedBy" }] = json!(u.name);
            store::change_put(&app.db, &ch).await?;
            store::event_add(&app.db, &pid, &now(), &u.name, if action == "approve" { "計画の承認" } else { "管理者の承認" }, &format!("{}「{}」の計画を認め、改修を始めました", ch.id, ch.request)).await?;
            background(&app, &pid, Some(&cid), "アーキテクトが仕事を分け、係が直し、実行係が検証しています", async move { a.build(&id, &c, false, true).await })?;
        }
        "admin-reject" => {
            ch.life = App::advance(ch.life, role, Event::AdminReject)?;
            ch.data["adminRejectedBy"] = json!(u.name);
            store::change_put(&app.db, &ch).await?;
            store::event_add(&app.db, &pid, &now(), &u.name, "管理者の却下", &format!("{}「{}」を認めませんでした", ch.id, ch.request)).await?;
        }
        "repair" => {
            ch.life = App::advance(ch.life, role, Event::Repair)?;
            store::change_put(&app.db, &ch).await?;
            background(&app, &pid, Some(&cid), "デバッガーが直し、実行係が検証し直しています", async move { a.build(&id, &c, true, false).await })?;
        }
        "fault" => {
            if p.kind != "demo" {
                return Err(bad("わざと不具合を混ぜられるのはデモだけです"));
            }
            ch.life = App::advance(ch.life, role, Event::InjectFault)?;
            app.inject_fault(&pid, &cid)?;
            ch.data["faultInjected"] = json!(true);
            store::change_put(&app.db, &ch).await?;
            background(&app, &pid, Some(&cid), "不具合を混ぜた状態で検証しています", async move { a.build(&id, &c, false, false).await })?;
        }
        "confirm" => {
            if ch.life.status != Status::Passed || !lifecycle::may(role, Event::Confirm(true)) {
                return Err(bad("検証に合格した変更だけが確定できます"));
            }
            background(&app, &pid, Some(&cid), "最後の検証をして確定しています", async move { a.confirm(&id, &c, &by).await })?;
        }
        "discard" => {
            ch.life = App::advance(ch.life, role, Event::Discard)?;
            ch.data["preview"] = json!(false);
            store::change_put(&app.db, &ch).await?;
            app.stop_app(p.port_base + 2).await;
        }
        _ => return Err(bad("知らない操作です")),
    }
    Ok(Json(json!({ "ok": true })))
}

// ================= 業務アプリを同じ窓口から見せる =================
async fn proxy_root(st: State<Shared>, P((pid, which)): P<(String, String)>, method: Method, uri: Uri, h: HeaderMap, body: Bytes) -> Response {
    proxy(st, P((pid, which, String::new())), method, uri, h, body).await
}

async fn proxy(State(app): State<Shared>, P((pid, which, rest)): P<(String, String, String)>, method: Method, uri: Uri, h: HeaderMap, body: Bytes) -> Response {
    if user_of(&app, &h).await.is_err() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(p) = project(&app, &pid).await else { return StatusCode::NOT_FOUND.into_response() };
    let port = match which.as_str() {
        "live" => p.port_base + 1,
        "preview" => p.port_base + 2,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let url = format!("http://127.0.0.1:{port}/{rest}{}", uri.query().map(|q| format!("?{q}")).unwrap_or_default());
    let ct = h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("application/json").to_string();
    let m = reqwest::Method::from_bytes(method.as_str().as_bytes()).unwrap_or(reqwest::Method::GET);
    match reqwest::Client::new().request(m, url).header("content-type", ct).body(body).send().await {
        Ok(res) => {
            let status = StatusCode::from_u16(res.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let ct = res.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("text/plain").to_string();
            (status, [(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "no-store".into())], res.bytes().await.unwrap_or_default()).into_response()
        }
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, Html("<p style=\"font-family:sans-serif;padding:16px;color:#444\">アプリはまだ動いていません。</p>")).into_response(),
    }
}

async fn stack(State(app): State<Shared>) -> Response {
    match std::fs::read_to_string(app.root.join("server/ui/stack.html")) {
        Ok(html) => ([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn index(State(app): State<Shared>) -> Response {
    match std::fs::read_to_string(app.root.join("server/ui/index.html")) {
        Ok(html) => ([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// デモの文書を、リポジトリにある今の版に読み直す
async fn refresh_demo_doc(app: &App, pid: &str) -> anyhow::Result<()> {
    let Some(mut p) = store::project_get(&app.db, pid).await? else { return Ok(()) };
    if let Ok(text) = std::fs::read_to_string(app.root.join(&p.doc_name)) {
        if text != p.doc_text {
            p.doc_text = text;
            store::project_put(&app.db, &p).await?;
        }
    }
    Ok(())
}

/// デモ用のアプリと文書を、最初の状態にする
async fn seed_demo_files(app: &App, p: &Project) -> anyhow::Result<()> {
    let dir = app.dir(&p.id);
    let _ = std::fs::remove_dir_all(&dir);
    copy_tree(&app.root.join(if p.id == "crm" { "seed/crm" } else { "seed/app" }), &dir.join("app"))?;
    app.start_app(&dir.join("app"), p.port_base + 1, &p.start_cmd).await
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    for line in std::fs::read_to_string(root.join("server/.env")).unwrap_or_default().lines() {
        if let Some((k, v)) = line.split_once('=') {
            if std::env::var(k).is_err() {
                std::env::set_var(k.trim(), v.trim());
            }
        }
    }
    let port: u16 = std::env::var("PF_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(4200);
    let db = sqlx::postgres::PgPoolOptions::new().max_connections(8).connect(&std::env::var("DATABASE_URL")?).await?;
    store::migrate(&db).await?;
    let app: Shared = Arc::new(App {
        db, llm: agents::Llm::from_env(), data: std::env::var("PF_DATA").map(PathBuf::from).unwrap_or_else(|_| root.join("data")), root: root.clone(),
        procs: Mutex::new(HashMap::new()), jobs: Mutex::new(HashMap::new()),
        dev_user: std::env::var("PF_DEV_USER").ok().filter(|s| !s.is_empty()),
        access: access::Access::from_env(),
        guest_until: std::env::var("PF_PUBLIC_GUEST_UNTIL").ok().and_then(|s| s.trim().parse().ok()),
        owner_key: std::env::var("PF_OWNER_KEY").ok().filter(|s| s.len() >= 24),
        sandbox: std::env::var("PF_SANDBOX").map(|x| x == "docker").unwrap_or(false),
        demo_repo: std::env::var("PF_DEMO_REPO").ok().filter(|s| !s.is_empty()),
        admins: std::env::var("PF_ADMINS").unwrap_or_default().split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect(),
    });

    // デモのプロジェクトは必ず用意する
    if store::project_get(&app.db, "demo").await?.is_none() {
        let demo = Project { id: "demo".into(), name: "経費申請システム (みなと商事・架空)".into(), kind: "demo".into(), start_cmd: "node server.js".into(), port_base: store::next_port_base(&app.db, std::env::var("PF_PORT_FIRST").ok().and_then(|x| x.parse().ok()).unwrap_or(4210)).await?, doc_name: "fde-docs/handover.md".into(), doc_text: std::fs::read_to_string(root.join("fde-docs/handover.md"))?, version: 0, general: json!({}), accepted_by: None, accepted_at: None, ingest: None, strategy: json!({}) };
        store::project_put(&app.db, &demo).await?;
        seed_demo_files(&app, &demo).await?;
    }
    if store::project_get(&app.db, "crm").await?.is_none() {
        let crm = Project { id: "crm".into(), name: "営業 CRM (北辰機工・架空)".into(), kind: "demo".into(), start_cmd: "node src/server/main.ts".into(), port_base: store::next_port_base(&app.db, 4210).await?, doc_name: "fde-docs/crm-handover.md".into(), doc_text: std::fs::read_to_string(root.join("fde-docs/crm-handover.md"))?, version: 0, general: json!({}), accepted_by: None, accepted_at: None, ingest: None, strategy: json!({}) };
        store::project_put(&app.db, &crm).await?;
        seed_demo_files(&app, &crm).await?;
    }
    // 起動し直したときは、確定版のアプリを立て直し、途中だった処理を「失敗」にする
    for p in store::projects_list(&app.db).await? {
        let dir = app.app_dir(&p.id);
        if p.kind == "demo" && (!dir.exists() || p.version == 0) {
            // まだ読み込んでいないデモは、リポジトリの今の文書とアプリで始める
            refresh_demo_doc(&app, &p.id).await?;
            seed_demo_files(&app, &p).await?;
        } else if let Err(e) = app.start_app(&dir, p.port_base + 1, &p.start_cmd).await {
            eprintln!("[{}] 確定版のアプリを起動できません: {e}", p.id);
        }
        for ch in store::changes_list(&app.db, &p.id).await? {
            match ch.life.status {
                Status::Planning | Status::Building => app.fail_change(&p.id, &ch.id, "処理の途中でサーバーが止まりました").await,
                Status::Passed | Status::Failed => { let _ = app.start_app(&app.ws_dir(&p.id, &ch.id), p.port_base + 2, &p.start_cmd).await; }
                _ => {}
            }
        }
        if p.ingest.as_ref().map(|i| i["status"] == "読み込み中").unwrap_or(false) {
            let mut p = p.clone();
            p.ingest = Some(json!({ "status": "失敗", "error": "処理の途中でサーバーが止まりました" }));
            store::project_put(&app.db, &p).await?;
        }
    }

    let app_for_shutdown = app.clone();
    let router = Router::new()
        .route("/", get(index))
        .route("/stack", get(stack))
        .route("/api/me", get(me))
        .route("/api/agents", get(agent_cards))
        .route("/api/users", get(users).post(put_user))
        .route("/api/projects", get(projects).post(create_project))
        .route("/api/p/:pid/state", get(state))
        .route("/api/p/:pid/ingest", post(ingest))
        .route("/api/p/:pid/ingest/accept", post(accept))
        .route("/api/p/:pid/reset", post(reset_demo))
        .route("/api/p/:pid/promises/:prid/policy", post(set_policy))
        .route("/api/p/:pid/changes", post(create_change))
        .route("/api/p/:pid/strategy/propose", post(propose))
        .route("/api/p/:pid/strategy/adopt/:oid", post(adopt))
        .route("/api/p/:pid/strategy/advance", post(advance_world))
        .route("/api/p/:pid/strategy/drift-check", post(drift_check))
        .route("/api/p/:pid/strategy/drift-fix", post(drift_fix))
        .route("/api/p/:pid/strategy/demo-drift", post(demo_drift))
        .route("/api/p/:pid/changes/:cid/:action", post(act))
        .route("/p/:pid/:which/", any(proxy_root))
        .route("/p/:pid/:which/*rest", any(proxy))
        .layer(axum::middleware::from_fn_with_state(app.clone(), guest_guard))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("Promise Factory: http://127.0.0.1:{port} / AI: {} / 隔離: {} / PR の出口: {}", app_for_shutdown.llm.name(), if app_for_shutdown.sandbox { "docker" } else { "なし" }, app_for_shutdown.demo_repo.clone().unwrap_or_else(|| "なし".into()));
    // 止めるときは、立てていた業務アプリも一緒に止める
    let closing = app_for_shutdown.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal");
            tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
            let ports: Vec<u16> = closing.procs.lock().unwrap().keys().copied().collect();
            for port in ports {
                closing.stop_app(port).await;
            }
        })
        .await?;
    Ok(())
}
