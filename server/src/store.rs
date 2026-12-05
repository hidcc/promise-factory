//! 記録係 (Librarian)。正本は PostgreSQL。

use crate::lifecycle::Life;
use anyhow::Result;
use serde::Serialize;
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{PgPool, Row};

const SCHEMA: &str = r#"
create table if not exists users (
  email text primary key, name text not null default '', role text not null default 'employee',
  created_at timestamptz not null default now());
create table if not exists projects (
  id text primary key, name text not null, kind text not null, start_cmd text not null, port_base int not null,
  doc_name text not null, doc_text text not null, version int not null default 0,
  general jsonb not null default '{}', accepted_by text, accepted_at text, ingest jsonb,
  created_at timestamptz not null default now());
alter table projects add column if not exists strategy jsonb not null default '{}';
create table if not exists promises (
  project_id text not null references projects(id) on delete cascade, id text not null,
  status text not null, version int not null, body jsonb not null, primary key (project_id, id));
create table if not exists changes (
  project_id text not null references projects(id) on delete cascade, id text not null, seq int not null,
  request text not null, by_email text not null, by_name text not null, status text not null,
  life jsonb not null, data jsonb not null, created_at text not null, primary key (project_id, id));
create table if not exists events (
  id bigserial primary key, project_id text not null references projects(id) on delete cascade,
  at timestamptz not null default now(), at_text text not null, actor text not null, kind text not null, body text not null);
create table if not exists agent_runs (
  id bigserial primary key, project_id text not null references projects(id) on delete cascade,
  at_text text not null, role text not null, name text not null, model text not null, seconds int not null, ok boolean not null, note text not null);
"#;

#[derive(Serialize, Clone, Debug)]
pub struct User {
    pub email: String,
    pub name: String,
    pub role: String,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub start_cmd: String,
    pub port_base: u16,
    pub doc_name: String,
    pub doc_text: String,
    pub version: i32,
    pub general: Value,
    pub accepted_by: Option<String>,
    pub accepted_at: Option<String>,
    pub ingest: Option<Value>,
    /// 数字・提案・効果の測定 (project_put では書かない。strategy_put だけが書く)
    pub strategy: Value,
}

/// 変更依頼 1 件
#[derive(Clone, Debug)]
pub struct Ch {
    pub pid: String,
    pub id: String,
    pub seq: i32,
    pub request: String,
    pub by_email: String,
    pub by_name: String,
    pub life: Life,
    pub data: Value,
    pub created_at: String,
}

pub async fn migrate(db: &PgPool) -> Result<()> {
    for stmt in SCHEMA.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(stmt).execute(db).await?;
    }
    Ok(())
}

// ---- 利用者 ----
pub async fn user_get(db: &PgPool, email: &str) -> Result<Option<User>> {
    let row = sqlx::query("select email, name, role from users where email = $1").bind(email).fetch_optional(db).await?;
    Ok(row.map(|r| User { email: r.get(0), name: r.get(1), role: r.get(2) }))
}
pub async fn user_put(db: &PgPool, u: &User) -> Result<()> {
    sqlx::query("insert into users (email, name, role) values ($1, $2, $3) on conflict (email) do update set name = excluded.name, role = excluded.role").bind(&u.email).bind(&u.name).bind(&u.role).execute(db).await?;
    Ok(())
}
pub async fn users_list(db: &PgPool) -> Result<Vec<User>> {
    let rows = sqlx::query("select email, name, role from users order by created_at").fetch_all(db).await?;
    Ok(rows.into_iter().map(|r| User { email: r.get(0), name: r.get(1), role: r.get(2) }).collect())
}
pub async fn admin_count(db: &PgPool) -> Result<i64> {
    Ok(sqlx::query("select count(*) from users where role = 'admin'").fetch_one(db).await?.get(0))
}

