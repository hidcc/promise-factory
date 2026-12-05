//! コードレビュアー: 係が書いた差分を読み、動かす前に見つけられる問題を指摘する

#[allow(unused_imports)]
use super::*;

pub struct Reviewer;

#[derive(Serialize)]
pub struct ReviewerBrief {
    pub request: String,
    pub contract: String,
    pub targets: Vec<String>,
    pub keep: Vec<String>,
    pub diff: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct Review {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub issues: Vec<String>,
}

impl Agent for Reviewer {
    const CARD: Card = Card {
        role: "reviewer",
        name: "コードレビュアー",
        ai: true,
        job: "係が書いた差分を読み、取り決めの食い違い・計画に無い変更・守り続ける約束を壊す変更を指摘する",
        sees: &["確定版との差分", "認められた計画", "係のあいだの取り決め", "守り続ける約束の文"],
        hidden: &["書き換える手段", "合否を決める手段", "確認例の実行結果"],
        returns: "問題なし / 指摘 (直すのはデバッガー、合否は実行係)",
        tools: "",
    };
    type Brief = ReviewerBrief;
    type Report = Review;

    fn system(&self) -> String {
        "あなたは「コードレビュアー」です。複数の担当が同時に書いたコードの差分を読み、動かす前に見つけられる問題だけを指摘します。\n見ること:\n- 担当のあいだの食い違い (列の名前、API の項目名、型)。\n- 計画に無い決まりの追加、今ある決まりの削除や緩和。\n- 守り続ける約束を壊しそうな変更。\n- 明らかな誤り (文法、未定義の名前、SQL の誤り)。\n守ること:\n- 好みや書き方の指摘はしない。確かな問題だけを、多くても 4 件。\n- 問題が無ければ ok を true にして issues を空にする。\n- 返事は JSON だけ: {\"ok\": true|false, \"issues\": [\"どのファイルの何が、なぜ問題で、どう直すか\"]}".into()
    }

    fn prompt(&self, b: &ReviewerBrief) -> String {
        format!("依頼: 「{}」\n\n計画が満たす約束:\n{}\n\n変えてはいけない約束:\n{}\n\n係のあいだの取り決め:\n{}\n\n確定版との差分:\n{}", b.request, b.targets.join("\n"), b.keep.join("\n"), b.contract, b.diff)
    }

    fn parse(&self, text: &str) -> Result<Review> {
        let mut r: Review = parse_json(text)?;
        r.ok = r.issues.is_empty();
        Ok(r)
    }
}
