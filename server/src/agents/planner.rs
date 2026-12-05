//! 計画係: 依頼を、約束の変更の計画 (確認例つき) にする

#[allow(unused_imports)]
use super::*;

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
