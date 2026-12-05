//! 実行係 (Verifier)。確認例を実際に実行して合否を決める。AI は関わらない。
//! 見えるもの: 確認例と、検証用に立てたアプリの宛先だけ。

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Expect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    #[serde(default, rename = "bodyNot", skip_serializing_if = "Option::is_none")]
    pub body_not: Option<Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Step {
    pub method: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    /// だれとして操作するか (利用者の ID)。x-user ヘッダで送る
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    pub as_user: Option<String>,
    #[serde(default, rename = "saveAs", skip_serializing_if = "Option::is_none")]
    pub save_as: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<Expect>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Case {
    pub label: String,
    pub steps: Vec<Step>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StepResult {
    pub ok: bool,
    pub problems: Vec<String>,
    #[serde(rename = "actualStatus")]
    pub actual_status: Option<u16>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CaseResult {
    pub label: String,
    pub ok: bool,
    pub steps: Vec<StepResult>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PromiseResult {
    pub id: String,
    pub ok: bool,
    pub ran: usize,
    pub cases: Vec<CaseResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn j(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// 期待した内容が実際の応答に含まれるか。配列は「期待した要素をすべて含む」、空の配列は「空である」
/// 配列の中に、期待する要素に当てはまるものがあるか。要素がオブジェクトなら、書かれた項目だけを比べる (部分一致)
fn has(got: &[Value], want: &Value) -> bool {
    got.iter().any(|g| {
        let mut probs = Vec::new();
        match_partial(want, g, "", &mut probs);
        probs.is_empty()
    })
}

fn match_partial(expected: &Value, actual: &Value, at: &str, out: &mut Vec<String>) {
    match expected {
        Value::Array(want) => match actual {
            Value::Array(got) => {
                for x in want {
                    if !has(got, x) {
                        out.push(format!("{at}: {} が入っていない (実際 {})", j(x), j(actual)));
                    }
                }
                if want.is_empty() && !got.is_empty() {
                    out.push(format!("{at}: 空のはずが {}", j(actual)));
                }
            }
            _ => out.push(format!("{at}: 配列のはずが {}", j(actual))),
        },
        Value::Object(want) => {
            for (k, v) in want {
                let next = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                match_partial(v, actual.get(k).unwrap_or(&Value::Null), &next, out);
            }
        }
        _ => {
            if expected != actual {
                out.push(format!("{at}: 期待 {}、実際 {}", j(expected), j(actual)));
            }
        }
    }
}

/// 入っていてはいけない内容。配列は「どの要素も含まない」、それ以外は「等しくない」
fn match_absent(forbidden: &Value, actual: &Value, at: &str, out: &mut Vec<String>) {
    match forbidden {
        Value::Array(bad) => {
            if let Value::Array(got) = actual {
                for x in bad {
                    if has(got, x) {
                        out.push(format!("{at}: {} が入っている (入ってはいけない)", j(x)));
                    }
                }
            }
        }
        Value::Object(bad) => {
            for (k, v) in bad {
                let next = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                match_absent(v, actual.get(k).unwrap_or(&Value::Null), &next, out);
            }
        }
        _ => {
            if forbidden == actual {
                out.push(format!("{at}: {} になっている (なってはいけない)", j(actual)));
            }
        }
    }
}

/// path の {名前.項目} を、前の手順で保存した応答の値に置き換える
fn resolve_path(path: &str, saved: &HashMap<String, Value>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        let end = rest[start..].find('}').ok_or("{ が閉じていません")? + start;
        out.push_str(&rest[..start]);
        let key = &rest[start + 1..end];
        let (name, field) = key.split_once('.').ok_or(format!("{{{key}}} の形が正しくありません"))?;
        let v = saved.get(name).and_then(|s| s.get(field)).ok_or(format!("{{{key}}} の値がありません"))?;
        match v {
            Value::String(s) => out.push_str(s),
            other => out.push_str(&other.to_string()),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// 本文や期待値の中の {名前.項目} (${名前.項目} も可) を、前の手順で保存した値に置き換える。
/// 文字列がそれだけなら、数字などの型を保ったまま入れる。保存していない名前はそのまま残す
fn resolve_value(v: &Value, saved: &HashMap<String, Value>) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(|x| resolve_value(x, saved)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), resolve_value(x, saved))).collect()),
        Value::String(text) => {
            let key = text.strip_prefix('$').unwrap_or(text);
            if let Some(inner) = key.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
                if let Some((name, field)) = inner.split_once('.') {
                    // 項目は a.b のように入れ子でも指せる
                    let found = saved.get(name).and_then(|root| field.split('.').try_fold(root.clone(), |v, k| v.get(k).cloned()));
                    if let Some(found) = found {
                        return found;
                    }
                }
            }
            v.clone()
        }
        _ => v.clone(),
    }
}

async fn run_case(client: &reqwest::Client, base: &str, case: &Case) -> CaseResult {
    let mut saved: HashMap<String, Value> = HashMap::new();
    let mut steps = Vec::new();
    let mut ok = true;
    for step in &case.steps {
        let mut problems = Vec::new();
        let mut actual_status = None;
        match resolve_path(&step.path, &saved) {
            Err(e) => problems.push(format!("実行できなかった: {e}")),
            Ok(path) => {
                let method = reqwest::Method::from_bytes(step.method.as_bytes()).unwrap_or(reqwest::Method::GET);
                let mut req = client.request(method, format!("{base}{path}"));
                if let Some(user) = &step.as_user {
                    req = req.header("x-user", user);
                }
                if step.method != "GET" {
                    if let Some(body) = &step.body {
                        req = req.json(&resolve_value(body, &saved));
                    }
                }
                match req.send().await {
                    Err(e) => problems.push(format!("実行できなかった: {e}")),
                    Ok(res) => {
                        let status = res.status().as_u16();
                        actual_status = Some(status);
                        let body: Value = res.json().await.unwrap_or(Value::Null);
                        if let Some(name) = &step.save_as {
                            saved.insert(name.clone(), body.clone());
                        }
                        match &step.expect {
                            Some(exp) => {
                                if let Some(want) = exp.status {
                                    if want != status {
                                        problems.push(format!("応答の番号: 期待 {want}、実際 {status}"));
                                    }
                                }
                                if let Some(b) = &exp.body {
                                    match_partial(&resolve_value(b, &saved), &body, "", &mut problems);
                                }
                                if let Some(b) = &exp.body_not {
                                    match_absent(&resolve_value(b, &saved), &body, "", &mut problems);
                                }
                            }
                            None => {
                                if status >= 400 {
                                    let why = body.get("error").and_then(|e| e.as_str()).unwrap_or("");
                                    problems.push(format!("準備の操作が失敗した (応答 {status}: {why})"));
                                }
                            }
                        }
                    }
                }
            }
        }
        let step_ok = problems.is_empty();
        steps.push(StepResult { ok: step_ok, problems, actual_status });
        if !step_ok {
            ok = false;
            break;
        }
    }
    CaseResult { label: case.label.clone(), ok, steps }
}

/// 約束ごとに確認例を全部実行する。1 個も実行していない約束は合格にしない
pub async fn run_promises(base: &str, promises: &[(String, Vec<Case>)]) -> Vec<PromiseResult> {
    let client = reqwest::Client::new();
    let mut out = Vec::new();
    for (id, cases) in promises {
        let mut results = Vec::new();
        for c in cases {
            results.push(run_case(&client, base, c).await);
        }
        let ok = !results.is_empty() && results.iter().all(|c| c.ok);
        crate::live::here("check", &format!("{} {id}: 確認例 {} 個を実行。{}", if ok { "✓" } else { "✕" }, results.len(), if ok { "すべて合格" } else { "不合格あり" }));
        out.push(PromiseResult { id: id.clone(), ok, ran: results.len(), cases: results, error: None });
    }
    out
}

/// AI が返した確認例の形を確かめる。おかしければ理由を返す
pub fn check_case_shape(case: &Case) -> Option<String> {
    if case.label.trim().is_empty() || case.steps.is_empty() {
        return Some("label と steps が要ります".into());
    }
    for s in &case.steps {
        if !["GET", "POST", "PUT"].contains(&s.method.as_str()) {
            return Some(format!("使えない操作: {}", s.method));
        }
        if !s.path.starts_with("/api/") {
            return Some(format!("使えない宛先: {}", s.path));
        }
    }
    if !case.steps.iter().any(|s| s.expect.is_some()) {
        return Some("期待する結果 (expect) がありません".into());
    }
    None
}

// ---- 人が読める形への書き直し (AI の書いた label とは別に、実行する中身から機械的に作る) ----

fn yen(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{}{out}円", if n < 0 { "-" } else { "" })
}

fn field_name(k: &str) -> &str {
    match k {
        "applicant" => "申請者",
        "title" => "件名",
        "amount" => "金額",
        "hasReceipt" => "領収書",
        "approver" => "承認者",
        "reason" => "理由",
        "needsManagerApproval" => "上長の承認",
        "approvals" => "必要な承認者",
        "status" => "状態",
        "error" => "エラー文",
        other => other,
    }
}

fn field_value(k: &str, v: &Value) -> String {
    match (k, v) {
        ("amount", Value::Number(n)) if n.is_i64() => yen(n.as_i64().unwrap()),
        ("hasReceipt", Value::Bool(b)) => if *b { "あり" } else { "なし" }.into(),
        ("needsManagerApproval", Value::Bool(b)) => if *b { "要る" } else { "要らない" }.into(),
        (_, Value::Array(a)) if a.is_empty() => "なし".into(),
        (_, Value::Array(a)) => a.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect::<Vec<_>>().join("・"),
        (_, Value::String(s)) if s.is_empty() => "(空)".into(),
        (_, Value::String(s)) => s.clone(),
        (_, other) => other.to_string(),
    }
}

fn fields(o: &Value) -> String {
    let empty = Map::new();
    o.as_object().unwrap_or(&empty).iter().map(|(k, v)| format!("{}: {}", field_name(k), field_value(k, v))).collect::<Vec<_>>().join("、")
}

fn action(step: &Step) -> String {
    let p = step.path.as_str();
    match step.method.as_str() {
        "POST" if p.ends_with("/approve") => "承認する".into(),
        "POST" if p.ends_with("/reject") => "却下する".into(),
        "POST" if p.ends_with("/api/expenses") => "申請する".into(),
        "PUT" => "編集する".into(),
        "GET" => "一覧を見る".into(),
        m => format!("{m} {p}"),
    }
}

fn status_words(code: u16) -> &'static str {
    match code {
        200 => "成功する",
        201 => "受け付けられる",
        400 => "断られる",
        403 => "権限がなく断られる",
        404 => "見つからない",
        409 => "変更できず断られる",
        _ => "応答",
    }
}

pub fn describe_step(step: &Step) -> String {
    let mut s = action(step);
    if let Some(b) = &step.body {
        if b.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
            s.push_str(&format!(" ({})", fields(b)));
        }
    }
    let Some(exp) = &step.expect else { return format!("{s} ※準備") };
    let mut want = Vec::new();
    if let Some(code) = exp.status {
        want.push(format!("{} [{code}]", status_words(code)));
    }
    if let Some(b) = &exp.body {
        want.push(fields(b));
    }
    if let Some(b) = &exp.body_not {
        want.push(format!("次は含まない → {}", fields(b)));
    }
    format!("{s} → {}", want.join("、"))
}

