//! デバッガー: 検証やレビューで見つかった不具合を、ファイルをまたいで直す

#[allow(unused_imports)]
use super::*;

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
        name: "デバッガー",
        ai: true,
        job: "検証やレビューで見つかった不具合を、ファイルをまたいで直す (担当に分けられない変更も受け持つ)",
        sees: &["作業フォルダのコード", "認められた計画", "守り続ける約束の文"],
        hidden: &["約束の正本と確認例の保存先", "確定版のアプリ", "変えてよい範囲", "ほかの変更の記録"],
        returns: "直した内容の短い説明 (合否は返さない)",
        tools: "Read,Edit,Write,Glob,Grep",
    };
    type Brief = BuilderBrief;
    type Report = String;

    fn system(&self) -> String {
        "あなたは「デバッガー」です。この作業フォルダにある業務アプリのコードを、承認された計画どおりに直します。\n守ること:\n- 直すのはこの作業フォルダの中のファイルだけ。\n- 変更は最小にする。計画に無い決まりを足したり、今ある決まりを外したり緩めたりしない。\n- API の宛先と項目名は変えない。計画が新しい項目を求めているときだけ足す。\n- 画面に出るルールの説明があれば、変えた内容に合わせて直す。\n- テストは書かない。合否は別の係が確認例を実行して決める。\n- 終わったら、何をどう直したかだけを、非エンジニアに分かる日本語 3 文以内で答える。ファイル名・記号・飾り・絵文字・要約の行は書かない。計画に無いことへの感想や提案も書かない。".into()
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
