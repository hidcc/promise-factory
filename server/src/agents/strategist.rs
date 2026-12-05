//! 提案係: 業務アプリの数字から、売上に効く順に次の一手を提案する

#[allow(unused_imports)]
use super::*;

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
