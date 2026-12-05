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
    log.push_back(Act { id: SEQ.fetch_add(1, Ordering::Relaxed), t, pid: pid.into(), role: role.into(), kind: kind.into(), text: text.chars().take(200).collect() });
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

/// サーバーを起動し直したあとなど、処理が動いていないのに「動いている」と残った係を終わらせる
pub fn settle(pid: &str) {
    for role in working(pid) {
        note(pid, &role, "done", "終わりました");
    }
}
