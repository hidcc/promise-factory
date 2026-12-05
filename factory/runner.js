// 確認例の実行係。合否はここで決める (AI は関わらない)。
// 確認例の形:
//   { label, steps: [ { method, path, body?, saveAs?, expect?: { status?, body?, bodyNot? } } ] }
//   path の {名前.項目} は、前の手順で saveAs した応答の値に置き換える。

const isObj = (v) => v && typeof v === 'object' && !Array.isArray(v);

function resolvePath(path, saved) {
  return path.replace(/\{(\w+)\.(\w+)\}/g, (_, name, key) => {
    const v = saved[name]?.[key];
    if (v === undefined) throw new Error(`{${name}.${key}} の値がありません`);
    return encodeURIComponent(v);
  });
}

// 期待した内容が実際の応答に含まれるか。配列は「期待した要素をすべて含む」で見る
function matchPartial(expected, actual, at, out) {
  if (Array.isArray(expected)) {
    if (!Array.isArray(actual)) return out.push(`${at}: 配列のはずが ${JSON.stringify(actual)}`);
    for (const x of expected) if (!actual.some((a) => JSON.stringify(a) === JSON.stringify(x))) out.push(`${at}: ${JSON.stringify(x)} が入っていない (実際 ${JSON.stringify(actual)})`);
    if (expected.length === 0 && actual.length !== 0) out.push(`${at}: 空のはずが ${JSON.stringify(actual)}`);
    return;
  }
  if (isObj(expected)) {
    for (const k of Object.keys(expected)) matchPartial(expected[k], actual?.[k], at ? `${at}.${k}` : k, out);
    return;
  }
  if (expected !== actual) out.push(`${at}: 期待 ${JSON.stringify(expected)}、実際 ${JSON.stringify(actual)}`);
}

// 入っていてはいけない内容。配列は「どの要素も含まない」、それ以外は「等しくない」
function matchAbsent(forbidden, actual, at, out) {
  if (Array.isArray(forbidden)) {
    if (Array.isArray(actual)) for (const x of forbidden) if (actual.some((a) => JSON.stringify(a) === JSON.stringify(x))) out.push(`${at}: ${JSON.stringify(x)} が入っている (入ってはいけない)`);
    return;
  }
  if (isObj(forbidden)) {
    for (const k of Object.keys(forbidden)) matchAbsent(forbidden[k], actual?.[k], at ? `${at}.${k}` : k, out);
    return;
  }
  if (forbidden === actual) out.push(`${at}: ${JSON.stringify(actual)} になっている (なってはいけない)`);
}

async function runCase(baseUrl, kase) {
  const saved = {}; const steps = []; let ok = true;
  for (const step of kase.steps || []) {
    const rec = { ok: true, problems: [] };
    try {
      const path = resolvePath(step.path, saved);
      const res = await fetch(baseUrl + path, {
        method: step.method,
        headers: { 'content-type': 'application/json' },
        body: step.body === undefined || step.method === 'GET' ? undefined : JSON.stringify(step.body),
      });
      const text = await res.text();
      let json = null; try { json = JSON.parse(text); } catch { /* JSON でない応答 */ }
      rec.actualStatus = res.status; rec.actualBody = json ?? text.slice(0, 200);
      if (step.saveAs) saved[step.saveAs] = json || {};
      if (step.expect) {
        if (step.expect.status !== undefined && step.expect.status !== res.status) rec.problems.push(`応答の番号: 期待 ${step.expect.status}、実際 ${res.status}`);
        if (step.expect.body !== undefined) matchPartial(step.expect.body, json, '', rec.problems);
        if (step.expect.bodyNot !== undefined) matchAbsent(step.expect.bodyNot, json, '', rec.problems);
      } else if (res.status >= 400) {
        rec.problems.push(`準備の操作が失敗した (応答 ${res.status}: ${json?.error || ''})`);
      }
    } catch (e) {
      rec.problems.push(`実行できなかった: ${e.message}`);
    }
    rec.ok = rec.problems.length === 0;
    if (!rec.ok) ok = false;
    steps.push(rec);
    if (!rec.ok) break;
  }
  return { label: kase.label, ok, steps };
}

// promises: [{ id, cases }]。返り値は約束ごとの合否と、確認例ごとの実際の結果
export async function runPromises(baseUrl, promises) {
  const results = [];
  for (const p of promises) {
    const cases = [];
    for (const k of p.cases || []) cases.push(await runCase(baseUrl, k));
    results.push({ id: p.id, ok: cases.length > 0 && cases.every((c) => c.ok), ran: cases.length, cases });
  }
  return results;
}

// ---- 人が読める形への書き直し (AI の書いた label とは別に、実行する中身から機械的に作る) ----
const FIELD = { applicant: '申請者', title: '件名', amount: '金額', hasReceipt: '領収書', approver: '承認者', reason: '理由', needsManagerApproval: '上長の承認', approvals: '必要な承認者', status: '状態', error: 'エラー文' };
const yen = (n) => `${Number(n).toLocaleString('ja-JP')}円`;

function value(k, v) {
  if (k === 'amount' && typeof v === 'number') return yen(v);
  if (k === 'hasReceipt') return v === true ? 'あり' : 'なし';
  if (k === 'needsManagerApproval') return v === true ? '要る' : '要らない';
  if (Array.isArray(v)) return v.length ? v.join('・') : 'なし';
  if (v === '') return '(空)';
  return String(v);
}
const fields = (o) => Object.entries(o || {}).map(([k, v]) => `${FIELD[k] || k}: ${value(k, v)}`).join('、');

function action(step) {
  const p = step.path;
  if (step.method === 'POST' && /\/approve$/.test(p)) return '承認する';
  if (step.method === 'POST' && /\/reject$/.test(p)) return '却下する';
  if (step.method === 'POST' && /\/api\/expenses$/.test(p)) return '申請する';
  if (step.method === 'PUT') return '編集する';
  if (step.method === 'GET') return '一覧を見る';
  return `${step.method} ${p}`;
}
const STATUS = { 200: '成功する', 201: '受け付けられる', 400: '断られる', 403: '権限がなく断られる', 409: '変更できず断られる', 404: '見つからない' };

export function describeStep(step) {
  let s = action(step);
  if (step.body && Object.keys(step.body).length) s += ` (${fields(step.body)})`;
  if (!step.expect) return `${s} ※準備`;
  const want = [];
  if (step.expect.status !== undefined) want.push(`${STATUS[step.expect.status] || '応答'} [${step.expect.status}]`);
  if (step.expect.body) want.push(fields(step.expect.body));
  if (step.expect.bodyNot) want.push(`次は含まない → ${fields(step.expect.bodyNot)}`);
  return `${s} → ${want.join('、')}`;
}

export const describeCase = (kase) => ({ label: kase.label, lines: (kase.steps || []).map(describeStep) });

// AI が返した確認例の形を確かめる。おかしければ理由を返す
export function checkCaseShape(kase) {
  if (!kase || typeof kase.label !== 'string' || !Array.isArray(kase.steps) || !kase.steps.length) return 'label と steps が要ります';
  for (const s of kase.steps) {
    if (!['GET', 'POST', 'PUT'].includes(s.method)) return `使えない操作: ${s.method}`;
    if (typeof s.path !== 'string' || !s.path.startsWith('/api/')) return `使えない宛先: ${s.path}`;
  }
  if (!kase.steps.some((s) => s.expect)) return '期待する結果 (expect) がありません';
  return null;
}
