//! 工場の今の動き。係が何をしているかを、起きた順に短く覚えておく (メモリの中だけ。正式な記録は記録係が DB に残す)

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Clone, Serialize)]
pub struct Act {
    pub id: u64,
    /// UNIX ミリ秒
    pub t: u64,
    pub pid: String,
    pub role: String,
    /// start / think / tool / check / step / done / fail
    pub kind: String,
    pub text: String,
}

static LOG: Mutex<VecDeque<Act>> = Mutex::new(VecDeque::new());
static SEQ: AtomicU64 = AtomicU64::new(1);

tokio::task_local! {
    /// 今この処理が、どのプロジェクトのどの係として動いているか
    pub static CTX: (String, String);
}

pub fn note(pid: &str, role: &str, kind: &str, text: &str) {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let mut log = LOG.lock().unwrap();
    log.push_back(Act { id: SEQ.fetch_add(1, Ordering::Relaxed), t, pid: pid.into(), role: role.into(), kind: kind.into(), text: tr(text).chars().take(200).collect() });
    while log.len() > 600 {
        log.pop_front();
    }
}

/// 係として動いている処理の中から呼ぶ (どの係かは CTX から分かる)
pub fn here(kind: &str, text: &str) {
    let _ = CTX.try_with(|(pid, role)| note(pid, role, kind, text));
}

pub fn recent(pid: &str, n: usize) -> Vec<Act> {
    let log = LOG.lock().unwrap();
    let mut out: Vec<Act> = log.iter().rev().filter(|a| a.pid == pid).take(n).cloned().collect();
    out.reverse();
    out
}

/// 今動いている係 (始めたまま、まだ終わっていない係)
pub fn working(pid: &str) -> Vec<String> {
    let log = LOG.lock().unwrap();
    let mut last: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for a in log.iter().filter(|a| a.pid == pid && a.role != "orchestrator") {
        last.insert(&a.role, &a.kind);
    }
    last.into_iter().filter(|(_, k)| !matches!(*k, "done" | "fail")).map(|(r, _)| r.to_string()).collect()
}

// ================= 英語の表示 (PF_LANG=en のときだけ) =================

pub fn en() -> bool {
    static EN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *EN.get_or_init(|| std::env::var("PF_LANG").map(|v| v == "en").unwrap_or(false))
}

/// 型 ({} の入った文) に当てはめて、{} の中身を取り出す
fn fit<'a>(pat: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let parts: Vec<&str> = pat.split("{}").collect();
    let mut rest = text.strip_prefix(parts[0])?;
    let mut caps = Vec::new();
    for (i, lit) in parts.iter().enumerate().skip(1) {
        if i == parts.len() - 1 {
            caps.push(rest.strip_suffix(lit)?);
            rest = "";
        } else {
            let at = rest.find(lit)?;
            caps.push(&rest[..at]);
            rest = &rest[at + lit.len()..];
        }
    }
    (parts.len() > 1 || rest.is_empty()).then_some(caps)
}

