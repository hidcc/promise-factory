//! アーキテクト: コードを読み、変更をデータ・API・画面の担当に分ける (自分では書かない)

#[allow(unused_imports)]
use super::*;

pub struct Architect;

#[derive(Serialize)]
pub struct ArchitectBrief {
    pub request: String,
    pub targets: Vec<Value>,
    pub keep: Vec<String>,
    #[serde(skip)]
    pub workdir: PathBuf,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Task {
    /// data / api / ui
    pub owner: String,
    pub files: Vec<String>,
    pub instruction: String,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Design {
    /// 係のあいだの取り決め (列の名前・API の項目など)
    pub contract: String,
    pub tasks: Vec<Task>,
}

impl Agent for Architect {
    const CARD: Card = Card {
        role: "architect",
        name: "アーキテクト",
        ai: true,
        job: "コードを読み、変更をデータ・API・画面の担当に分け、係のあいだの取り決めを決める (自分では書かない)",
        sees: &["作業フォルダのコード (読むだけ)", "認められた計画", "守り続ける約束の文"],
        hidden: &["書き換える手段", "約束の正本", "変えてよい範囲"],
        returns: "担当ごとの仕事 (書いてよいファイルつき) と取り決め",
        tools: "Read,Glob,Grep",
    };
    type Brief = ArchitectBrief;
    type Report = Design;

    fn system(&self) -> String {
        "あなたは「アーキテクト」です。業務アプリのコードを読み、承認された計画を実装するための仕事を、3 つの担当に分けます。自分ではコードを書きません。\n担当:\n- data: データの形 (schema.sql、db、seed など、表・列・初期データ)\n- api: サーバーの処理 (API の受け口と業務の決まり)\n- ui: 画面 (dist の下の HTML・CSS・小さな JS。まとめて固められた大きな JS は直さず、小さなファイルを足す)\n守ること:\n- 必要な担当だけに仕事を出す。要らない担当には出さない。画面は、計画が画面の変化を求めるときだけ。\n- 1 つのファイルは 1 つの担当だけに渡す。担当は files に並べたファイルしか書けない (新しく作るファイルも files に入れる)。\n- 担当は同時に動き、互いの作業を見られない。だから contract に、列の名前と型・API の宛先と項目名・画面が呼ぶ口を、食い違いが起きないよう具体的に書く。\n- instruction は、その担当だけが読んで作業できるように書く。変更は最小にし、計画に無い決まりを足さない。API の宛先と項目名は、計画が求めるとき以外は変えない。\n- 返事は JSON だけ: {\"contract\": \"...\", \"tasks\": [{\"owner\": \"data|api|ui\", \"files\": [\"相対パス\"], \"instruction\": \"...\"}]}".into()
    }

    fn prompt(&self, b: &ArchitectBrief) -> String {
        let targets = b.targets.iter().map(|t| format!("- {} ({}) {}\n  確認例:\n{}", t["id"].as_str().unwrap_or(""), t["action"].as_str().unwrap_or(""), t["statement"].as_str().unwrap_or(""), t["cases"].as_array().map(|c| c.iter().map(|k| format!("    {k}")).collect::<Vec<_>>().join("\n")).unwrap_or_default())).collect::<Vec<_>>().join("\n");
        let keep = b.keep.iter().map(|k| format!("- {k}")).collect::<Vec<_>>().join("\n");
        format!("依頼: 「{}」\n\n承認された計画:\n{targets}\n\n変えてはいけない約束:\n{keep}\n\nまずファイルの一覧を見て、関係するコードを読み、仕事を分けてください。", b.request)
    }

    fn parse(&self, text: &str) -> Result<Design> {
        let mut d: Design = parse_json(text)?;
        d.tasks.retain(|t| matches!(t.owner.as_str(), "data" | "api" | "ui") && !t.files.is_empty());
        if d.tasks.is_empty() {
            bail!("仕事が 1 つもありません");
        }
        Ok(d)
    }

    fn workdir(&self, b: &ArchitectBrief) -> Option<PathBuf> {
        Some(b.workdir.clone())
    }
    fn writable(&self, _b: &ArchitectBrief) -> Option<Vec<String>> {
        Some(vec![])
    }
}
