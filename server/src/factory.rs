//! 流れを進める側。係に必要な情報だけを詰めて渡し、返ってきたものを関所に通して次へ進める。

use crate::agents::{self, Agent, ApiDev, Architect, ArchitectBrief, Builder, BuilderBrief, DataDev, Reviewer, ReviewerBrief, SpecBrief, UiDev, Explainer, ExplainerBrief, Llm, Planner, PlannerBrief, Reader, ReaderBrief, Strategist, StrategistBrief};
use crate::live;
use crate::lifecycle::{self, Event, Life, Role, Status};
use crate::runner::{self, Case, PromiseResult};
use crate::store::{self, Ch, Project};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::process::Child;

pub struct Job {
    pub label: String,
    pub step: String,
    pub started: Instant,
}

pub struct App {
    pub db: PgPool,
    pub llm: Llm,
    pub root: PathBuf,
    pub data: PathBuf,
    pub procs: Mutex<HashMap<u16, Child>>,
    pub jobs: Mutex<HashMap<String, Job>>,
    pub dev_user: Option<String>,
    /// 未確定のコードを Docker の隔離環境で動かすか (PF_SANDBOX=docker)
    pub sandbox: bool,
    /// 確定のたびに Pull Request を開く先 (PF_DEMO_REPO=owner/name。デモのプロジェクト用)
    pub demo_repo: Option<String>,
    pub access: Option<crate::access::Access>,
    pub admins: Vec<String>,
    /// 期限つきの公開: この時刻 (UNIX 秒) まで、ログインなしの人をゲストとしてデモに入れる (PF_PUBLIC_GUEST_UNTIL)
    pub guest_until: Option<u64>,
    /// 公開中に持ち主が管理者として入るための鍵 (PF_OWNER_KEY)
    pub owner_key: Option<String>,
}

pub type Shared = Arc<App>;

pub fn now() -> String {
    let jst = chrono::FixedOffset::east_opt(9 * 3600).unwrap();
    chrono::Utc::now().with_timezone(&jst).format("%Y/%m/%d %H:%M:%S").to_string()
}
fn norm(s: &str) -> String {
    s.split_whitespace().collect()
}
fn cases_of(v: &Value) -> Vec<Case> {
    serde_json::from_value(v.clone()).unwrap_or_default()
}
fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

impl App {
    pub fn dir(&self, pid: &str) -> PathBuf {
        self.data.join("projects").join(pid)
    }
    pub fn app_dir(&self, pid: &str) -> PathBuf {
        self.dir(pid).join("app")
    }
    pub fn ws_dir(&self, pid: &str, cid: &str) -> PathBuf {
        self.dir(pid).join("workspaces").join(cid).join("app")
    }

    pub fn job_step(&self, pid: &str, step: &str) {
        if let Some(j) = self.jobs.lock().unwrap().get_mut(pid) {
            j.step = live::tr(step);
        }
        live::note(pid, "orchestrator", "step", step);
    }

    async fn log(&self, pid: &str, actor: &str, kind: &str, body: &str) {
        let _ = store::event_add(&self.db, pid, &now(), actor, kind, body).await;
    }

    /// 係に頼み、その実行を記録する
    async fn ask<A: Agent>(&self, pid: &str, agent: &A, brief: &A::Brief) -> Result<A::Report> {
        let started = Instant::now();
        live::note(pid, A::CARD.role, "start", &format!("仕事を受け取りました ({})", A::CARD.sees.join("・")));
        let out = live::CTX.scope((pid.to_string(), A::CARD.role.to_string()), agents::dispatch(&self.llm, agent, brief)).await;
        match &out {
            Ok(_) => live::note(pid, A::CARD.role, "done", &format!("{} を返しました ({} 秒)", A::CARD.returns, started.elapsed().as_secs())),
            Err(e) => live::note(pid, A::CARD.role, "fail", &format!("失敗しました: {e}")),
        }
        let (model, note) = match &out {
            Ok((_, a)) => (a.model.clone(), String::new()),
            Err(e) => (String::new(), e.to_string()),
        };
        let _ = store::run_add(&self.db, pid, &now(), A::CARD.role, A::CARD.name, &model, started.elapsed().as_secs(), out.is_ok(), &note).await;
        out.map(|(r, _)| r)
    }

