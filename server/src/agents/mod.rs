//! 役割ごとの AI エージェント。
//!
//! 考え方: 1 つの役割 = 1 つの型。それぞれが「受け取る情報 (Brief)」と「返す情報 (Report)」を
//! 自分の型として持ち、ほかの役割の情報には触れない。係どうしは直接話さず、流れを進める側
//! (factory.rs) が Report を受け取り、次の係に必要な分だけを Brief に詰め直して渡す。
//! 合否と範囲の判定は AI の係に持たせない (runner.rs と lifecycle.rs が受け持つ)。

use crate::runner::Case;
use anyhow::{anyhow, bail, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

// 係ごとのファイル (1 つの係 = 1 つのファイル)
mod reader;
mod planner;
mod builder;
mod architect;
mod specialists;
mod reviewer;
mod explainer;
mod strategist;
pub use reader::*;
pub use planner::*;
pub use builder::*;
pub use architect::*;
pub use specialists::*;
pub use reviewer::*;
pub use explainer::*;
pub use strategist::*;

// ================= 共通の型 =================

/// 役割の名札。画面の「エージェント」の表と、実行の記録に使う
#[derive(Serialize, Clone, Copy)]
pub struct Card {
    pub role: &'static str,
    pub name: &'static str,
    pub ai: bool,
    pub job: &'static str,
    /// 渡される情報
    pub sees: &'static [&'static str],
    /// 渡されない情報 (疎にしている所)
    pub hidden: &'static [&'static str],
    /// 返すもの
    pub returns: &'static str,
    pub tools: &'static str,
}

pub trait Agent {
    const CARD: Card;
    type Brief: Serialize + Sync;
    type Report: Send;
    fn system(&self) -> String;
    fn prompt(&self, brief: &Self::Brief) -> String;
    fn parse(&self, text: &str) -> Result<Self::Report>;
    /// 道具を使う係だけが作業フォルダを持つ
    fn workdir(&self, _brief: &Self::Brief) -> Option<PathBuf> {
        None
    }
    /// 書き換えてよいファイル。None は作業フォルダの中なら自由、Some は並べたファイルだけ (空なら読むだけ)
    fn writable(&self, _brief: &Self::Brief) -> Option<Vec<String>> {
        None
    }
}

tokio::task_local! {
    /// 今の係が書き換えてよいファイル
    static WRITABLE: Option<Vec<String>>;
}
fn norm(path: &str) -> &str {
    path.trim_start_matches("./")
}

/// AI の呼び出し口。別のモデルに替えるときはここに足す
#[derive(Clone)]
pub enum Llm {
    /// 手元の Claude CLI を子プロセスで呼ぶ
    ClaudeCli { model: String },
    /// OpenAI の API を直接呼ぶ (OPENAI_API_KEY があるとき)。道具は、作業フォルダの中だけを読み書きできる 3 つを自前で渡す
    OpenAi { key: String, model: String, base: String },
}

pub struct Answer {
    pub text: String,
    pub model: String,
    pub seconds: u64,
}