pub fn describe_cases(cases: &[Case]) -> Value {
    Value::Array(cases.iter().map(|c| json!({ "label": c.label, "lines": c.steps.iter().map(describe_step).collect::<Vec<_>>() })).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_and_absent() {
        let mut out = Vec::new();
        match_partial(&json!({"approvals": ["上長"], "n": 1}), &json!({"approvals": ["上長", "経理部長"], "n": 1, "x": 2}), "", &mut out);
        assert!(out.is_empty());
        match_partial(&json!({"approvals": []}), &json!({"approvals": ["上長"]}), "", &mut out);
        assert_eq!(out.len(), 1);
        let mut out = Vec::new();
        match_absent(&json!({"approvals": ["経理部長"]}), &json!({"approvals": ["上長"]}), "", &mut out);
        assert!(out.is_empty());
        match_absent(&json!({"approvals": ["上長"]}), &json!({"approvals": ["上長"]}), "", &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn path_and_yen() {
        let mut saved = HashMap::new();
        saved.insert("e".to_string(), json!({"id": 7}));
        assert_eq!(resolve_path("/api/expenses/{e.id}/approve", &saved).unwrap(), "/api/expenses/7/approve");
        assert!(resolve_path("/api/expenses/{x.id}", &saved).is_err());
        let mut probs = Vec::new();
        match_partial(&json!([{"id": 4, "approvals": []}]), &json!([{"id": 3, "approvals": []}, {"id": 4, "approvals": [], "amount": 1}]), "", &mut probs);
        assert!(probs.is_empty(), "{probs:?}");
        match_partial(&json!([{"id": 4, "approvals": ["上長"]}]), &json!([{"id": 4, "approvals": []}]), "", &mut probs);
        assert_eq!(probs.len(), 1);
        assert_eq!(resolve_value(&json!([{"id": "${e.id}", "other": "{e.id}", "keep": "{z.id}"}]), &saved), json!([{"id": 7, "other": 7, "keep": "{z.id}"}]));
        assert_eq!(yen(300001), "300,001円");
    }
}