    // ---------- アプリの起動と停止 ----------
    pub async fn start_app(&self, dir: &Path, port: u16, cmd: &str) -> Result<()> {
        self.stop_app(port).await;
        let log = std::fs::File::create(dir.join(".start.log"))?;
        // まだ確定していないコード (作業中の見本 +2、検証用 +3) は、変更ごとに使い捨ての隔離環境で動かす。
        // 確定版 (+1) は人が確定したコードなので、これまでどおり直接動かす。
        let sandbox = self.sandbox && port % 10 != 1;
        let mut command = if sandbox {
            let mut c = tokio::process::Command::new("docker");
            c.args(["run", "--rm", "--name", &Self::box_name(port), "--network", "host", "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--memory", "256m", "--pids-limit", "128", "--user", "1000:1000", "-e"])
                .arg(format!("PORT={port}")).arg("-v").arg(format!("{}:/app:ro", dir.display())).arg("-v").arg(format!("{}:/node_modules:ro", self.root.join("node_modules").display()))
                .args(["-w", "/app", "node:22-alpine", "sh", "-c"]).arg(format!("exec {cmd}"));
            c
        } else {
            let mut c = tokio::process::Command::new("sh");
            c.arg("-c").arg(format!("exec {cmd}")).current_dir(dir).env("PORT", port.to_string());
            c
        };
        let mut child = command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(log).kill_on_drop(true).spawn()?;
        let client = reqwest::Client::new();
        for _ in 0..80 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if child.try_wait()?.is_some() {
                let why = std::fs::read_to_string(dir.join(".start.log")).unwrap_or_default();
                bail!("アプリが起動できませんでした: {}", why.lines().filter(|l| !l.trim().is_empty()).take(3).collect::<Vec<_>>().join(" / "));
            }
            if client.get(format!("http://127.0.0.1:{port}/")).timeout(Duration::from_millis(500)).send().await.is_ok() {
                self.procs.lock().unwrap().insert(port, child);
                return Ok(());
            }
        }
        let _ = child.kill().await;
        self.remove_box(port).await;
        bail!("アプリが時間内に起動しませんでした")
    }
    fn box_name(port: u16) -> String {
        format!("pf-sandbox-{port}")
    }
    async fn remove_box(&self, port: u16) {
        if self.sandbox && port % 10 != 1 {
            let _ = tokio::process::Command::new("docker").args(["rm", "-f", &Self::box_name(port)]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().await;
        }
    }
    pub async fn stop_app(&self, port: u16) {
        let child = self.procs.lock().unwrap().remove(&port);
        if let Some(mut c) = child {
            let _ = c.kill().await;
        }
        self.remove_box(port).await;
    }

    /// 実行係: 見本とは別に立てたアプリで確認例を実行する
    async fn verify_dir(&self, p: &Project, dir: &Path, list: &[(String, Vec<Case>)]) -> Vec<PromiseResult> {
        let port = p.port_base + 3;
        let total: usize = list.iter().map(|(_, c)| c.len()).sum();
        live::note(&p.id, "verifier", "start", &format!("{}検証用のアプリを起動して、約束 {} 個・確認例 {total} 個を実行します", if self.sandbox { "隔離した環境 (Docker) で" } else { "" }, list.len()));
        let out = match self.start_app(dir, port, &p.start_cmd).await {
            Ok(()) => live::CTX.scope((p.id.clone(), "verifier".into()), runner::run_promises(&format!("http://127.0.0.1:{port}"), list)).await,
            Err(e) => list.iter().map(|(id, _)| PromiseResult { id: id.clone(), ok: false, ran: 0, cases: vec![], error: Some(e.to_string()) }).collect(),
        };
        self.stop_app(port).await;
        let ok = out.iter().filter(|r| r.ok).count();
        live::note(&p.id, "verifier", if ok == out.len() { "done" } else { "fail" }, &format!("約束 {} 個のうち {ok} 個が合格", out.len()));
        out
    }

    // ================= 1. 文書を読み込む =================
    pub async fn ingest(&self, pid: &str) -> Result<()> {
        let mut p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        self.job_step(pid, "読み込み係が文書から約束を取り出しています");
        let started = Instant::now();
        let ex = self.ask(pid, &Reader, &ReaderBrief { doc_name: p.doc_name.clone(), doc_text: p.doc_text.clone() }).await?;
        // 照合係: 根拠の一文が本当に文書にあるか
        let flat = norm(&p.doc_text);
        let mut candidates = Vec::new();
        for d in &ex.promises {
            let mut problems: Vec<String> = Vec::new();
            let quote = s(&d.source, "quote");
            if quote.is_empty() || !flat.contains(&norm(quote)) {
                problems.push("根拠の一文が文書に見つかりません".into());
            }
            for k in &d.cases {
                if let Some(bad) = runner::check_case_shape(k) {
                    problems.push(format!("確認例の形が正しくありません: {bad}"));
                }
            }
            if d.cases.is_empty() {
                problems.push("確認例がありません".into());
            }
            let mut policy = json!({ "change": "要確認", "range": null, "fix": "要確認", "quote": "" });
            if let Some(o) = d.policy.as_object() {
                for (k, v) in o {
                    policy[k] = v.clone();
                }
            }
            let pq = s(&policy, "quote").to_string();
            if !pq.is_empty() && !flat.contains(&norm(&pq)) {
                policy = json!({ "change": "要確認", "range": null, "fix": "要確認", "quote": "", "note": "変えてよい範囲の根拠が文書に見つからなかったため、要確認にしました" });
            }
            candidates.push(json!({ "id": d.id, "title": d.title, "statement": d.statement, "category": d.category, "source": d.source, "cases": d.cases, "policy": policy, "problems": problems }));
        }
        // 「現場の判断でよい」は、根拠の一文が文書にそのままあるときだけ認める (項目ごとに照合する)
        let mut general = json!({ "addApprovalStage": "要確認", "quote": "", "addFeature": "要確認", "featureQuote": "" });
        for (key, quote) in [("addApprovalStage", "quote"), ("addFeature", "featureQuote")] {
            let q = s(&ex.general, quote);
            if !q.is_empty() && flat.contains(&norm(q)) {
                general[key] = ex.general[key].clone();
                general[quote] = json!(q);
            }
        }
        self.job_step(pid, "実行係が確認例を今のアプリで実行しています");
        let runnable: Vec<(String, Vec<Case>)> = candidates.iter().filter(|c| c["problems"].as_array().map(|a| a.is_empty()).unwrap_or(true)).map(|c| (s(c, "id").to_string(), cases_of(&c["cases"]))).collect();
        let results = self.verify_dir(&p, &self.app_dir(pid), &runnable).await;
        for c in candidates.iter_mut() {
            let id = s(c, "id").to_string();
            c["result"] = results.iter().find(|r| r.id == id).map(|r| json!(r)).unwrap_or(Value::Null);
        }
        p.ingest = Some(json!({ "status": "確認待ち", "app": ex.app, "candidates": candidates, "general": general, "seconds": started.elapsed().as_secs() }));
        store::project_put(&self.db, &p).await?;
        self.log(pid, "読み込み係", "読み込み", &format!("文書「{}」から {} 個の約束を取り出しました", p.doc_name, candidates.len())).await;
        Ok(())
    }

    pub async fn accept(&self, pid: &str, by: &str) -> Result<()> {
        let mut p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let ing = p.ingest.clone().filter(|i| s(i, "status") == "確認待ち").ok_or(anyhow!("確認待ちの読み込み結果がありません"))?;
        let empty = vec![];
        let all = ing["candidates"].as_array().unwrap_or(&empty);
        let mut gaps = Vec::new();
        let mut n = 0;
        for c in all.iter().filter(|c| c["problems"].as_array().map(|a| a.is_empty()).unwrap_or(true)) {
            let ok = c["result"]["ok"].as_bool().unwrap_or(false);
            if !ok {
                gaps.push(s(c, "id").to_string());
            }
            n += 1;
            store::promise_put(&self.db, pid, &json!({ "id": c["id"], "title": c["title"], "statement": c["statement"], "category": c["category"], "source": c["source"], "cases": c["cases"], "policy": c["policy"], "version": 1, "status": if ok { "守られている" } else { "未達" }, "history": [] })).await?;
        }
        p.version = 1;
        p.general = ing["general"].clone();
        p.accepted_by = Some(by.to_string());
        p.accepted_at = Some(now());
        let mut done = ing.clone();
        done["status"] = json!("登録済み");
        p.ingest = Some(done);
        store::project_put(&self.db, &p).await?;
        let mut text = format!("文書から取り出した {n} 個の約束を認めました。");
        if !gaps.is_empty() {
            text.push_str(&format!(" このうち {} は、文書に書いてあるのに今のアプリが守っていません (未達)。", gaps.join("・")));
        }
        if all.len() > n {
            text.push_str(&format!(" 根拠や確認例に問題のあった {} 個は登録していません。", all.len() - n));
        }
        self.log(pid, by, "約束の登録", &text).await;
        self.snapshot_context(pid).await?;
        self.export(pid).await
    }

    // ================= 戦略: 数字 → 提案 → 効果の約束 → 判定 =================
    /// 業務アプリが計算した数字を読む。数字の口が無いアプリでは None
    pub async fn metrics(&self, p: &Project, since: Option<i64>) -> Option<Value> {
        let url = format!("http://127.0.0.1:{}/api/metrics{}", p.port_base + 1, since.map(|d| format!("?since={d}")).unwrap_or_default());
        let res = reqwest::Client::new().get(url).timeout(Duration::from_millis(1500)).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        let mut v: Value = res.json().await.ok()?;
        live::tr_labels(&mut v);
        v["metrics"].is_array().then_some(v)
    }

    /// 文書から「誰が変えてよいか」の節を除いたもの
    fn doc_without_scope(doc: &str) -> String {
        let mut out = Vec::new();
        let mut skip = false;
        for line in doc.lines() {
            if line.starts_with("## ") {
                skip = line.contains("変えてよい範囲");
            }
            if !skip {
                out.push(line);
            }
        }
        out.join("\n")
    }

    /// 提案係に数字を渡して提案を受け取る。伸ばす数字が実在するかはここで確かめ、基準の値はアプリの数字から入れる
    pub async fn propose(&self, pid: &str) -> Result<()> {
        let p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let mut st = p.strategy.clone();
        let out: Result<Value> = async {
            let m = self.metrics(&p, None).await.ok_or(anyhow!("このアプリには数字の口 (/api/metrics) がありません"))?;
            let promises: Vec<Value> = store::promises_list(&self.db, pid).await?.iter().map(|x| json!({ "id": x["id"], "title": x["title"], "statement": x["statement"] })).collect();
            let prop = self.ask(pid, &Strategist, &StrategistBrief { doc_text: Self::doc_without_scope(&p.doc_text), metrics: m.clone(), promises }).await?;
            let empty = vec![];
            let known = m["metrics"].as_array().unwrap_or(&empty);
            let mut list = Vec::new();
            let mut sorted = prop.opportunities.clone();
            sorted.sort_by(|a, b| b.revenue.partial_cmp(&a.revenue).unwrap_or(std::cmp::Ordering::Equal));
            for o in &sorted {
                let Some(def) = known.iter().find(|x| x["key"] == o.metric.as_str()) else { continue };
                list.push(json!({ "id": format!("O{}", list.len() + 1), "title": o.title, "evidence": o.evidence, "request": o.request, "why": o.why,
                    "revenue": o.revenue, "revenueBasis": o.revenue_basis, "effort": o.effort, "per": def["per"],
                    "metric": o.metric, "label": def["label"], "unit": def["unit"], "better": def["better"], "baseline": Self::per30(def, &m), "baselineSample": m["sample"], "target": o.target }));
            }
            Ok(json!({ "reading": prop.reading, "opportunities": list, "at": now(), "basedOn": m }))
        }
        .await;
        match out {
            Ok(v) => {
                st["proposal"] = v;
                st["proposalError"] = Value::Null;
                self.log(pid, "提案係", "提案", &format!("数字を読んで {} 件の提案を出しました", st["proposal"]["opportunities"].as_array().map(|a| a.len()).unwrap_or(0))).await;
            }
            Err(e) => st["proposalError"] = json!(e.to_string()),
        }
        store::strategy_put(&self.db, pid, &st).await
    }

    /// 期間の合計で数える数字 (per = period) は、30 日あたりにそろえる。率や今の件数はそのまま
    fn per30(def: &Value, m: &Value) -> f64 {
        let v = def["value"].as_f64().unwrap_or(0.0);
        match (s(def, "per") == "period", m["periodDays"].as_f64()) {
            (true, Some(d)) if d > 0.0 => (v * 30.0 / d).round(),
            _ => v,
        }
    }

    /// 業務アプリの今のデータを、確定版のフォルダに写す (デモ用のアプリはメモリで動くので、起動し直しても続きから始められるようにする)
    async fn carry_state(&self, p: &Project, dir: &Path) {
        let url = format!("http://127.0.0.1:{}/api/history-dump", p.port_base + 1);
        let Ok(res) = reqwest::Client::new().get(url).timeout(Duration::from_secs(5)).send().await else { return };
        if !res.status().is_success() {
            return;
        }
        if let Ok(text) = res.text().await {
            let _ = std::fs::create_dir_all(dir.join("data"));
            let _ = std::fs::write(dir.join("data/history.json"), text);
        }
    }

    async fn config_of(&self, p: &Project) -> Option<Value> {
        let res = reqwest::Client::new().get(format!("http://127.0.0.1:{}/api/config", p.port_base + 1)).timeout(Duration::from_millis(1500)).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.json().await.ok()
    }

    /// 業務文脈の控え: 現場が設定で変えられる値 (選択肢など) を、確定した時点のものとして覚える
    pub async fn snapshot_context(&self, pid: &str) -> Result<()> {
        let p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let Some(cfg) = self.config_of(&p).await else { return Ok(()) };
        let mut st = p.strategy.clone();
        st["context"] = json!({ "config": cfg, "at": now(), "version": p.version });
        // 検知した変更に合わせる修正が確定していたら、「合わせ済み」として残す
        if st["drift"]["changeId"].is_string() && st["drift"]["items"].as_array().is_some_and(|a| !a.is_empty()) {
            let mut healed = st["drift"].clone();
            healed["healedAt"] = json!(now());
            st["driftHealed"] = healed;
        }
        st["drift"] = Value::Null;
        store::strategy_put(&self.db, pid, &st).await
    }

    /// 見張り係: 業務アプリの今の設定を、控えと比べる。変わった値に頼っているコードと約束を探す。AI は関わらない
    pub async fn drift_check(&self, pid: &str) -> Result<()> {
        let p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let mut st = p.strategy.clone();
        let Some(now_cfg) = self.config_of(&p).await else { bail!("このアプリには設定の口 (/api/config) がありません") };
        let old_cfg = st["context"]["config"].clone();
        if old_cfg.is_null() {
            return self.snapshot_context(pid).await;
        }
        let promises = store::promises_list(&self.db, pid).await?;
        live::note(pid, "watcher", "start", "業務アプリの今の設定を、控えと比べています");
        let mut items = Vec::new();
        for (key, old) in old_cfg.as_object().into_iter().flatten() {
            let (Some(a), Some(b)) = (old.as_array(), now_cfg[key].as_array()) else { continue };
            let gone: Vec<&str> = a.iter().filter(|x| !b.contains(x)).filter_map(|x| x.as_str()).collect();
            let came: Vec<&str> = b.iter().filter(|x| !a.contains(x)).filter_map(|x| x.as_str()).collect();
            for (i, from) in gone.iter().enumerate() {
                // 同じ数だけ消えて増えたときは、位置で対にして「名前が変わった」と読む
                let to = (gone.len() == came.len()).then(|| came[i]);
                let mut files = Vec::new();
                Self::grep_dir(&self.app_dir(pid), &self.app_dir(pid), from, &mut files);
                let hit: Vec<Value> = promises.iter().filter(|x| serde_json::to_string(&json!([x["statement"], x["cases"]])).unwrap_or_default().contains(from)).map(|x| json!({ "id": x["id"], "title": x["title"] })).collect();
                items.push(json!({ "key": key, "from": from, "to": to, "files": files, "promises": hit }));
            }
        }
        let checked = old_cfg.as_object().map(|o| o.values().filter_map(|v| v.as_array().map(|a| a.len())).sum::<usize>()).unwrap_or(0);
        live::note(pid, "watcher", "done", &if items.is_empty() { format!("設定の値 {checked} 個を確かめました。控えとの差はありません") } else { format!("設定の変更を {} 件見つけました。頼っているコードと約束を示します", items.len()) });
        if items.is_empty() {
            st["drift"] = json!({ "at": now(), "items": [], "checked": checked });
        } else {
            for it in &items {
                self.log(pid, "見張り係", "設定の変更を検知", &format!("設定「{}」の「{}」が{}。これに頼っているコード {} か所、約束 {} 個", s(it, "key"), s(it, "from"), it["to"].as_str().map(|t| format!("「{t}」に変わりました")).unwrap_or("無くなりました".into()), it["files"].as_array().map(|a| a.len()).unwrap_or(0), it["promises"].as_array().map(|a| a.len()).unwrap_or(0))).await;
            }
            st["drift"] = json!({ "at": now(), "items": items, "checked": checked, "changeId": Value::Null });
        }
        // 確定版のフォルダのデータも今の状態に合わせる (次の改修が、今の設定の上で確かめられるように)
        self.carry_state(&p, &self.app_dir(pid)).await;
        store::strategy_put(&self.db, pid, &st).await
    }

    fn grep_dir(root: &Path, dir: &Path, needle: &str, out: &mut Vec<Value>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if !["node_modules", "dist", "data", ".git"].contains(&name.as_str()) {
                    Self::grep_dir(root, &path, needle, out);
                }
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                for (i, line) in text.lines().enumerate() {
                    if line.contains(needle) && out.len() < 20 {
                        out.push(json!({ "file": path.strip_prefix(root).unwrap_or(&path).to_string_lossy(), "line": i + 1, "text": line.trim().chars().take(160).collect::<String>() }));
                    }
                }
            }
        }
    }

    /// 計測係: 効果の約束が当たったかを、実データの数字だけで決める。AI は関わらない
    pub fn verdict(better: &str, baseline: f64, target: f64, value: f64, sample: i64) -> &'static str {
        const MIN_SAMPLE: i64 = 20;
        let up = better != "down";
        let reached = if up { value >= target } else { value <= target };
        let improved = if up { value > baseline } else { value < baseline };
        if sample < MIN_SAMPLE {
            "まだ分からない"
        } else if reached {
            "効いた"
        } else if improved {
            "目標に届かず"
        } else {
            "効かなかった"
        }
    }

    /// デモ用: 架空の顧客を動かして日を進め、その期間の数字で効果の約束を判定する
    pub async fn advance_world(&self, pid: &str, days: u32) -> Result<()> {
        let p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let script = self.root.join(format!("seed/{pid}-world.mjs"));
        if !script.exists() {
            bail!("このプロジェクトには、日を進める仕組みがありません");
        }
        let before = self.metrics(&p, None).await.ok_or(anyhow!("業務アプリの数字を読めません"))?;
        let from = before["now"].as_i64().unwrap_or(0);
        self.job_step(pid, &format!("架空の顧客が {days} 日分動いています"));
        let out = tokio::process::Command::new("node").arg(&script).arg(format!("http://127.0.0.1:{}", p.port_base + 1)).arg(days.to_string()).output().await?;
        if !out.status.success() {
            bail!("日を進められませんでした: {}", String::from_utf8_lossy(&out.stderr).chars().take(300).collect::<String>());
        }
        let m = self.metrics(&p, Some(from)).await.ok_or(anyhow!("業務アプリの数字を読めません"))?;
        live::note(pid, "measurer", "start", "業務アプリの実データから、この期間の数字を読んでいます");
        let sample = m["sample"].as_i64().unwrap_or(0);
        let value_of = |key: &str| m["metrics"].as_array().and_then(|a| a.iter().find(|x| x["key"] == key)).and_then(|x| x["value"].as_f64());
        let mut features = Vec::new();
        for mut ch in store::changes_list(&self.db, pid).await? {
            if ch.life.status != Status::Confirmed || ch.data["outcome"].is_null() {
                continue;
            }
            let o = ch.data["outcome"].clone();
            let Some(def) = m["metrics"].as_array().and_then(|a| a.iter().find(|x| x["key"] == s(&o, "metric"))) else { continue };
            let value = Self::per30(def, &m);
            let (baseline, target) = (o["baseline"].as_f64().unwrap_or(0.0), o["target"].as_f64().unwrap_or(0.0));
            let verdict = Self::verdict(s(&o, "better"), baseline, target, value, sample);
            // 受注率の約束なら、同じ件数で基準の率のままだった場合との受注額の差も出す
            // 金額の合計の約束なら、基準 (30 日あたり) との差をそのまま出す
            let uplift = if s(&o, "metric") == "winRate" && value > 0.0 {
                value_of("wonAmount").map(|won| (won * (1.0 - baseline / value)).round())
            } else if s(def, "per") == "period" && s(def, "unit") == "円" {
                Some(value - baseline)
            } else {
                None
            };
            ch.data["outcome"]["result"] = json!({ "verdict": verdict, "value": value, "sample": sample, "from": from, "to": m["now"], "at": now(), "upliftAmount": uplift });
            store::change_put(&self.db, &ch).await?;
            live::note(pid, "measurer", "done", &format!("{}: 基準 {} → 実測 {} (目標 {})。判定「{}」", s(&o, "label"), baseline, value, target, verdict));
            self.log(pid, "計測係", "効果の判定", &format!("{}「{}」: {} が基準 {} → 実測 {} (目標 {}、{} 件)。判定は「{}」", ch.id, s(&o, "title"), s(&o, "label"), baseline, value, target, sample, verdict)).await;
            features.push(json!(s(&o, "title")));
        }
        let mut st = store::project_get(&self.db, pid).await?.map(|x| x.strategy).unwrap_or(json!({}));
        if !st["periods"].is_array() {
            st["periods"] = json!([]);
        }
        st["periods"].as_array_mut().unwrap().push(json!({ "from": from, "to": m["now"], "sample": sample, "metrics": m["metrics"], "features": features, "at": now() }));
        store::strategy_put(&self.db, pid, &st).await?;
        self.carry_state(&p, &self.app_dir(pid)).await;
        Ok(())
    }

    // ================= 2. 変更の計画 =================
    /// 関所: 現場で確定できるかを、約束ごとの範囲と照らして決める。AI は関わらない
    fn judge(general: &Value, promises: &[Value], plan: &Value) -> Vec<String> {
        let mut reasons = Vec::new();
        let empty = vec![];
        for t in plan["targets"].as_array().unwrap_or(&empty) {
            let cur = promises.iter().find(|p| p["id"] == t["id"]);
            let action = s(t, "action");
            match cur {
                None => {
                    let stage = s(general, "addApprovalStage") == "現場" && s(plan, "kind") == "承認段階の追加";
                    let feature = s(general, "addFeature") == "現場" && s(plan, "kind") == "新機能の追加";
                    if !stage && !feature {
                        reasons.push(format!("新しい決まり「{}」を足すことは、現場の判断だけではできません", s(t, "title")));
                    }
                }
                Some(c) if action == "実装" => {
                    if s(&c["policy"], "fix") != "現場" {
                        reasons.push(format!("{}「{}」を直す修正は、現場の判断だけではできません", s(c, "id"), s(c, "title")));
                    }
                }
                Some(c) => {
                    let field = s(&c["policy"], "change") == "現場";
                    let range = match (c["policy"]["range"]["min"].as_u64(), c["policy"]["range"]["max"].as_u64()) {
                        (Some(lo), Some(hi)) => Some((lo, hi)),
                        _ => None,
                    };
                    let value = t["newValue"].as_f64().filter(|v| *v >= 0.0 && v.fract() == 0.0).map(|v| v as u64);
                    if !lifecycle::gate_change(field, range, value) {
                        if !field {
                            reasons.push(format!("{}「{}」は、現場の判断だけでは変えられません", s(c, "id"), s(c, "title")));
                        } else if let Some((lo, hi)) = range {
                            reasons.push(format!("{}「{}」を現場で変えられるのは {lo}〜{hi} の範囲です (依頼は {})", s(c, "id"), s(c, "title"), value.map(|v| v.to_string()).unwrap_or_else(|| "数値が読み取れません".into())));
                        }
                    }
                }
            }
        }
        reasons
    }

    pub async fn plan(&self, pid: &str, cid: &str) -> Result<()> {
        let p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let mut ch = store::change_get(&self.db, pid, cid).await?.ok_or(anyhow!("変更がありません"))?;
        let promises = store::promises_list(&self.db, pid).await?;
        // 計画係に渡すのは、約束の文と確認例、API の節だけ
        let api_note = p.doc_text.split("\n## ").find(|part| part.lines().next().map(|h| h.contains("API")).unwrap_or(false)).map(|x| format!("## {x}")).unwrap_or_else(|| p.doc_text.clone());
        let brief = PlannerBrief { request: ch.request.clone(), api_note, promises: promises.iter().map(|x| json!({ "id": x["id"], "title": x["title"], "statement": x["statement"], "status": x["status"], "cases": x["cases"] })).collect() };
        let draft = self.ask(pid, &Planner, &brief).await?;
        let mut targets = Vec::new();
        let mut next = promises.len();
        for t in &draft.targets {
            let cur = promises.iter().find(|x| s(x, "id") == t.id);
            for k in &t.cases {
                if let Some(bad) = runner::check_case_shape(k) {
                    bail!("計画の確認例の形が正しくありません: {bad}");
                }
            }
            if t.cases.is_empty() {
                bail!("計画に確認例がありません");
            }
            let keep = t.action == "実装" && cur.is_some();
            let id = match cur {
                Some(c) => s(c, "id").to_string(),
                None => {
                    next += 1;
                    format!("P{next:02}")
                }
            };
            targets.push(json!({
                "id": id, "isNew": cur.is_none(), "action": if cur.is_none() { "追加" } else { t.action.as_str() },
                "title": if t.title.is_empty() { cur.map(|c| s(c, "title")).unwrap_or("") } else { &t.title },
                "statement": if keep { cur.unwrap()["statement"].clone() } else { json!(t.statement) },
                "newValue": t.new_value, "cases": if keep { cur.unwrap()["cases"].clone() } else { json!(t.cases) }, "reason": t.reason,
                "before": cur.map(|c| json!({ "statement": c["statement"], "cases": c["cases"] })),
            }));
        }
        let plan = json!({ "understanding": draft.understanding, "kind": draft.kind, "impact": draft.impact, "question": draft.question, "targets": targets });
        let has_targets = !targets.is_empty();
        let reasons = if has_targets { Self::judge(&p.general, &promises, &plan) } else { vec![] };
        if has_targets {
            live::note(pid, "gatekeeper", "start", "計画を、約束ごとの「現場で変えてよい範囲」と照らしています");
            live::note(pid, "gatekeeper", "done", &if reasons.is_empty() { "範囲の中です。現場の判断で進められます".to_string() } else { format!("範囲の外です。管理者に回します: {}", reasons.join(" / ")) });
        }
        ch.data["plan"] = plan;
        ch.life = lifecycle::step(ch.life, Event::PlanReady(has_targets, reasons.is_empty())).ok_or(anyhow!("計画を受け取れる状態ではありません"))?;
        match ch.life.status {
            Status::NeedsInfo => ch.data["note"] = json!(if draft.question.is_empty() { "依頼からどの約束を変えるか読み取れませんでした。言い方を変えてもう一度お願いします。".to_string() } else { draft.question.clone() }),
            Status::Escalated => {
                ch.data["escalation"] = json!(reasons);
                self.log(pid, "関所", "管理者へ引き継ぎ", &format!("{}「{}」は現場では確定できないため、管理者の判断待ちにしました。{}", ch.id, ch.request, reasons.join(" / "))).await;
            }
            _ => {}
        }
        // 現場の範囲に入っている計画は、依頼した人の承認として、そのまま改修と検証まで進める。
        // 計画と確認例は、確定の前に結果と並べて確かめてもらう (確定するまで、今のアプリは変わらない)。
        if ch.life.status == Status::AwaitingPlan && lifecycle::may(lifecycle::Role::Employee, Event::ApprovePlan) {
            ch.life = lifecycle::step(ch.life, Event::ApprovePlan).ok_or(anyhow!("改修に進めません"))?;
            ch.data["planApprovedBy"] = json!(format!("{} (依頼と同時)", ch.by_name));
            store::change_put(&self.db, &ch).await?;
            return self.build(pid, cid, false, true).await;
        }
        store::change_put(&self.db, &ch).await?;
        Ok(())
    }

    // ================= 3. 改修と検証 =================
    fn hash_dir(dir: &Path) -> String {
        fn walk(d: &Path, h: &mut Sha256) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for p in entries {
                if p.is_dir() {
                    walk(&p, h);
                } else if p.file_name().map(|n| n != ".start.log").unwrap_or(true) {
                    h.update(p.to_string_lossy().as_bytes());
                    h.update(std::fs::read(&p).unwrap_or_default());
                }
            }
        }
        let mut h = Sha256::new();
        walk(dir, &mut h);
        format!("{:x}", h.finalize())
    }

    fn copy_dir(from: &Path, to: &Path) -> Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let name = e.file_name();
            if [".git", "target", ".start.log"].iter().any(|x| name == *x) {
                continue;
            }
            if e.file_type()?.is_dir() {
                Self::copy_dir(&e.path(), &to.join(&name))?;
            } else {
                std::fs::copy(e.path(), to.join(&name))?;
            }
        }
        Ok(())
    }

    async fn diff_of(&self, pid: &str, ws: &Path) -> String {
        let out = tokio::process::Command::new("diff").arg("-ruN").arg("-x").arg(".start.log").arg(self.app_dir(pid)).arg(ws).output().await;
        out.map(|o| String::from_utf8_lossy(&o.stdout).replace(&*self.app_dir(pid).to_string_lossy(), "確定版").replace(&*ws.to_string_lossy(), "作業中")).unwrap_or_default()
    }

    /// 安全係 (AI ではない): 差分で足された行に、危ない型が無いかを調べる
    fn safety_scan(diff: &str) -> Vec<String> {
        const BAD: &[(&str, &str)] = &[("child_process", "コマンドの実行"), ("execSync", "コマンドの実行"), ("spawn(", "コマンドの実行"), ("eval(", "文字列をコードとして実行"), ("new Function", "文字列をコードとして実行"), ("rmSync", "ファイルの削除"), ("unlinkSync", "ファイルの削除"), ("fs.rm", "ファイルの削除"), ("process.env", "環境変数 (鍵) の読み取り"), ("https://", "外部への通信"), ("http://", "外部への通信"), ("DROP TABLE", "表の削除"), ("drop table", "表の削除")];
        // ファイルごとに、足された行と消された行でその型が出る回数を数え、増えた分だけを「足された」とみなす
        // (もともとある行を書き直しただけなら、数えない)
        let mut count: std::collections::BTreeMap<(String, usize), i64> = std::collections::BTreeMap::new();
        let mut file = String::new();
        for line in diff.lines() {
            if let Some(f) = line.strip_prefix("+++ ") {
                file = f.split('\t').next().unwrap_or("").trim_start_matches("作業中/").to_string();
            } else if line.starts_with("--- ") || file.starts_with("dist/vendor") {
                continue;
            } else if let Some(sign) = match line.chars().next() { Some('+') => Some(1), Some('-') => Some(-1), _ => None } {
                let clean = line.replace("http://127.0.0.1", "").replace("http://localhost", "").replace("http://www.w3.org", "");
                for (i, (pat, _)) in BAD.iter().enumerate() {
                    let n = clean.matches(pat).count() as i64;
                    if n > 0 {
                        *count.entry((file.clone(), i)).or_insert(0) += sign * n;
                    }
                }
            }
        }
        let mut hits: Vec<String> = count.into_iter().filter(|(_, n)| *n > 0).map(|((file, i), _)| format!("{file}: {} ({})", BAD[i].1, BAD[i].0)).collect();
        hits.sort();
        hits.dedup();
        hits
    }

    /// 改修の一式: アーキテクト → DB エンジニア・バックエンドエンジニア・フロントエンドエンジニア (同時) → コードレビュアー → 安全係 → (指摘があれば) デバッガー。
    /// 直し (failures あり) のときはデバッガーだけが動く
    async fn run_builder(&self, pid: &str, ch: &mut Ch, failures: Option<String>) -> Result<()> {
        let promises = store::promises_list(&self.db, pid).await?;
        let empty = vec![];
        let targets = ch.data["plan"]["targets"].as_array().unwrap_or(&empty).clone();
        let ids: Vec<&str> = targets.iter().map(|t| s(t, "id")).collect();
        let guard = Self::hash_dir(&self.app_dir(pid)) + &Self::hash_dir(&self.dir(pid).join("notebook"));
        let ws = self.ws_dir(pid, &ch.id);
        let full: Vec<Value> = targets.iter().map(|t| json!({ "id": t["id"], "action": t["action"], "statement": t["statement"], "cases": t["cases"] })).collect();
        let keep: Vec<String> = promises.iter().filter(|p| !ids.contains(&s(p, "id"))).map(|p| format!("{} {}", s(p, "id"), s(p, "statement"))).collect();
        let mut notes = ch.data["builderNotes"].as_array().cloned().unwrap_or_default();
        let mut fix = failures.clone();
        let mut teamed = false;

        if failures.is_none() {
            self.job_step(pid, "アーキテクトがコードを読み、仕事を担当に分けています");
            match self.ask(pid, &Architect, &ArchitectBrief { request: ch.request.clone(), targets: full.clone(), keep: keep.clone(), workdir: ws.clone() }).await {
                Ok(design) => {
                    teamed = true;
                    ch.data["design"] = json!(design);
                    let owners: Vec<&str> = design.tasks.iter().map(|t| t.owner.as_str()).collect();
                                        let names: Vec<&str> = [("data", "DB エンジニア"), ("api", "バックエンドエンジニア"), ("ui", "フロントエンドエンジニア")].iter().filter(|(o, _)| owners.contains(o)).map(|(_, n)| *n).collect();
                    self.job_step(pid, &format!("{}が、{}", names.join("・"), if names.len() > 1 { "それぞれの担当を同時に直しています" } else { "担当のファイルを直しています" }));
                    let brief = |owner: &str| -> Option<SpecBrief> {
                        let mine: Vec<&agents::Task> = design.tasks.iter().filter(|t| t.owner == owner).collect();
                        if mine.is_empty() {
                            return None;
                        }
                        Some(SpecBrief { request: ch.request.clone(), contract: design.contract.clone(), instruction: mine.iter().map(|t| t.instruction.clone()).collect::<Vec<_>>().join("\n"), files: mine.iter().flat_map(|t| t.files.clone()).collect(), targets: full.clone(), keep: keep.clone(), workdir: ws.clone() })
                    };
                    let (bd, ba, bu) = (brief("data"), brief("api"), brief("ui"));
                    let (rd, ra, ru) = tokio::join!(
                        async { match &bd { Some(b) => Some(self.ask(pid, &DataDev, b).await), None => None } },
                        async { match &ba { Some(b) => Some(self.ask(pid, &ApiDev, b).await), None => None } },
                        async { match &bu { Some(b) => Some(self.ask(pid, &UiDev, b).await), None => None } },
                    );
                    let mut problems = Vec::new();
                    for (name, r) in [("DB エンジニア", rd), ("バックエンドエンジニア", ra), ("フロントエンドエンジニア", ru)] {
                        match r {
                            Some(Ok(text)) => notes.push(json!({ "at": now(), "text": format!("{name}: {text}"), "repair": false })),
                            Some(Err(e)) => problems.push(format!("{name}の作業が終わりませんでした ({e})。この担当の分も仕上げてください")),
                            None => {}
                        }
                    }
                    self.job_step(pid, "コードレビュアーが、係の書いた差分を読んでいます");
                    let diff = self.diff_of(pid, &ws).await;
                    let brief = ReviewerBrief { request: ch.request.clone(), contract: design.contract.clone(), targets: full.iter().map(|t| format!("- {} {}", s(t, "id"), s(t, "statement"))).collect(), keep: keep.iter().map(|k| format!("- {k}")).collect(), diff: diff.chars().take(60000).collect() };
                    if let Ok(review) = self.ask(pid, &Reviewer, &brief).await {
                        ch.data["review"] = json!(review);
                        problems.extend(review.issues);
                    }
                    if !problems.is_empty() {
                        fix = Some(format!("コードレビュアーの指摘:\n{}", problems.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n")));
                    }
                }
                Err(e) => live::note(pid, "orchestrator", "step", &format!("仕事を分けられなかったので、デバッガーがまとめて直します ({e})")),
            }
        }

        // 直すものが無い直し (安全係の判定のやり直しなど) では、AI を呼ばない
        let nothing = failures.as_deref().map(|f| f.trim().is_empty()).unwrap_or(false);
        if !nothing && (!teamed || fix.is_some()) {
            self.job_step(pid, if !teamed && failures.is_none() { "デバッガーがコードを直しています" } else if failures.is_some() { "デバッガーが、検証で通らなかった所を直しています" } else { "デバッガーが、コードレビュアーの指摘を直しています" });
            // デバッガーに渡すのは、作業フォルダ・認められた計画・守り続ける約束の文だけ
            let brief = BuilderBrief { request: ch.request.clone(), targets: full, keep, failures: fix.clone(), workdir: ws.clone() };
            let text = self.ask(pid, &Builder, &brief).await?;
            notes.push(json!({ "at": now(), "text": text, "repair": fix.is_some() }));
        }
        if guard != Self::hash_dir(&self.app_dir(pid)) + &Self::hash_dir(&self.dir(pid).join("notebook")) {
            bail!("作業フォルダの外が書き換えられたため、止めました");
        }
        live::note(pid, "safety", "start", "差分に、外部への通信・コマンドの実行・削除が足されていないかを調べています");
        let hits = Self::safety_scan(&self.diff_of(pid, &ws).await);
        live::note(pid, "safety", if hits.is_empty() { "done" } else { "fail" }, &if hits.is_empty() { "危ない型は見つかりませんでした。検証に進めます".to_string() } else { format!("止めます: {}", hits.join(" / ")) });
        ch.data["safety"] = json!(hits);
        ch.data["builderNotes"] = json!(notes);
        Ok(())
    }

    /// 変えた約束と、変えていない約束を全部実行する。全部合格なら true
    async fn run_verify(&self, pid: &str, ch: &mut Ch) -> Result<bool> {
        let p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let promises = store::promises_list(&self.db, pid).await?;
        self.job_step(pid, "実行係がすべての確認例を実行しています");
        let empty = vec![];
        let targets = ch.data["plan"]["targets"].as_array().unwrap_or(&empty).clone();
        let mut list: Vec<(String, String, &'static str, Vec<Case>)> = promises.iter()
            .filter(|x| s(x, "status") == "守られている" && !targets.iter().any(|t| t["id"] == x["id"]))
            .map(|x| (s(x, "id").to_string(), s(x, "title").to_string(), "変えていない約束", cases_of(&x["cases"]))).collect();
        for t in &targets {
            list.push((s(t, "id").to_string(), s(t, "title").to_string(), if t["isNew"].as_bool().unwrap_or(false) { "新しい約束" } else { "変えた約束" }, cases_of(&t["cases"])));
        }
        list.sort_by(|a, b| a.0.cmp(&b.0));
        let ws = self.ws_dir(pid, &ch.id);
        let results = self.verify_dir(&p, &ws, &list.iter().map(|x| (x.0.clone(), x.3.clone())).collect::<Vec<_>>()).await;
        let all_ok = !results.is_empty() && results.iter().all(|r| r.ok);
        ch.data["results"] = json!(list.iter().zip(results.iter()).map(|(l, r)| { let mut v = json!(r); v["title"] = json!(l.1); v["role"] = json!(l.2); v }).collect::<Vec<_>>());
        ch.data["verifiedAt"] = json!(now());
        ch.data["diff"] = json!(self.diff_of(pid, &ws).await);
        ch.data["explanation"] = Value::Null;
        if !all_ok {
            let failures: Vec<Value> = list.iter().zip(results.iter()).filter(|(_, r)| !r.ok).map(|(l, r)| json!({ "約束": promises.iter().find(|x| s(x, "id") == l.0).map(|x| x["statement"].clone()).unwrap_or(json!(l.1)), "通らなかった確認例": r.cases.iter().filter(|c| !c.ok).map(|c| json!({ "確認例": c.label, "実際": c.steps.iter().flat_map(|s| s.problems.clone()).collect::<Vec<_>>() })).collect::<Vec<_>>() })).collect();
            self.job_step(pid, "説明係が結果を言葉にしています");
            if let Ok(text) = self.ask(pid, &Explainer, &ExplainerBrief { failures }).await {
                ch.data["explanation"] = json!(text);
            }
        }
        ch.data["preview"] = json!(self.start_app(&ws, p.port_base + 2, &p.start_cmd).await.is_ok());
        Ok(all_ok)
    }

    fn failure_text(ch: &Ch) -> String {
        let empty = vec![];
        ch.data["results"].as_array().unwrap_or(&empty).iter().filter(|r| !r["ok"].as_bool().unwrap_or(false)).map(|r| {
            let cases = r["cases"].as_array().unwrap_or(&empty).iter().filter(|c| !c["ok"].as_bool().unwrap_or(false)).map(|c| format!("  - {}: {}", s(c, "label"), c["steps"].as_array().unwrap_or(&empty).iter().flat_map(|st| st["problems"].as_array().cloned().unwrap_or_default()).map(|p| p.as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join(" / "))).collect::<Vec<_>>().join("\n");
            format!("{} {}:\n{cases}{}", s(r, "id"), s(r, "title"), r["error"].as_str().map(|e| format!("  - {e}")).unwrap_or_default())
        }).collect::<Vec<_>>().join("\n")
    }

    /// 改修 (または直し) をして検証する。状態は building のまま呼ぶ
    pub async fn build(&self, pid: &str, cid: &str, repair: bool, fresh: bool) -> Result<()> {
        let mut ch = store::change_get(&self.db, pid, cid).await?.ok_or(anyhow!("変更がありません"))?;
        if fresh {
            let ws = self.dir(pid).join("workspaces").join(cid);
            let _ = std::fs::remove_dir_all(&ws);
            Self::copy_dir(&self.app_dir(pid), &ws.join("app"))?;
        }
        if fresh || repair {
            let failures = if repair { Some(Self::failure_text(&ch)) } else { None };
            self.run_builder(pid, &mut ch, failures).await?;
        }
        let mut pass = self.run_verify(pid, &mut ch).await?;
        let hits: Vec<String> = ch.data["safety"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        if !hits.is_empty() {
            pass = false;
            ch.data["explanation"] = json!(format!("安全係が止めました。差分に、次の型が足されています: {}。確認例に合格していても、このままでは確定できません。", hits.join(" / ")));
        }
        ch.life = lifecycle::step(ch.life, Event::Verified(pass)).ok_or(anyhow!("検証の結果を受け取れる状態ではありません"))?;
        store::change_put(&self.db, &ch).await?;
        Ok(())
    }

    // ================= 4. 確定 =================
    /// 確定する変更を、プロジェクトごとの git リポジトリに「枝 change/<番号> → main へ合流 → 版の札」として残す。
    /// 返すのは変更のコミットの短い番号。origin があれば枝と main を push する (Pull Request を開くのは次の段)
    fn git_record(&self, pid: &str, ch: &store::Ch, by: &str, old_app: &Path, ws: &Path, version: i32) -> Result<String> {
        let repo = self.dir(pid).join("repo");
        let git = |args: &[&str]| -> Result<String> {
            let out = std::process::Command::new("git").current_dir(&repo).args(["-c", "user.name=Promise Factory", "-c", "user.email=promise-factory@localhost", "-c", "commit.gpgsign=false"]).args(args).output()?;
            if !out.status.success() {
                return Err(anyhow!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim().to_string()));
            }
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        };
        let replace = |from: &Path| -> Result<()> {
            for e in std::fs::read_dir(&repo)? {
                let e = e?;
                if e.file_name() != ".git" {
                    if e.file_type()?.is_dir() { std::fs::remove_dir_all(e.path())? } else { std::fs::remove_file(e.path())? }
                }
            }
            Self::copy_dir(from, &repo)
        };
        if !repo.join(".git").exists() {
            std::fs::create_dir_all(&repo)?;
            git(&["init", "-q", "-b", "main"])?;
            replace(old_app)?;
            git(&["add", "-A"])?;
            git(&["commit", "-q", "--allow-empty", "-m", &format!("第 {version} 版 (開発担当から受け取った版)")])?;
            git(&["tag", "-f", &format!("v{version}")])?;
        }
        let branch = format!("change/{}", ch.id);
        git(&["checkout", "-q", "main"])?;
        git(&["checkout", "-q", "-B", &branch])?;
        replace(ws)?;
        git(&["add", "-A"])?;
        let empty = vec![];
        let targets: Vec<String> = ch.data["plan"]["targets"].as_array().unwrap_or(&empty).iter().map(|t| format!("- {} ({}) {}", s(t, "id"), s(t, "action"), s(t, "statement"))).collect();
        let results = ch.data["results"].as_array().unwrap_or(&empty);
        let cases: i64 = results.iter().map(|r| r["ran"].as_i64().unwrap_or(0)).sum();
        let body = format!("{}: {}\n\n頼んだ人: {}\n確定した人: {}\n\n変えた約束:\n{}\n\n検証: 約束 {} 個・確認例 {} 個がすべて合格 (確定の直前に実行)", ch.id, ch.request, ch.by_name, by, targets.join("\n"), results.len(), cases);
        git(&["commit", "-q", "--allow-empty", "-m", &body])?;
        let commit = git(&["rev-parse", "--short", "HEAD"])?;
        // 出口が決まっていれば、合流の前に枝を push して Pull Request を開く。その後 main を push すると、PR は合流済みになる
        let remote = if pid == "demo" { self.demo_repo.clone() } else { None };
        let mut pr = None;
        if let Some(r) = &remote {
            let url = format!("https://github.com/{r}.git");
            if git(&["remote", "get-url", "origin"]).is_err() {
                git(&["remote", "add", "origin", &url])?;
                // デモはやり直すたびに履歴を作り直すので、最初の版は上書きで送る
                git(&["push", "-q", "--force", "origin", &format!("v{version}^{{commit}}:refs/heads/main")])?;
            }
            git(&["push", "-q", "--force", "origin", &branch])?;
            let out = std::process::Command::new("gh").current_dir(&repo).args(["pr", "create", "--repo", r, "--base", "main", "--head", &branch, "--title", &format!("{}: {}", ch.id, ch.request), "--body", &body]).output()?;
            if out.status.success() {
                pr = Some(String::from_utf8_lossy(&out.stdout).trim().to_string());
            }
        }
        git(&["checkout", "-q", "main"])?;
        git(&["merge", "-q", "--no-ff", &branch, "-m", &format!("確定: {} を第 {} 版として反映", ch.id, version + 1)])?;
        git(&["tag", "-f", &format!("v{}", version + 1)])?;
        if remote.is_some() {
            git(&["push", "-q", "origin", "main"])?;
        }
        Ok(match pr { Some(url) => format!("{commit} {url}"), None => commit })
    }

    pub async fn confirm(&self, pid: &str, cid: &str, by: &str) -> Result<()> {
        let mut ch = store::change_get(&self.db, pid, cid).await?.ok_or(anyhow!("変更がありません"))?;
        // 押された時点でもう一度、全部の確認例を実行する。画面の表示ではなく、この結果で決める
        let pass = self.run_verify(pid, &mut ch).await?;
        ch.life = lifecycle::step(ch.life, Event::Confirm(pass)).ok_or(anyhow!("確定できる状態ではありません"))?;
        if ch.life.status != Status::Confirmed {
            store::change_put(&self.db, &ch).await?;
            self.log(pid, "関所", "確定を止めた", &format!("{} は確定の直前の検証で不合格になったため、反映を止めました", ch.id)).await;
            return Ok(());
        }
        let mut p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let promises = store::promises_list(&self.db, pid).await?;
        let (app, ws) = (self.app_dir(pid), self.ws_dir(pid, cid));
        Self::copy_dir(&app, &self.dir(pid).join("releases").join(format!("v{}", p.version)).join("app"))?;
        // 変更 1 件 = 枝 1 本。確定版の履歴を git に残す (失敗しても確定は止めない)
        match self.git_record(pid, &ch, by, &app, &ws, p.version) {
            Ok(out) => {
                let mut it = out.splitn(2, ' ');
                ch.data["commit"] = json!(it.next().unwrap_or(""));
                if let Some(url) = it.next() {
                    ch.data["pr"] = json!(url);
                }
            }
            Err(e) => self.log(pid, "記録係", "git の記録に失敗", &format!("{}: {e}", ch.id)).await,
        }
        // 動いているアプリの今のデータを新しい版に引き継ぐ
        self.carry_state(&p, &ws).await;
        std::fs::remove_dir_all(&app)?;
        Self::copy_dir(&ws, &app)?;
        let empty = vec![];
        let mut lines = Vec::new();
        for t in ch.data["plan"]["targets"].as_array().unwrap_or(&empty) {
            let next = match promises.iter().find(|x| x["id"] == t["id"]) {
                Some(cur) => {
                    let mut n = cur.clone();
                    let mut hist = cur["history"].as_array().cloned().unwrap_or_default();
                    hist.push(json!({ "version": cur["version"], "statement": cur["statement"], "cases": cur["cases"], "status": cur["status"], "until": now(), "changeId": ch.id }));
                    lines.push(format!("{} ({})「{}」→「{}」", s(t, "id"), s(t, "action"), s(cur, "statement"), s(t, "statement")));
                    n["history"] = json!(hist);
                    n["title"] = t["title"].clone();
                    n["statement"] = t["statement"].clone();
                    n["cases"] = t["cases"].clone();
                    n["version"] = json!(cur["version"].as_i64().unwrap_or(1) + 1);
                    n["status"] = json!("守られている");
                    n
                }
                None => {
                    lines.push(format!("{} (追加)「{}」", s(t, "id"), s(t, "statement")));
                    json!({ "id": t["id"], "title": t["title"], "statement": t["statement"], "category": "業務", "source": { "section": format!("変更依頼 {}", ch.id), "quote": ch.request, "by": ch.by_name }, "cases": t["cases"], "policy": { "change": "現場", "range": null, "fix": "現場", "quote": "" }, "version": 1, "status": "守られている", "history": [] })
                }
            };
            store::promise_put(&self.db, pid, &next).await?;
        }
        p.version += 1;
        store::project_put(&self.db, &p).await?;
        live::note(pid, "librarian", "done", &format!("{} を第 {} 版として記録しました (約束・証跡・git)", ch.id, p.version));
        ch.data["confirmedBy"] = json!(by);
        ch.data["confirmedAt"] = json!(now());
        ch.data["releasedVersion"] = json!(p.version);
        ch.data["preview"] = json!(false);
        store::change_put(&self.db, &ch).await?;
        let total: u64 = ch.data["results"].as_array().unwrap_or(&empty).iter().map(|r| r["ran"].as_u64().unwrap_or(0)).sum();
        self.log(pid, by, "確定", &format!("{}「{}」を確定しました。{}。検証: {} 個の約束、{total} 個の確認例がすべて合格。アプリは第 {} 版になりました。", ch.id, ch.request, lines.join(" / "), ch.data["results"].as_array().map(|a| a.len()).unwrap_or(0), p.version)).await;
        self.stop_app(p.port_base + 2).await;
        self.start_app(&app, p.port_base + 1, &p.start_cmd).await?;
        let ev = self.dir(pid).join("notebook").join("evidence");
        std::fs::create_dir_all(&ev)?;
        std::fs::write(ev.join(format!("{}.json", ch.id)), serde_json::to_string_pretty(&json!({ "依頼": ch.request, "依頼した人": ch.by_name, "確定した人": by, "進み方": ch.life, "記録": ch.data }))?)?;
        tokio::time::sleep(Duration::from_millis(1200)).await;
        self.snapshot_context(pid).await?;
        self.export(pid).await
    }

    /// デモ用: 作業中のコードにわざと不具合を混ぜる (承認済みでも編集できてしまうようにする)
    pub fn inject_fault(&self, pid: &str, cid: &str) -> Result<()> {
        let file = self.ws_dir(pid, cid).join("src").join("rules.js");
        let src = std::fs::read_to_string(&file)?;
        let mark = "if (expense.status === '承認済み') return";
        if !src.contains(mark) {
            bail!("不具合を混ぜる場所が見つかりませんでした");
        }
        std::fs::write(&file, src.replace(mark, "if (expense.status === '承認ずみ') return"))?;
        Ok(())
    }

    /// 約束と記録をファイルにも書き出す (特定の AI やこのサーバーに依存しない形で会社に残す)
    pub async fn export(&self, pid: &str) -> Result<()> {
        let p = store::project_get(&self.db, pid).await?.ok_or(anyhow!("プロジェクトがありません"))?;
        let promises = store::promises_list(&self.db, pid).await?;
        let dir = self.dir(pid).join("notebook");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("promises.json"), serde_json::to_string_pretty(&json!({ "app": p.name, "docSource": p.doc_name, "version": p.version, "acceptedBy": p.accepted_by, "general": p.general, "promises": promises }))?)?;
        let mut md = format!("# {} の約束 (Promise)\n\n第 {} 版 / もとの文書: {}\n\nこのファイルは PostgreSQL の正本から自動で書き出しています。\n", p.name, p.version, p.doc_name);
        for x in &promises {
            md.push_str(&format!("\n## {} {} (第 {} 版・{})\n\n{}\n\n根拠の一文: 「{}」\n\n確認例:\n", s(x, "id"), s(x, "title"), x["version"], s(x, "status"), s(x, "statement"), s(&x["source"], "quote")));
            for k in cases_of(&x["cases"]) {
                md.push_str(&format!("- {}\n", k.label));
                for st in &k.steps {
                    md.push_str(&format!("  - {}\n", runner::describe_step(st)));
                }
            }
        }
        std::fs::write(dir.join("promises.md"), md)?;
        let mut log = String::from("# 判断・承認・改修の記録\n");
        let mut events = store::events_list(&self.db, pid).await?;
        events.reverse();
        for e in events {
            log.push_str(&format!("\n- {} [{}] {}: {}", s(&e, "at"), s(&e, "kind"), s(&e, "actor"), s(&e, "body")));
        }
        std::fs::write(dir.join("log.md"), log)?;
        Ok(())
    }

    /// 人の操作で状態を進める。役割と今の状態の両方を、証明した規則で確かめる
    pub fn advance(life: Life, role: Role, e: Event) -> Result<Life> {
        if !lifecycle::may(role, e) {
            bail!("この操作をする権限がありません");
        }
        lifecycle::step(life, e).ok_or(anyhow!("今の状態ではこの操作はできません"))
    }

    /// 処理が失敗したときに、変更を「失敗」にする
    pub async fn fail_change(&self, pid: &str, cid: &str, why: &str) {
        if let Ok(Some(mut ch)) = store::change_get(&self.db, pid, cid).await {
            if let Some(next) = lifecycle::step(ch.life, Event::Error) {
                ch.life = next;
            }
            ch.data["error"] = json!(why);
            let _ = store::change_put(&self.db, &ch).await;
        }
    }
}
