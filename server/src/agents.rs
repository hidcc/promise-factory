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
            "write_file" => { let p = Self::inside(cwd, path)?; if let Some(d) = p.parent() { std::fs::create_dir_all(d)?; } std::fs::write(&p, args["content"].as_str().unwrap_or(""))?; Ok(format!("{path} を書きました")) }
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
            { "type": "function", "name": "write_file", "description": "作業フォルダの中のファイルを、渡した中身で丸ごと書き換える", "parameters": { "type": "object", "properties": { "path": { "type": "string" }, "content": { "type": "string" } }, "required": ["path", "content"] } }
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
                    "write_file" => format!("書き換えています: {path}"),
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
    let system = agent.system();
    let prompt = agent.prompt(brief);
    let mut last = anyhow!("返事がありません");
    for _ in 0..2 {
        let answer = llm.ask(&system, &prompt, agent.workdir(brief), A::CARD.tools).await?;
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

// ================= 読み込み係 =================

pub struct Reader;

#[derive(Serialize)]
pub struct ReaderBrief {
    pub doc_name: String,
    pub doc_text: String,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct DraftPromise {
    pub id: String,
    pub title: String,
    pub statement: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub source: Value,
    #[serde(default)]
    pub cases: Vec<Case>,
    #[serde(default)]
    pub policy: Value,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Extraction {
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub promises: Vec<DraftPromise>,
    #[serde(default)]
    pub general: Value,
}

impl Agent for Reader {
    const CARD: Card = Card {
        role: "reader",
        name: "読み込み係",
        ai: true,
        job: "開発担当の文書から、約束・根拠の一文・確認例・現場で変えてよい範囲を取り出す",
        sees: &["開発担当の文書"],
        hidden: &["アプリのコード", "ほかの会社の情報", "過去の変更"],
        returns: "約束の候補 (根拠の一文つき)",
        tools: "",
    };
    type Brief = ReaderBrief;
    type Report = Extraction;

    fn system(&self) -> String {
        "あなたは「読み込み係」です。開発担当 (FDE) が残した引き継ぎ文書を読み、その会社のアプリが守るべき約束 (Promise) を取り出します。\n守ること:\n- 文書に書いてあるルールだけを取り出す。文書に無いルールを作らない。\n- 各約束には、文書から一字一句そのまま写した根拠の一文 (quote) を付ける。言い換えや要約をしない。途中を省かない。\n- 各約束に、アプリの API で確かめられる確認例を 2 個以上付ける。\n- 「現場で変えてよい範囲」の記述から、約束ごとに誰が変えられるかを読み取る。書かれていなければ「要確認」にする。\n- 返すのは JSON 1 個だけ。前置きや説明を書かない。".into()
    }

    fn prompt(&self, b: &ReaderBrief) -> String {
        format!(
            r#"次の文書から約束を取り出してください。

{CASE_FORMAT}

返す JSON の形:
{{ "app": "アプリの名前",
  "promises": [ {{
    "id": "P01 から順に",
    "title": "短い名前",
    "statement": "約束を一文で",
    "category": "業務" | "内部統制",
    "source": {{ "section": "文書の節の番号と名前", "quote": "文書からそのまま写した一文" }},
    "cases": [ 確認例, ... ],
    "policy": {{
      "change": "現場" | "要確認",   // この約束の中身を現場の判断で変えてよいか
      "range": {{ "min": 数字, "max": 数字 }} | null,   // 現場で変えてよい数値の幅 (円や % の数字だけ)。無ければ null
      "fix": "現場" | "要確認",   // 約束は変えずに、アプリを文書どおりに直す修正を現場の判断でしてよいか
      "quote": "その根拠になる文書の一文をそのまま。無ければ空文字" }} }} ],
  "general": {{ "addApprovalStage": "現場" | "要確認", "quote": "承認の段階を増やしてよいかの根拠の一文をそのまま。無ければ空文字",
    "addFeature": "現場" | "要確認",   // 既存のルールを変えない新しい機能を、現場の判断で足してよいか。文書に書かれていなければ "要確認"
    "featureQuote": "その根拠の一文をそのまま。無ければ空文字" }} }}

--- 文書: {} ---
{}"#,
            b.doc_name, b.doc_text
        )
    }

    fn parse(&self, text: &str) -> Result<Extraction> {
        parse_json(text)
    }
}

// ================= 計画係 =================

pub struct Planner;

#[derive(Serialize)]
pub struct PlannerBrief {
    pub request: String,
    /// 文書のうち API の節だけ。誰が変えてよいかの節は渡さない
    pub api_note: String,
    /// 約束の文と確認例だけ。変えてよい範囲 (policy) は渡さない
    pub promises: Vec<Value>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct DraftTarget {
    pub id: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub statement: String,
    #[serde(default, rename = "newValue")]
    pub new_value: Option<f64>,
    #[serde(default)]
    pub cases: Vec<Case>,
    #[serde(default)]
    pub reason: String,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct PlanDraft {
    #[serde(default)]
    pub understanding: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub targets: Vec<DraftTarget>,
    #[serde(default)]
    pub impact: String,
    #[serde(default)]
    pub question: String,
}

impl Agent for Planner {
    const CARD: Card = Card {
        role: "planner",
        name: "計画係",
        ai: true,
        job: "依頼を読み、どの約束をどう変えるかと、変えた後の確認例を示す",
        sees: &["依頼の文", "約束の文と確認例", "文書の API の節"],
        hidden: &["誰が変えてよいかの範囲", "アプリのコード", "依頼した人の名前と役割"],
        returns: "変更の計画 (変えた後の確認例つき)",
        tools: "",
    };
    type Brief = PlannerBrief;
    type Report = PlanDraft;

    fn system(&self) -> String {
        "あなたは「計画係」です。現場の担当者の依頼を読み、どの約束 (Promise) をどう変えるかの計画を作ります。コードは書きません。\n守ること:\n- 変える約束だけを targets に入れる。依頼に関係のない約束には触れない。\n- 変える約束には、変えた後の確認例を全部書き直して付ける (古い確認例は捨てられる)。境目のちょうどと 1 円手前を必ず入れる。\n- 新しい決まりを足す依頼なら、既存の約束を書き換えずに、新しい約束として足す (action は「追加」)。\n- 約束の文は変えず、アプリを約束どおりに直すだけの依頼なら action は「実装」にし、statement と cases は今のものをそのまま入れる。\n- その変更を誰が認めてよいか、変えてよい決まりかどうかは判断しない (別の仕組みが決める)。内部統制に関わる決まりを緩める依頼でも、断らずに「変えるとしたらこうなる」という計画を必ず作る。\n- 依頼の意味が読み取れないときだけ targets を空にして、question に聞きたいことを書く。\n- 返すのは JSON 1 個だけ。前置きや説明を書かない。".into()
    }

    fn prompt(&self, b: &PlannerBrief) -> String {
        format!(
            r#"依頼: 「{}」

{CASE_FORMAT}

アプリの API (確認例で使えるもの):
{}

今の約束:
{}

返す JSON の形:
{{ "understanding": "依頼をどう受け取ったかを、非エンジニアに分かる一文で",
  "kind": "数値の変更" | "承認段階の追加" | "新機能の追加" | "文書どおりに直す" | "その他",   // 既存の約束を変えずに機能を足すだけなら「新機能の追加」
  "targets": [ {{
    "id": "今の約束の ID。新しく足すなら NEW",
    "action": "変更" | "追加" | "実装",
    "title": "短い名前",
    "statement": "変えた後の約束を一文で",
    "newValue": 数字 | null,   // 数値の変更なら変えた後の値 (円や % の数字だけ)
    "cases": [ 確認例, ... ],
    "reason": "なぜこの約束が対象かを一文で" }} ],
  "impact": "ほかの約束への影響を一文で (無ければ「ほかの約束は変わりません」)",
  "question": "聞きたいことがあれば。無ければ空文字" }}"#,
            b.request,
            b.api_note,
            serde_json::to_string_pretty(&b.promises).unwrap_or_default()
        )
    }

    fn parse(&self, text: &str) -> Result<PlanDraft> {
        parse_json(text)
    }
}

// ================= 改修係 =================

pub struct Builder;

#[derive(Serialize)]
pub struct BuilderBrief {
    pub request: String,
    /// 満たすべき約束 (文と確認例)
    pub targets: Vec<Value>,
    /// 守り続ける約束 (文だけ。確認例は渡さない)
    pub keep: Vec<String>,
    /// 直しのときだけ: 通らなかった確認例
    pub failures: Option<String>,
    #[serde(skip)]
    pub workdir: PathBuf,
}

impl Agent for Builder {
    const CARD: Card = Card {
        role: "builder",
        name: "改修係",
        ai: true,
        job: "認められた計画に沿って、作業フォルダのコードを直す",
        sees: &["作業フォルダのコード", "認められた計画", "守り続ける約束の文"],
        hidden: &["約束の正本と確認例の保存先", "確定版のアプリ", "変えてよい範囲", "ほかの変更の記録"],
        returns: "直した内容の短い説明 (合否は返さない)",
        tools: "Read,Edit,Write,Glob,Grep",
    };
    type Brief = BuilderBrief;
    type Report = String;

    fn system(&self) -> String {
        "あなたは「改修係」です。この作業フォルダにある業務アプリのコードを、承認された計画どおりに直します。\n守ること:\n- 直すのはこの作業フォルダの中のファイルだけ。\n- 変更は最小にする。計画に無い決まりを足したり、今ある決まりを外したり緩めたりしない。\n- API の宛先と項目名は変えない。計画が新しい項目を求めているときだけ足す。\n- 画面に出るルールの説明があれば、変えた内容に合わせて直す。\n- テストは書かない。合否は別の係が確認例を実行して決める。\n- 終わったら、何をどう直したかだけを、非エンジニアに分かる日本語 3 文以内で答える。ファイル名・記号・飾り・絵文字・要約の行は書かない。計画に無いことへの感想や提案も書かない。".into()
    }

    fn prompt(&self, b: &BuilderBrief) -> String {
        let targets = b.targets.iter().map(|t| format!("- {} ({}) {}\n  確認例:\n{}", t["id"].as_str().unwrap_or(""), t["action"].as_str().unwrap_or(""), t["statement"].as_str().unwrap_or(""), t["cases"].as_array().map(|c| c.iter().map(|k| format!("    {k}")).collect::<Vec<_>>().join("\n")).unwrap_or_default())).collect::<Vec<_>>().join("\n");
        let keep = b.keep.iter().map(|k| format!("- {k}")).collect::<Vec<_>>().join("\n");
        let mut s = format!("依頼: 「{}」\n\n承認された計画 (この約束を満たすようにコードを直す):\n{targets}\n\n変えてはいけない約束 (今のまま守り続ける):\n{keep}\n\nまずコードを読み、必要な所だけ直してください。", b.request);
        if let Some(f) = &b.failures {
            s.push_str(&format!("\n\n前回の改修のあと、次の確認例が通りませんでした。原因を直してください (確認例のほうは正しい前提です):\n{f}"));
        }
        s
    }

    fn parse(&self, text: &str) -> Result<String> {
        Ok(plain_text(text))
    }

    fn workdir(&self, b: &BuilderBrief) -> Option<PathBuf> {
        Some(b.workdir.clone())
    }
}

// ================= 説明係 =================

pub struct Explainer;

#[derive(Serialize)]
pub struct ExplainerBrief {
    /// 不合格になった約束の文と、実際の結果
    pub failures: Vec<Value>,
}

impl Agent for Explainer {
    const CARD: Card = Card {
        role: "explainer",
        name: "説明係",
        ai: true,
        job: "検証で落ちたときに、何が起きたかを現場の言葉で説明する",
        sees: &["不合格になった約束の文", "確認例の実際の結果"],
        hidden: &["アプリのコード", "依頼の文", "合否を変える手段"],
        returns: "説明の文 (合否には影響しない)",
        tools: "",
    };
    type Brief = ExplainerBrief;
    type Report = String;

    fn system(&self) -> String {
        "あなたは「説明係」です。業務アプリの検証で通らなかった約束について、現場の担当者に何が起きたかを説明します。\n守ること:\n- 渡された結果に書いてあることだけを言う。原因の推測や直し方は書かない。\n- 業務の言葉で、2 文以内。応答の番号や項目名は使わない。記号や絵文字は書かない。".into()
    }

    fn prompt(&self, b: &ExplainerBrief) -> String {
        format!("次の約束が、改修後のアプリで守られていませんでした。何が起きたかを説明してください。\n{}", serde_json::to_string_pretty(&b.failures).unwrap_or_default())
    }

    fn parse(&self, text: &str) -> Result<String> {
        Ok(plain_text(text))
    }
}

// ================= 提案係 =================

pub struct Strategist;

#[derive(Serialize)]
pub struct StrategistBrief {
    /// 文書のうち、目的とルールの節 (誰が変えてよいかの節は渡さない)
    pub doc_text: String,
    /// 業務アプリが出した数字と内訳。計算はアプリがしたもので、AI は読むだけ
    pub metrics: Value,
    pub promises: Vec<Value>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Opportunity {
    #[serde(default)]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub evidence: String,
    pub request: String,
    pub metric: String,
    pub target: f64,
    #[serde(default)]
    pub why: String,
    /// 30 日あたりの売上の見込み (円)。計算の前提は revenue_basis に書く
    #[serde(default)]
    pub revenue: f64,
    #[serde(default, rename = "revenueBasis")]
    pub revenue_basis: String,
    /// 作る量の目安: 小 / 中 / 大
    #[serde(default)]
    pub effort: String,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Proposal {
    #[serde(default)]
    pub reading: String,
    #[serde(default)]
    pub opportunities: Vec<Opportunity>,
}

impl Agent for Strategist {
    const CARD: Card = Card {
        role: "strategist",
        name: "提案係",
        ai: true,
        job: "業務アプリの数字を読み、目的の数字を伸ばす新しい機能を、根拠と目標つきで提案する",
        sees: &["文書の目的とルール", "業務アプリが計算した数字と内訳", "約束の文"],
        hidden: &["誰が変えてよいかの範囲", "アプリのコード", "効いたかどうかの判定"],
        returns: "提案 (根拠の数字・依頼の文・伸ばす数字・目標値)",
        tools: "",
    };
    type Brief = StrategistBrief;
    type Report = Proposal;

    fn system(&self) -> String {
        "あなたは「提案係」です。現場に入り込んだ開発担当 (FDE) の戦略の役として、業務アプリの数字を読み、会社の目的の数字を伸ばす新しい機能を提案します。コードは書きません。\n守ること:\n- 根拠は渡された数字と内訳だけ。内訳の行の名前と値をそのまま引用する。差が小さい内訳や件数の少ない行は根拠にしない。\n- 提案は、今ある約束 (運用ルール) を変えずに足せる機能に限る。ルールを緩める提案はしない。\n- 依頼の文は、開発チームがそのまま作れるくらい具体的に書く (いつ、何に対して、何が起きるか。API の項目名が分かるならそれも)。\n- 目標値は、内訳の数字から説明できる控えめな値にする。効いたかどうかは別の仕組みが実データで判定するので、盛らない。\n- 提案は 2〜3 個。売上の見込みが大きい順に並べる。funnel で alert が付いた段 (機会の取りこぼし) があれば、まずそこを見る。\n- 売上の見込みは、渡された数字だけを使った掛け算で出し、式を revenueBasis にそのまま書く。数字に無い前提を置いたら、その前提も書く。\n- 伸ばす数字 (metric) は、できるだけ売上に近い数字 (金額) を選ぶ。\n- 文書に無い項目や ID を前提にしない。\n- per が period の数字 (金額の合計など) の目標値は、30 日あたりの値で書く。\n- 選択肢の名前 (不成立の理由など) を条件に使う機能は、依頼の文にその名前を「」つきで書く。\n- 返すのは JSON 1 個だけ。前置きや説明を書かない。".into()
    }

    fn prompt(&self, b: &StrategistBrief) -> String {
        format!(
            r#"--- 文書 ---
{}

--- 業務アプリが出した数字 (sample は決着した件数) ---
{}

--- 今の約束 ---
{}

返す JSON の形:
{{ "reading": "数字から読み取れることを、非エンジニアに分かる 2 文以内で",
  "opportunities": [ {{
    "title": "機能の短い名前",
    "evidence": "根拠にした数字 (内訳の行の名前と値をそのまま)",
    "request": "開発チームへの依頼の文",
    "metric": "伸ばす数字の key (上の metrics の key のどれか)",
    "target": 数字,   // その数字の目標値 (単位は metrics と同じ)
    "why": "なぜその目標値かを一文で",
    "revenue": 数字,   // 30 日あたりの売上の見込み (円)
    "revenueBasis": "見込みの計算式 (例: 対象 19 件 × 再商談になる割合 40% × 平均金額 250 万円 × 受注率 31.6%)",
    "effort": "小" | "中" | "大"   // 作る量の目安
  }} ] }}"#,
            b.doc_text,
            serde_json::to_string_pretty(&b.metrics).unwrap_or_default(),
            serde_json::to_string_pretty(&b.promises).unwrap_or_default()
        )
    }

    fn parse(&self, text: &str) -> Result<Proposal> {
        parse_json(text)
    }
}

/// AI ではない係の名札。同じ表に並べて、誰が何を決めるかを見えるようにする
pub fn cards() -> Value {
    json!([
        Reader::CARD,
        Planner::CARD,
        Builder::CARD,
        Explainer::CARD,
        Strategist::CARD,
        Card { role: "measurer", name: "計測係", ai: false, job: "確定のあとの実データで、効果の約束が当たったかを判定する", sees: &["業務アプリが計算した数字", "効果の約束 (基準と目標)"], hidden: &["AI の説明", "提案の文"], returns: "効いた / 目標に届かず / 効かなかった / まだ分からない", tools: "" },
        Card { role: "checker", name: "照合係", ai: false, job: "約束の根拠の一文が、本当に文書にあるかを文字で照合する", sees: &["約束の候補", "開発担当の文書"], hidden: &[], returns: "登録できる / できない", tools: "" },
        Card { role: "gatekeeper", name: "関所", ai: false, job: "その変更を現場で確定できるかを、約束ごとの範囲と照らして決める。進み方の規則も守る", sees: &["計画の対象と数値", "約束ごとの変えてよい範囲", "操作した人の役割"], hidden: &["依頼の文の言い回し"], returns: "進めてよい / 管理者の判断が要る", tools: "" },
        Card { role: "verifier", name: "実行係", ai: false, job: "確認例を検証用のアプリで実行し、合否と実際の結果を返す", sees: &["確認例", "検証用のアプリ"], hidden: &["依頼の文", "AI の説明"], returns: "約束ごとの合否", tools: "" },
        Card { role: "librarian", name: "記録係", ai: false, job: "約束・変更・承認・実行結果を PostgreSQL に残し、ファイルにも書き出す", sees: &["すべての記録"], hidden: &[], returns: "監査の記録", tools: "" },
    ])
}