// ---- プロジェクト ----
fn project_of(r: &sqlx::postgres::PgRow) -> Project {
    Project {
        id: r.get("id"), name: r.get("name"), kind: r.get("kind"), start_cmd: r.get("start_cmd"),
        port_base: r.get::<i32, _>("port_base") as u16, doc_name: r.get("doc_name"), doc_text: r.get("doc_text"),
        version: r.get("version"), general: r.get::<Json<Value>, _>("general").0, accepted_by: r.get("accepted_by"),
        accepted_at: r.get("accepted_at"), ingest: r.get::<Option<Json<Value>>, _>("ingest").map(|j| j.0),
        strategy: r.get::<Json<Value>, _>("strategy").0,
    }
}
pub async fn project_get(db: &PgPool, id: &str) -> Result<Option<Project>> {
    Ok(sqlx::query("select * from projects where id = $1").bind(id).fetch_optional(db).await?.as_ref().map(project_of))
}
pub async fn projects_list(db: &PgPool) -> Result<Vec<Project>> {
    Ok(sqlx::query("select * from projects order by created_at").fetch_all(db).await?.iter().map(project_of).collect())
}
pub async fn project_put(db: &PgPool, p: &Project) -> Result<()> {
    sqlx::query("insert into projects (id, name, kind, start_cmd, port_base, doc_name, doc_text, version, general, accepted_by, accepted_at, ingest) values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) on conflict (id) do update set name = excluded.name, start_cmd = excluded.start_cmd, doc_name = excluded.doc_name, doc_text = excluded.doc_text, version = excluded.version, general = excluded.general, accepted_by = excluded.accepted_by, accepted_at = excluded.accepted_at, ingest = excluded.ingest")
        .bind(&p.id).bind(&p.name).bind(&p.kind).bind(&p.start_cmd).bind(p.port_base as i32).bind(&p.doc_name).bind(&p.doc_text).bind(p.version).bind(Json(&p.general)).bind(&p.accepted_by).bind(&p.accepted_at).bind(p.ingest.as_ref().map(Json))
        .execute(db).await?;
    Ok(())
}
pub async fn next_port_base(db: &PgPool, first: u16) -> Result<u16> {
    let max: Option<i32> = sqlx::query("select max(port_base) from projects").fetch_one(db).await?.get(0);
    Ok(max.map(|m| m as u16 + 10).unwrap_or(first))
}
/// 約束・変更・記録を消して、読み込み前に戻す (デモのやり直し用)
pub async fn project_clear(db: &PgPool, id: &str) -> Result<()> {
    for t in ["promises", "changes", "events", "agent_runs"] {
        sqlx::query(&format!("delete from {t} where project_id = $1")).bind(id).execute(db).await?;
    }
    sqlx::query("update projects set version = 0, general = '{}', accepted_by = null, accepted_at = null, ingest = null, strategy = '{}' where id = $1").bind(id).execute(db).await?;
    Ok(())
}

pub async fn strategy_put(db: &PgPool, id: &str, v: &Value) -> Result<()> {
    sqlx::query("update projects set strategy = $2 where id = $1").bind(id).bind(Json(v)).execute(db).await?;
    Ok(())
}

// ---- 約束 ----
pub async fn promises_list(db: &PgPool, pid: &str) -> Result<Vec<Value>> {
    let rows = sqlx::query("select body from promises where project_id = $1 order by id").bind(pid).fetch_all(db).await?;
    Ok(rows.into_iter().map(|r| r.get::<Json<Value>, _>(0).0).collect())
}
pub async fn promise_put(db: &PgPool, pid: &str, body: &Value) -> Result<()> {
    sqlx::query("insert into promises (project_id, id, status, version, body) values ($1,$2,$3,$4,$5) on conflict (project_id, id) do update set status = excluded.status, version = excluded.version, body = excluded.body")
        .bind(pid).bind(body["id"].as_str().unwrap_or("")).bind(body["status"].as_str().unwrap_or("")).bind(body["version"].as_i64().unwrap_or(1) as i32).bind(Json(body))
        .execute(db).await?;
    Ok(())
}