impl Llm {
    pub fn from_env() -> Llm {
        let key = std::env::var("OPENAI_API_KEY").unwrap_or_default();
        if !key.trim().is_empty() && std::env::var("PF_LLM").map(|x| x != "claude").unwrap_or(true) {
            return Llm::OpenAi { key: key.trim().to_string(), model: std::env::var("PF_OPENAI_MODEL").unwrap_or_else(|_| "gpt-6.2-sol".into()), base: std::env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into()) };
        }
        Llm::ClaudeCli { model: std::env::var("PF_MODEL").unwrap_or_else(|_| "sonnet".into()) }
    }
    pub fn name(&self) -> String {
        match self {
            Llm::ClaudeCli { model } => format!("Claude CLI ({model})"),
            Llm::OpenAi { model, .. } => format!("OpenAI API ({model})"),
        }
    }

    /// 作業フォルダの中の相対パスだけを通す
    fn inside(cwd: &std::path::Path, rel: &str) -> Result<PathBuf> {
        let p = std::path::Path::new(rel);
        if p.is_absolute() || p.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
            bail!("作業フォルダの外は扱えません: {rel}");
        }
        Ok(cwd.join(p))
    }
    fn list_files(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            if e.path().is_dir() { Self::list_files(&e.path(), base, out) } else if let Ok(r) = e.path().strip_prefix(base) { out.push(r.to_string_lossy().to_string()) }
        }
    }
    fn run_tool(cwd: &std::path::Path, name: &str, args: &Value) -> String {
        let path = args["path"].as_str().unwrap_or("");
        let r: Result<String> = (|| match name {
            "list_files" => { let mut v = Vec::new(); Self::list_files(cwd, cwd, &mut v); v.sort(); Ok(v.join("\n")) }
            "read_file" => Ok(std::fs::read_to_string(Self::inside(cwd, path)?)?),
            "write_file" | "edit_file" => {
                if let Ok(Some(allowed)) = WRITABLE.try_with(|w| w.clone()) {
                    if !allowed.iter().any(|a| norm(a) == norm(path)) {
                        crate::live::here("fail", &format!("担当ではないファイルは書けません: {path}"));
                        bail!("このファイルはあなたの担当ではないので書けません: {path}。担当のファイルだけを直してください");
                    }
                }
                let p = Self::inside(cwd, path)?;
                if name == "edit_file" {
                    let (old, new) = (args["old"].as_str().unwrap_or(""), args["new"].as_str().unwrap_or(""));
                    let text = std::fs::read_to_string(&p)?;
                    let n = if old.is_empty() { 0 } else { text.matches(old).count() };
                    if n != 1 {
                        bail!("old がファイルの中に {n} か所あります。ちょうど 1 か所になるよう、前後の行を含めて指定し直してください");
                    }
                    std::fs::write(&p, text.replacen(old, new, 1))?;
                    return Ok(format!("{path} の 1 か所を置き換えました"));
                } if let Some(d) = p.parent() { std::fs::create_dir_all(d)?; } std::fs::write(&p, args["content"].as_str().unwrap_or(""))?; Ok(format!("{path} を書きました"))
            }
            _ => bail!("知らない道具です: {name}"),
        })();
        r.unwrap_or_else(|e| format!("エラー: {e}"))
    }

    async fn ask_openai(key: &str, model: &str, base: &str, system: &str, prompt: &str, cwd: Option<PathBuf>, tools: &str) -> Result<String> {
        // responses の口を使う (新しいモデルは、道具と推論の併用がこちらでしかできない)。続きは previous_response_id でつなぐ
        let client = reqwest::Client::new();
        let with_tools = !tools.is_empty() && cwd.is_some();
        let tool_defs = serde_json::json!([
            { "type": "function", "name": "list_files", "description": "作業フォルダの中のファイルの一覧", "parameters": { "type": "object", "properties": {} } },
            { "type": "function", "name": "read_file", "description": "作業フォルダの中のファイルを読む", "parameters": { "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] } },
            { "type": "function", "name": "edit_file", "description": "作業フォルダの中のファイルの一部だけを置き換える。old はファイルの中にちょうど 1 か所だけある文字列、new はその置き換え。今あるファイルを直すときは、必ずこれを使う (丸ごと書き直さない)", "parameters": { "type": "object", "properties": { "path": { "type": "string" }, "old": { "type": "string" }, "new": { "type": "string" } }, "required": ["path", "old", "new"] } },
            { "type": "function", "name": "write_file", "description": "新しいファイルを作る。今あるファイルは edit_file で直す (小さなファイルを丸ごと書き直すときだけ使ってよい)", "parameters": { "type": "object", "properties": { "path": { "type": "string" }, "content": { "type": "string" } }, "required": ["path", "content"] } }
        ]);
        let effort = std::env::var("PF_OPENAI_EFFORT").unwrap_or_default();
        let mut input = serde_json::json!([{ "role": "user", "content": prompt }]);
        let mut previous: Option<String> = None;
        for round in 0..40 {
            crate::live::here("think", if round == 0 { "渡された情報を読んで、考えています" } else { "道具の結果を見て、続きを考えています" });
            let mut body = serde_json::json!({ "model": model, "instructions": system, "input": input });
            if with_tools {
                body["tools"] = tool_defs.clone();
            }
            if !effort.is_empty() {
                body["reasoning"] = serde_json::json!({ "effort": effort });
            }
            if let Some(id) = &previous {
                body["previous_response_id"] = serde_json::json!(id);
            }
            let res = client.post(format!("{base}/responses")).bearer_auth(key).json(&body).timeout(Duration::from_secs(300)).send().await.map_err(|e| anyhow!("AI を呼び出せませんでした: {e}"))?;
            let status = res.status();
            let v: Value = res.json().await?;
            if !status.is_success() {
                bail!("AI がエラーを返しました ({status}): {}", v["error"]["message"].as_str().unwrap_or("").chars().take(300).collect::<String>());
            }
            let items = v["output"].as_array().cloned().unwrap_or_default();
            let calls: Vec<&Value> = items.iter().filter(|x| x["type"] == "function_call").collect();
            if calls.is_empty() {
                let text: String = items.iter().filter(|x| x["type"] == "message").flat_map(|x| x["content"].as_array().cloned().unwrap_or_default()).filter_map(|c| c["text"].as_str().map(str::to_string)).collect::<Vec<_>>().join("\n");
                return Ok(text);
            }
            previous = v["id"].as_str().map(str::to_string);
            let dir = cwd.clone().unwrap_or_default();
            let mut outs = Vec::new();
            for c in calls {
                let args: Value = serde_json::from_str(c["arguments"].as_str().unwrap_or("{}")).unwrap_or(Value::Null);
                let path = args["path"].as_str().unwrap_or("");
                crate::live::here("tool", &match c["name"].as_str().unwrap_or("") {
                    "list_files" => "作業フォルダのファイルの一覧を見ています".to_string(),
                    "read_file" => format!("読んでいます: {path}"),
                    "write_file" => format!("書いています: {path}"),
                    "edit_file" => format!("一部を直しています: {path}"),
                    other => format!("道具: {other}"),
                });
                let out = Self::run_tool(&dir, c["name"].as_str().unwrap_or(""), &args);
                outs.push(serde_json::json!({ "type": "function_call_output", "call_id": c["call_id"], "output": out.chars().take(60000).collect::<String>() }));
            }
            input = Value::Array(outs);
        }
        bail!("AI の作業が、決めた回数の中で終わりませんでした")
    }

    pub async fn ask(&self, system: &str, prompt: &str, cwd: Option<PathBuf>, tools: &str) -> Result<Answer> {
        let started = Instant::now();
        let model = match self {
            Llm::OpenAi { key, model, base } => {
                let text = Self::ask_openai(key, model, base, system, prompt, cwd, tools).await?;
                return Ok(Answer { text, model: model.clone(), seconds: started.elapsed().as_secs() });
            }
            Llm::ClaudeCli { model } => model,
        };
        let empty = std::env::temp_dir().join("promise-factory-empty");
        std::fs::create_dir_all(&empty)?;
        let mut cmd = tokio::process::Command::new("claude");
        cmd.args(["-p", "--model", model, "--system-prompt", system, "--setting-sources", "project", "--strict-mcp-config", "--disable-slash-commands", "--output-format", "json"]);
        if !tools.is_empty() {
            cmd.args(["--permission-mode", "acceptEdits"]);
        }
        cmd.args(["--tools", tools]);
        cmd.current_dir(cwd.unwrap_or(empty)).env_remove("CLAUDECODE").env_remove("CLAUDE_CODE_ENTRYPOINT");
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| anyhow!("AI を呼び出せませんでした: {e}"))?;
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(prompt.as_bytes()).await?;
        drop(stdin);
        let out = tokio::time::timeout(Duration::from_secs(300), child.wait_with_output()).await.map_err(|_| anyhow!("AI の応答が時間内に返りませんでした"))??;
        let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| anyhow!("AI の出力を読めませんでした: {}", String::from_utf8_lossy(&out.stderr).chars().take(300).collect::<String>()))?;
        if v["is_error"].as_bool().unwrap_or(false) {
            bail!("AI がエラーを返しました: {}", v["result"].as_str().unwrap_or("").chars().take(300).collect::<String>());
        }
        Ok(Answer { text: v["result"].as_str().unwrap_or("").to_string(), model: model.clone(), seconds: started.elapsed().as_secs() })
    }
}

