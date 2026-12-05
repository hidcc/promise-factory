//! 読み込み係: 開発担当の文書から、約束と確認例の候補を取り出す

#[allow(unused_imports)]
use super::*;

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