// ---- 変更依頼 ----
fn ch_of(r: &sqlx::postgres::PgRow) -> Ch {
    Ch {
        pid: r.get("project_id"), id: r.get("id"), seq: r.get("seq"), request: r.get("request"), by_email: r.get("by_email"),
        by_name: r.get("by_name"), life: r.get::<Json<Life>, _>("life").0, data: r.get::<Json<Value>, _>("data").0, created_at: r.get("created_at"),
    }
}
pub async fn changes_list(db: &PgPool, pid: &str) -> Result<Vec<Ch>> {
    Ok(sqlx::query("select * from changes where project_id = $1 order by seq").bind(pid).fetch_all(db).await?.iter().map(ch_of).collect())
}
pub async fn change_get(db: &PgPool, pid: &str, id: &str) -> Result<Option<Ch>> {
    Ok(sqlx::query("select * from changes where project_id = $1 and id = $2").bind(pid).bind(id).fetch_optional(db).await?.as_ref().map(ch_of))
}
pub async fn change_put(db: &PgPool, c: &Ch) -> Result<()> {
    let status = serde_json::to_value(c.life.status)?.as_str().unwrap_or("").to_string();
    sqlx::query("insert into changes (project_id, id, seq, request, by_email, by_name, status, life, data, created_at) values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) on conflict (project_id, id) do update set status = excluded.status, life = excluded.life, data = excluded.data")
        .bind(&c.pid).bind(&c.id).bind(c.seq).bind(&c.request).bind(&c.by_email).bind(&c.by_name).bind(status).bind(Json(&c.life)).bind(Json(&c.data)).bind(&c.created_at)
        .execute(db).await?;
    Ok(())
}

// ---- 監査の記録 ----
pub async fn event_add(db: &PgPool, pid: &str, at_text: &str, actor: &str, kind: &str, body: &str) -> Result<()> {
    sqlx::query("insert into events (project_id, at_text, actor, kind, body) values ($1,$2,$3,$4,$5)").bind(pid).bind(at_text).bind(actor).bind(kind).bind(body).execute(db).await?;
    Ok(())
}
pub async fn events_list(db: &PgPool, pid: &str) -> Result<Vec<Value>> {
    let rows = sqlx::query("select at_text, actor, kind, body from events where project_id = $1 order by id desc limit 200").bind(pid).fetch_all(db).await?;
    Ok(rows.into_iter().map(|r| serde_json::json!({ "at": r.get::<String, _>(0), "actor": r.get::<String, _>(1), "kind": r.get::<String, _>(2), "body": r.get::<String, _>(3) })).collect())
}
pub async fn run_add(db: &PgPool, pid: &str, at_text: &str, role: &str, name: &str, model: &str, seconds: u64, ok: bool, note: &str) -> Result<()> {
    sqlx::query("insert into agent_runs (project_id, at_text, role, name, model, seconds, ok, note) values ($1,$2,$3,$4,$5,$6,$7,$8)").bind(pid).bind(at_text).bind(role).bind(name).bind(model).bind(seconds as i32).bind(ok).bind(note).execute(db).await?;
    Ok(())
}
pub async fn runs_list(db: &PgPool, pid: &str) -> Result<Vec<Value>> {
    let rows = sqlx::query("select at_text, role, name, model, seconds, ok, note from agent_runs where project_id = $1 order by id desc limit 100").bind(pid).fetch_all(db).await?;
    Ok(rows.into_iter().map(|r| serde_json::json!({ "at": r.get::<String, _>(0), "role": r.get::<String, _>(1), "name": r.get::<String, _>(2), "model": r.get::<String, _>(3), "seconds": r.get::<i32, _>(4), "ok": r.get::<bool, _>(5), "note": r.get::<String, _>(6) })).collect())
}
