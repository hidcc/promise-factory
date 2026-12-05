//! DB エンジニア・バックエンドエンジニア・フロントエンドエンジニア: 自分の担当のファイルだけを、同時に直す

#[allow(unused_imports)]
use super::*;

#[derive(Serialize)]
pub struct SpecBrief {
    pub request: String,
    pub contract: String,
    pub instruction: String,
    pub files: Vec<String>,
    pub targets: Vec<Value>,
    pub keep: Vec<String>,
    #[serde(skip)]
    pub workdir: PathBuf,
}

macro_rules! specialist {
    ($ty:ident, $role:literal, $name:literal, $job:literal, $area:literal) => {
        pub struct $ty;
        impl Agent for $ty {
            const CARD: Card = Card {
                role: $role,
                name: $name,
                ai: true,
                job: $job,
                sees: &["作業フォルダのコード", "アーキテクトの指示と取り決め", "守り続ける約束の文"],
                hidden: &["担当の外のファイルを書く手段", "ほかの係の作業", "約束の正本", "変えてよい範囲"],
                returns: "直した内容の短い説明 (合否は返さない)",
                tools: "Read,Edit,Write,Glob,Grep",
            };
            type Brief = SpecBrief;
            type Report = String;
            fn system(&self) -> String {
                format!("あなたは「{}」です。業務アプリの{}だけを受け持ちます。\n守ること:\n- 書けるのは、渡された担当のファイルだけ。ほかのファイルは読めるが書けない。\n- ほかの担当 (データ・API・画面) が同時に動いている。食い違わないよう、取り決めに書かれた名前と形をそのまま使う。\n- 変更は最小にする。指示に無い決まりを足したり、今ある決まりを外したり緩めたりしない。\n- テストは書かない。合否は別の係が確認例を実行して決める。\n- 終わったら、何をどう直したかだけを、非エンジニアに分かる日本語 2 文以内で答える。ファイル名・記号・飾り・絵文字は書かない。", $name, $area)
            }
            fn prompt(&self, b: &SpecBrief) -> String {
                let targets = b.targets.iter().map(|t| format!("- {} {}", t["id"].as_str().unwrap_or(""), t["statement"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n");
                let keep = b.keep.iter().map(|k| format!("- {k}")).collect::<Vec<_>>().join("\n");
                format!("依頼: 「{}」\n\nあなたへの指示:\n{}\n\n書いてよいファイル:\n{}\n\n係のあいだの取り決め:\n{}\n\n計画が満たす約束:\n{targets}\n\n変えてはいけない約束:\n{keep}\n\nまず担当のファイルを読み、必要な所だけ直してください。", b.request, b.instruction, b.files.iter().map(|f| format!("- {f}")).collect::<Vec<_>>().join("\n"), b.contract)
            }
            fn parse(&self, text: &str) -> Result<String> {
                Ok(plain_text(text))
            }
            fn workdir(&self, b: &SpecBrief) -> Option<PathBuf> {
                Some(b.workdir.clone())
            }
            fn writable(&self, b: &SpecBrief) -> Option<Vec<String>> {
                Some(b.files.clone())
            }
        }
    };
}
specialist!(DataDev, "data", "DB エンジニア", "表・列・初期データなど、データの形だけを直す", "データの形 (表・列・初期データ)");
specialist!(ApiDev, "api", "バックエンドエンジニア", "サーバーの受け口と業務の決まりだけを直す", "サーバーの処理 (API の受け口と業務の決まり)");
specialist!(UiDev, "ui", "フロントエンドエンジニア", "画面 (HTML・CSS・小さな JS) だけを直す", "画面 (HTML・CSS・小さな JS)");
