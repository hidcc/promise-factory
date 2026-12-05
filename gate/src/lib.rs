//! 変更依頼の進み方 (ライフサイクル)。
//! proofs/PromiseFactory/Lifecycle.lean と同じ定義。本体は native で、Workers は WASM で、同じこのコードを使う。Lean 側で安全性を証明し、
//! ここのテストは Lean が書き出した遷移表 (proofs/transitions.json) との全件一致を確かめる。

use serde::{Deserialize, Serialize};

pub const MAX_REPAIRS: u8 = 2;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Planning,
    NeedsInfo,
    AwaitingPlan,
    Escalated,
    Building,
    Passed,
    Failed,
    Confirmed,
    Discarded,
    Errored,
}

impl Status {
    /// 画面に出す名前
    pub fn label(self) -> &'static str {
        match self {
            Status::Planning => "計画を作成中",
            Status::NeedsInfo => "確認が必要",
            Status::AwaitingPlan => "計画の確認待ち",
            Status::Escalated => "管理者の判断待ち",
            Status::Building => "改修中",
            Status::Passed => "検証に合格",
            Status::Failed => "検証で不合格",
            Status::Confirmed => "確定済み",
            Status::Discarded => "取り下げ",
            Status::Errored => "失敗",
        }
    }
    /// まだ終わっていない (次の依頼を出せない) 状態か
    pub fn in_progress(self) -> bool {
        matches!(self, Status::Planning | Status::AwaitingPlan | Status::Escalated | Status::Building | Status::Passed | Status::Failed)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Life {
    pub status: Status,
    pub repairs: u8,
    pub admin_approved: bool,
    pub last_verify_pass: bool,
}

impl Life {
    pub fn initial() -> Life {
        Life { status: Status::Planning, repairs: 0, admin_approved: false, last_verify_pass: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// 計画ができた (変える約束があるか, 現場で確定できる範囲か)
    PlanReady(bool, bool),
    ApprovePlan,
    AdminApprove,
    AdminReject,
    /// 検証が終わった (全部合格か)
    Verified(bool),
    Repair,
    InjectFault,
    /// 確定を押した (直前の検証が全部合格か)
    Confirm(bool),
    Discard,
    Error,
}

impl Event {
    pub fn kind(self) -> &'static str {
        match self {
            Event::PlanReady(..) => "planReady",
            Event::ApprovePlan => "approvePlan",
            Event::AdminApprove => "adminApprove",
            Event::AdminReject => "adminReject",
            Event::Verified(_) => "verified",
            Event::Repair => "repair",
            Event::InjectFault => "injectFault",
            Event::Confirm(_) => "confirm",
            Event::Discard => "discard",
            Event::Error => "error",
        }
    }
}

/// 次の状態。進めない組み合わせは None
pub fn step(s: Life, e: Event) -> Option<Life> {
    use Status::*;
    match (e, s.status) {
        (Event::PlanReady(false, _), Planning) => Some(Life { status: NeedsInfo, ..s }),
        (Event::PlanReady(true, true), Planning) => Some(Life { status: AwaitingPlan, ..s }),
        (Event::PlanReady(true, false), Planning) => Some(Life { status: Escalated, ..s }),
        (Event::ApprovePlan, AwaitingPlan) => Some(Life { status: Building, ..s }),
        (Event::AdminApprove, Escalated) => Some(Life { status: Building, admin_approved: true, ..s }),
        (Event::AdminReject, Escalated) => Some(Life { status: Discarded, ..s }),
        (Event::Verified(p), Building) => Some(Life { status: if p { Passed } else { Failed }, last_verify_pass: p, ..s }),
        (Event::Repair, Failed) if s.repairs < MAX_REPAIRS => Some(Life { status: Building, repairs: s.repairs + 1, last_verify_pass: false, ..s }),
        (Event::InjectFault, Passed) => Some(Life { status: Building, last_verify_pass: false, ..s }),
        (Event::Confirm(true), Passed) => Some(Life { status: Confirmed, last_verify_pass: true, ..s }),
        (Event::Confirm(false), Passed) => Some(Life { status: Failed, last_verify_pass: false, ..s }),
        (Event::Discard, NeedsInfo | AwaitingPlan | Escalated | Passed | Failed | Errored) => Some(Life { status: Discarded, ..s }),
        (Event::Error, Planning | Building) => Some(Life { status: Errored, last_verify_pass: false, ..s }),
        _ => None,
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Admin,
    Employee,
    System,
}

/// その役割がその出来事を起こしてよいか。合否や範囲の判定は人が起こせない
pub fn may(role: Role, e: Event) -> bool {
    match e {
        Event::PlanReady(..) | Event::Verified(_) | Event::Error => role == Role::System,
        Event::AdminApprove | Event::AdminReject => role == Role::Admin,
        Event::ApprovePlan | Event::Repair | Event::InjectFault | Event::Confirm(_) | Event::Discard => role != Role::System,
    }
}

/// 現場で変えてよいかの判定 (数値の幅つき)。proofs/PromiseFactory/Gate.lean の gateChange と同じ
pub fn gate_change(field_may_change: bool, range: Option<(u64, u64)>, value: Option<u64>) -> bool {
    if !field_may_change {
        return false;
    }
    match range {
        None => true,
        Some((lo, hi)) => matches!(value, Some(n) if lo <= n && n <= hi),
    }
}

// ================= WASM の口 =================
// 数だけでやりとりする。状態と出来事の番号は下の並び順。

pub const STATUSES: [Status; 10] = [Status::Planning, Status::NeedsInfo, Status::AwaitingPlan, Status::Escalated, Status::Building, Status::Passed, Status::Failed, Status::Confirmed, Status::Discarded, Status::Errored];
pub const KINDS: [&str; 10] = ["planReady", "approvePlan", "adminApprove", "adminReject", "verified", "repair", "injectFault", "confirm", "discard", "error"];
pub const ROLES: [Role; 3] = [Role::Admin, Role::Employee, Role::System];

fn event_from(kind: u32, a: u32, b: u32) -> Option<Event> {
    Some(match kind {
        0 => Event::PlanReady(a != 0, b != 0),
        1 => Event::ApprovePlan,
        2 => Event::AdminApprove,
        3 => Event::AdminReject,
        4 => Event::Verified(a != 0),
        5 => Event::Repair,
        6 => Event::InjectFault,
        7 => Event::Confirm(a != 0),
        8 => Event::Discard,
        9 => Event::Error,
        _ => return None,
    })
}

/// 次の状態を 1 つの数で返す: status | repairs << 8 | adminApproved << 16 | lastVerifyPass << 17。進めないときは -1
#[no_mangle]
pub extern "C" fn pf_step(status: u32, repairs: u32, admin_approved: u32, last_verify_pass: u32, kind: u32, a: u32, b: u32) -> i32 {
    let (Some(&st), Some(e)) = (STATUSES.get(status as usize), event_from(kind, a, b)) else { return -1 };
    if repairs > 255 {
        return -1;
    }
    let s = Life { status: st, repairs: repairs as u8, admin_approved: admin_approved != 0, last_verify_pass: last_verify_pass != 0 };
    match step(s, e) {
        Some(n) => (STATUSES.iter().position(|x| *x == n.status).unwrap() as i32) | (n.repairs as i32) << 8 | (n.admin_approved as i32) << 16 | (n.last_verify_pass as i32) << 17,
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn pf_may(role: u32, kind: u32, a: u32, b: u32) -> u32 {
    match (ROLES.get(role as usize), event_from(kind, a, b)) {
        (Some(&r), Some(e)) => may(r, e) as u32,
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn pf_gate_change(field_may_change: u32, has_range: u32, lo: u64, hi: u64, has_value: u32, value: u64) -> u32 {
    gate_change(field_may_change != 0, (has_range != 0).then_some((lo, hi)), (has_value != 0).then_some(value)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn event_of(v: &Value) -> Event {
        let a = v["a"].as_bool().unwrap_or(false);
        let b = v["b"].as_bool().unwrap_or(false);
        match v["kind"].as_str().unwrap() {
            "planReady" => Event::PlanReady(a, b),
            "approvePlan" => Event::ApprovePlan,
            "adminApprove" => Event::AdminApprove,
            "adminReject" => Event::AdminReject,
            "verified" => Event::Verified(a),
            "repair" => Event::Repair,
            "injectFault" => Event::InjectFault,
            "confirm" => Event::Confirm(a),
            "discard" => Event::Discard,
            "error" => Event::Error,
            k => panic!("知らない出来事: {k}"),
        }
    }

    /// Lean が書き出した表と、この実装が全件一致すること
    #[test]
    fn matches_lean_table() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../proofs/transitions.json");
        let text = std::fs::read_to_string(path).expect("proofs/transitions.json がありません。proofs で lake exe export を実行してください");
        let t: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(t["maxRepairs"].as_u64().unwrap() as u8, MAX_REPAIRS);

        let rows = t["transitions"].as_array().unwrap();
        assert_eq!(rows.len(), 10 * 4 * 2 * 2 * 15, "遷移表が網羅されていません: {}", rows.len());
        for row in rows {
            let from: Life = serde_json::from_value(row["from"].clone()).unwrap();
            let want: Option<Life> = serde_json::from_value(row["to"].clone()).unwrap();
            assert_eq!(step(from, event_of(&row["event"])), want, "遷移が Lean と違います: {row}");
        }

        let perms = t["permissions"].as_array().unwrap();
        assert_eq!(perms.len(), 30);
        for p in perms {
            let role: Role = serde_json::from_value(p["role"].clone()).unwrap();
            let e = event_of(&serde_json::json!({ "kind": p["event"], "a": true, "b": true }));
            assert_eq!(may(role, e), p["allowed"].as_bool().unwrap(), "権限が Lean と違います: {p}");
        }

        let gates = t["gate"].as_array().unwrap();
        assert_eq!(gates.len(), 2 * 2 * 7);
        for g in gates {
            let range = g["range"].as_array().map(|r| (r[0].as_u64().unwrap(), r[1].as_u64().unwrap()));
            let got = gate_change(g["fieldMayChange"].as_bool().unwrap(), range, g["value"].as_u64());
            assert_eq!(got, g["allowed"].as_bool().unwrap(), "範囲の判定が Lean と違います: {g}");
        }
    }

    /// Lean が無くても確かめられる最低限 (Lean で証明している性質のうち 2 つ)
    #[test]
    fn confirm_only_from_passed_with_pass() {
        use Status::*;
        let all = [Planning, NeedsInfo, AwaitingPlan, Escalated, Building, Passed, Failed, Confirmed, Discarded, Errored];
        let events = [Event::PlanReady(false, false), Event::PlanReady(true, false), Event::PlanReady(true, true), Event::ApprovePlan, Event::AdminApprove, Event::AdminReject, Event::Verified(true), Event::Verified(false), Event::Repair, Event::InjectFault, Event::Confirm(true), Event::Confirm(false), Event::Discard, Event::Error];
        for status in all {
            for repairs in 0..=3 {
                for e in events {
                    let s = Life { status, repairs, admin_approved: false, last_verify_pass: false };
                    if let Some(n) = step(s, e) {
                        if n.status == Confirmed {
                            assert!(status == Passed && e == Event::Confirm(true));
                        }
                        if status == Escalated && n.status == Building {
                            assert!(e == Event::AdminApprove && !may(Role::Employee, e));
                        }
                        assert!(n.repairs <= MAX_REPAIRS || repairs > MAX_REPAIRS);
                    }
                }
            }
        }
    }
}