/// 係に仕事を頼む。返事を読めなければ 1 回だけやり直す
pub async fn dispatch<A: Agent>(llm: &Llm, agent: &A, brief: &A::Brief) -> Result<(A::Report, Answer)> {
    let mut system = agent.system();
    if crate::live::en() {
        system.push_str("\n\nLanguage: write every human-readable string you return (titles, statements, labels, reasons, explanations, summaries) in clear, plain English, even though the source material is Japanese. Exceptions: quote sentences from the source document verbatim in their original language (a quote must match the document character for character), and keep IDs, API paths, field names, user IDs and values that the app itself stores or compares exactly as they are.");
    }
    let prompt = agent.prompt(brief);
    let mut last = anyhow!("返事がありません");
    for _ in 0..2 {
        let answer = WRITABLE.scope(agent.writable(brief), llm.ask(&system, &prompt, agent.workdir(brief), A::CARD.tools)).await?;
        match agent.parse(&answer.text) {
            Ok(report) => return Ok((report, answer)),
            Err(e) => last = e,
        }
        if !A::CARD.tools.is_empty() {
            break; // 道具を使う係は、やり直すと二重に書き換えるのでやり直さない
        }
    }
    Err(anyhow!("{}の返事を読めませんでした ({last})", A::CARD.name))
}

/// 前後に余計な文が付いても、最初の { から最後の } までを JSON として読む
fn parse_json<T: DeserializeOwned>(text: &str) -> Result<T> {
    let (s, e) = (text.find('{'), text.rfind('}'));
    match (s, e) {
        (Some(s), Some(e)) if e > s => Ok(serde_json::from_str(&text[s..=e])?),
        _ => bail!("JSON が見つかりません"),
    }
}