const EN_TABLE: &[(&str, &str)] = &[
    ("仕事を受け取りました ({})", "Received the brief"),
    ("{} を返しました ({} 秒)", "Done in {1}s"),
    ("失敗しました: {}", "Failed: {0}"),
    ("渡された情報を読んで、考えています", "Reading the brief, thinking"),
    ("道具の結果を見て、続きを考えています", "Reviewing tool results, thinking"),
    ("作業フォルダのファイルの一覧を見ています", "list files"),
    ("読んでいます: {}", "read {0}"),
    ("書いています: {}", "write {0}"),
    ("書き換えています: {}", "write {0}"),
    ("一部を直しています: {}", "edit {0}"),
    ("担当ではないファイルは書けません: {}", "Blocked: {0} is outside this agent's files"),
    ("{} {}: 確認例 {} 個を実行。すべて合格", "{0} {1}: ran {2} test cases, all passed"),
    ("{} {}: 確認例 {} 個を実行。不合格あり", "{0} {1}: ran {2} test cases, FAILED"),
    ("{}検証用のアプリを起動して、約束 {} 個・確認例 {} 個を実行します", "Starting a sandboxed test app: {1} promises, {2} test cases"),
    ("約束 {} 個のうち {} 個が合格", "{1} of {0} promises passed"),
    ("計画を、約束ごとの「現場で変えてよい範囲」と照らしています", "Checking the plan against each promise's allowed scope"),
    ("範囲の中です。現場の判断で進められます", "In scope. The team can proceed"),
    ("範囲の外です。管理者に回します: {}", "Out of scope. Sent to an admin"),
    ("業務アプリの実データから、この期間の数字を読んでいます", "Reading this period's numbers from the app's own data"),
    ("{}: 基準 {} → 実測 {} (目標 {})。判定「{}」", "{0}: baseline {1}, measured {2} (target {3}). Verdict: {4}"),
    ("業務アプリの今の設定を、控えと比べています", "Comparing the app's current config with the snapshot"),
    ("設定の値 {} 個を確かめました。控えとの差はありません", "Checked {0} config values. No drift"),
    ("設定の変更を {} 件見つけました。頼っているコードと約束を示します", "Found {0} config changes. Showing dependent code and promises"),
    ("{} を第 {} 版として記録しました (約束・証跡・git)", "Recorded {0} as version {1} (promises, evidence, git)"),
    ("差分に、外部への通信・コマンドの実行・削除が足されていないかを調べています", "Scanning the diff for new network calls, command execution or deletions"),
    ("危ない型は見つかりませんでした。検証に進めます", "Nothing dangerous found. On to verification"),
    ("止めます: {}", "Blocked: {0}"),
    ("読み込み係が文書から約束を取り出しています", "The Reader is extracting promises from the document"),
    ("実行係が確認例を今のアプリで実行しています", "The Verifier is running the test cases on the live app"),
    ("架空の顧客が {} 日分動いています", "Simulating {0} days of customer activity"),
    ("アーキテクトがコードを読み、仕事を担当に分けています", "The Architect is reading the code and splitting the work"),
    ("{}が、それぞれの担当を同時に直しています", "Engineers are coding in parallel, each on its own files"),
    ("{}が、担当のファイルを直しています", "An engineer is coding its own files"),
    ("コードレビュアーが、係の書いた差分を読んでいます", "The Reviewer is reading the diff"),
    ("デバッガーがコードを直しています", "The Debugger is fixing the code"),
    ("デバッガーが、検証で通らなかった所を直しています", "The Debugger is fixing what failed verification"),
    ("デバッガーが、コードレビュアーの指摘を直しています", "The Debugger is fixing the Reviewer's findings"),
    ("実行係がすべての確認例を実行しています", "The Verifier is running every test case"),
    ("説明係が結果を言葉にしています", "The Explainer is writing up the result"),
    ("仕事を分けられなかったので、デバッガーがまとめて直します ({})", "Could not split the work. The Debugger takes it all"),
    ("アーキテクトが仕事を分け、係が直し、実行係が検証しています", "Architect splits, engineers build, Verifier tests"),
    ("デバッガーが直し、実行係が検証し直しています", "Debugger fixes, Verifier re-tests"),
    ("不具合を混ぜた状態で検証しています", "Verifying with an injected fault"),
    ("提案係が数字を読んでいます", "The Strategist is reading the numbers"),
    ("文書を読み込んでいます", "Reading the document"),
    ("最後の検証をして確定しています", "Final verification, then release"),
    ("架空の顧客を動かして、日を進めています", "Simulating customers, advancing the clock"),
    ("AI が計画を作り、直して、確かめています", "AI plans, builds and verifies"),
    // 業務アプリの数字の名前
    ("受注率", "Win rate"),
    ("受注額", "Won revenue"),
    ("4 日以上連絡していない見積", "Quotes with no contact for 4+ days"),
    ("休眠商談から生まれた再商談の金額", "Pipeline revived from dormant deals"),
    ("再商談からの受注額", "Revenue won from revived deals"),
    ("休眠商談 (再アプローチなし)", "Dormant deals (never re-approached)"),
    ("リード", "Leads"),
    ("商談化 (SQL)", "Qualified (SQL)"),
    ("見積を出した商談", "Quoted deals"),
    ("成立 (受注)", "Won"),
    ("休眠 (不成立のまま、再アプローチなし)", "Dormant (lost, never re-approached)"),
    ("取りこぼし 約 {} 万円", "Leak: about {0} x JPY 10K"),
    ("最後に連絡してから決着までの日数ごとの受注率", "Win rate by days since last contact"),
    ("金額ごとの受注率", "Win rate by deal size"),
    ("3 日以内", "Within 3 days"),
    ("4 日以上", "4+ days"),
    ("効いた", "Worked"),
    ("目標に届かず", "Below target"),
    ("効かなかった", "No effect"),
    ("まだ分からない", "Too early to tell"),
];

/// 英語の表示のときだけ、決まった型の文を英語にする。型に無い文はそのまま返す
pub fn tr(text: &str) -> String {
    if !en() {
        return text.to_string();
    }
    for (pat, out) in EN_TABLE {
        if let Some(caps) = fit(pat, text) {
            let mut s = out.to_string();
            for (i, c) in caps.iter().enumerate() {
                s = s.replace(&format!("{{{i}}}"), &tr(c));
            }
            return s;
        }
    }
    text.to_string()
}

/// JSON の中の label・name・alert を英語にする (業務アプリの数字用)
pub fn tr_labels(v: &mut serde_json::Value) {
    if !en() {
        return;
    }
    match v {
        serde_json::Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if matches!(k.as_str(), "label" | "name" | "alert") {
                    if let Some(t) = x.as_str() {
                        *x = serde_json::Value::String(tr(t));
                    }
                } else {
                    tr_labels(x);
                }
            }
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(tr_labels),
        _ => {}
    }
}
