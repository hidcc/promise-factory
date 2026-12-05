//! 説明係: 検証で落ちたときに、何が起きたかを現場の言葉で説明する

#[allow(unused_imports)]
use super::*;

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