/// 記号や読み上げ用の行を落として、短い説明だけにする
fn plain_text(text: &str) -> String {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("🔊")).collect::<Vec<_>>().join("\n")
}

const CASE_FORMAT: &str = r#"確認例 (case) の形:
{ "label": "人が読む一文。例: 49,999円の申請は上長の承認が要らない",
  "steps": [ { "method": "POST" | "PUT" | "GET", "path": "/api/...", "as": "利用者の ID", "body": { ... }, "saveAs": "名前", "expect": { "status": 数字, "body": { ... }, "bodyNot": { ... } } } ] }
- path・body・expect の中の {名前.項目} (例: {e1.id}) は、前の手順で saveAs した応答の値に置き換わる。${...} や他の書き方は使わない。
- as は、文書に「だれとして操作するか」の決まり (利用者の ID) があるアプリでだけ付ける。その利用者として操作する。役割で結果が変わる約束では、どの手順にも必ず付ける。
- path・body・expect の {名前.項目} の項目は、応答が入れ子なら {名前.opportunity.id} のように . でたどれる (path の中では 1 段だけ)。
- expect の無い手順は準備の操作で、成功 (400 未満) しなければならない。確かめたい手順にだけ expect を付ける。
- expect.body は応答に含まれるべき項目 (部分一致)。配列は「その要素をすべて含む」で、要素がオブジェクトなら書いた項目だけを比べる。空の配列 [] は「空である」。
- expect.bodyNot は入っていてはいけない内容。配列は「その要素をどれも含まない」。
- 金額の境目は、境目のちょうどと 1 円手前の両方を必ず確認例にする。
- 確認例は互いに独立させ、必要なデータは手順の中で自分で作る。申請者と承認者は別の名前にする (同じ人を確かめたいときだけ同じにする)。
- 文書の API の節に書かれた宛先・項目名だけを使う。書かれていない項目を期待しない。
- 断られることは expect.status だけで確かめる。error の文面は文書に書かれていないので、expect.body に error の文字列を書かない。"#;


/// AI ではない係の名札。同じ表に並べて、誰が何を決めるかを見えるようにする
pub fn cards() -> Value {
    json!([
        Reader::CARD,
        Planner::CARD,
        Architect::CARD,
        DataDev::CARD,
        ApiDev::CARD,
        UiDev::CARD,
        Reviewer::CARD,
        Builder::CARD,
        Explainer::CARD,
        Strategist::CARD,
        Card { role: "measurer", name: "計測係", ai: false, job: "確定のあとの実データで、効果の約束が当たったかを判定する", sees: &["業務アプリが計算した数字", "効果の約束 (基準と目標)"], hidden: &["AI の説明", "提案の文"], returns: "効いた / 目標に届かず / 効かなかった / まだ分からない", tools: "" },
        Card { role: "checker", name: "照合係", ai: false, job: "約束の根拠の一文が、本当に文書にあるかを文字で照合する", sees: &["約束の候補", "開発担当の文書"], hidden: &[], returns: "登録できる / できない", tools: "" },
        Card { role: "gatekeeper", name: "関所", ai: false, job: "その変更を現場で確定できるかを、約束ごとの範囲と照らして決める。進み方の規則も守る", sees: &["計画の対象と数値", "約束ごとの変えてよい範囲", "操作した人の役割"], hidden: &["依頼の文の言い回し"], returns: "進めてよい / 管理者の判断が要る", tools: "" },
        Card { role: "safety", name: "安全係", ai: false, job: "差分に、外部への通信・コマンドの実行・ファイルの削除などが足されていないかを、決まった型で調べる", sees: &["確定版との差分"], hidden: &["AI の説明"], returns: "通してよい / 止める", tools: "" },
        Card { role: "watcher", name: "見張り係", ai: false, job: "業務アプリの設定が控えから変わっていないかを比べ、頼っているコードと約束を示す", sees: &["業務アプリの今の設定", "確定したときの控え", "コードと約束"], hidden: &[], returns: "差はない / 変わった所と影響", tools: "" },
        Card { role: "verifier", name: "実行係", ai: false, job: "確認例を検証用のアプリで実行し、合否と実際の結果を返す", sees: &["確認例", "検証用のアプリ"], hidden: &["依頼の文", "AI の説明"], returns: "約束ごとの合否", tools: "" },
        Card { role: "librarian", name: "記録係", ai: false, job: "約束・変更・承認・実行結果を PostgreSQL に残し、ファイルにも書き出す", sees: &["すべての記録"], hidden: &[], returns: "監査の記録", tools: "" },
    ])
}
