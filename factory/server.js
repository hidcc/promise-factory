// Promise Factory 本体。文書の読み込み → 約束の承認 → 変更依頼 → 計画 → 改修 → 検証 → 確定。
import { Hono } from 'hono';
import { serve } from '@hono/node-server';
import { spawn, execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { askJson, ask } from './llm.js';
import { runPromises, describeCase, checkCaseShape } from './runner.js';
import { notebookAt } from './notebook.js';
import * as P from './prompts.js';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const at = (...p) => join(ROOT, ...p);
const PORT = Number(process.env.PF_PORT || 4100);
const LIVE_PORT = PORT + 1; const PREVIEW_PORT = PORT + 2; const CHECK_PORT = PORT + 3;
const DOC_NAME = 'fde-docs/handover.md';
const MAX_REPAIRS = 2;

const nbk = notebookAt(at('notebook'));
const docText = () => readFileSync(at(DOC_NAME), 'utf8');
const now = () => new Date().toLocaleString('ja-JP', { timeZone: 'Asia/Tokyo' });
// 計画係には API の節だけを渡す (誰が変えてよいかは AI に判断させず、下の gate で決める)
const apiSection = () => { const parts = docText().split(/\n(?=## )/); return parts.find((x) => /^## .*API/.test(x)) || docText(); };
const norm = (s) => String(s).replace(/\s+/g, '');

// ---- 状態 (作業中のものだけ。確定したものは notebook に書く) ----
const STATE_FILE = at('workspaces', 'state.json');
mkdirSync(at('workspaces'), { recursive: true });
let state = existsSync(STATE_FILE) ? JSON.parse(readFileSync(STATE_FILE, 'utf8')) : { ingest: null, changes: [] };
state.job = null;
const save = () => writeFileSync(STATE_FILE, JSON.stringify(state, null, 2));

if (!existsSync(at('app'))) cpSync(at('seed', 'app'), at('app'), { recursive: true });

// ---- アプリの起動と停止 ----
const procs = {};
async function startApp(dir, port) {
  await stopApp(port);
  const child = spawn('node', ['server.js'], { cwd: dir, env: { ...process.env, PORT: String(port) }, stdio: ['ignore', 'ignore', 'pipe'] });
  let err = ''; child.stderr.on('data', (d) => { err += d; });
  procs[port] = child;
  for (let i = 0; i < 50; i++) {
    await new Promise((r) => setTimeout(r, 100));
    if (child.exitCode !== null) throw new Error(`アプリが起動できませんでした: ${err.split('\n').filter(Boolean).slice(0, 3).join(' / ')}`);
    try { const r = await fetch(`http://127.0.0.1:${port}/api/expenses`); if (r.ok) return; } catch { /* まだ起動中 */ }
  }
  throw new Error('アプリが時間内に起動しませんでした');
}
function stopApp(port) {
  const child = procs[port]; if (!child) return Promise.resolve();
  delete procs[port];
  return new Promise((r) => { if (child.exitCode !== null) return r(); child.once('exit', r); child.kill(); });
}
process.on('exit', () => Object.values(procs).forEach((c) => c.kill()));
process.on('SIGINT', () => process.exit(0)); process.on('SIGTERM', () => process.exit(0));

// 確認例は、見本用とは別に立てたアプリで実行する (見本の一覧を汚さないため)
async function verify(dir, promises) {
  try {
    await startApp(dir, CHECK_PORT);
    return await runPromises(`http://127.0.0.1:${CHECK_PORT}`, promises);
  } catch (e) {
    return promises.map((p) => ({ id: p.id, ok: false, ran: 0, cases: [], error: e.message }));
  } finally { await stopApp(CHECK_PORT); }
}

// ---- 時間のかかる処理は裏で動かし、画面は状態を見に来る ----
function background(label, target, fn) {
  if (state.job) throw new Error('別の処理が動いています。終わるまでお待ちください');
  state.job = { label, startedAt: Date.now() };
  (async () => {
    try { await fn(); } catch (e) { target.error = e.message; target.status = target.failStatus || '失敗'; console.error(label, e); }
    state.job = null; save();
  })();
}
const hashDir = (dir) => {
  const h = createHash('sha256');
  const walk = (d) => { for (const f of readdirSync(d, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) { const p = join(d, f.name); if (f.isDirectory()) walk(p); else h.update(p).update(readFileSync(p)); } };
  walk(dir); return h.digest('hex');
};
function diffText(a, b) {
  try { execFileSync('diff', ['-ruN', a, b], { encoding: 'utf8' }); return ''; } catch (e) { return String(e.stdout || '').split(a).join('確定版').split(b).join('作業中'); }
}

// ================= 1. 文書を読み込む =================
async function doIngest(ing) {
  const text = docText();
  ing.step = '文書から約束を取り出しています';
  const { json, model, seconds } = await askJson({ system: P.EXTRACT_SYSTEM, prompt: P.extractPrompt(DOC_NAME, text) });
  ing.model = model; ing.seconds = seconds;
  const flat = norm(text);
  const candidates = [];
  for (const p of json.promises || []) {
    const problems = [];
    if (!p.source?.quote || !flat.includes(norm(p.source.quote))) problems.push('根拠の一文が文書に見つかりません');
    for (const k of p.cases || []) { const bad = checkCaseShape(k); if (bad) problems.push(`確認例の形が正しくありません: ${bad}`); }
    if (!(p.cases || []).length) problems.push('確認例がありません');
    const policy = { change: '要確認', range: null, fix: '要確認', quote: '', ...(p.policy || {}) };
    if (policy.quote && !flat.includes(norm(policy.quote))) { policy.change = '要確認'; policy.range = null; policy.fix = '要確認'; policy.note = '変えてよい範囲の根拠が文書に見つからなかったため、要確認にしました'; }
    candidates.push({ ...p, policy, problems });
  }
  const general = { addApprovalStage: '要確認', quote: '', ...(json.general || {}) };
  if (!general.quote || !flat.includes(norm(general.quote))) general.addApprovalStage = '要確認';
  ing.step = '確認例を今のアプリで実行しています';
  const runnable = candidates.filter((c) => !c.problems.length);
  const results = await verify(at('app'), runnable);
  for (const c of candidates) c.result = results.find((r) => r.id === c.id) || null;
  Object.assign(ing, { app: json.app || '業務アプリ', candidates, general, status: '確認待ち', step: '' });
}

// ================= 2. 変更の計画 =================
function gate(nb, plan) {
  // AI ではなく、ここで「現場で確定できるか」を決める
  const reasons = [];
  for (const t of plan.targets) {
    const cur = nb.promises.find((p) => p.id === t.id);
    if (t.action === '追加' || !cur) {
      if (nb.general?.addApprovalStage !== '現場' || plan.kind !== '承認段階の追加') reasons.push(`新しい決まり「${t.title}」を足すことは、現場の判断だけではできません`);
    } else if (t.action === '実装') {
      if (cur.policy?.fix !== '現場') reasons.push(`${cur.id}「${cur.title}」を直す修正は、現場の判断だけではできません`);
    } else if (cur.policy?.change !== '現場') {
      reasons.push(`${cur.id}「${cur.title}」は、現場の判断だけでは変えられません`);
    } else if (cur.policy.range) {
      const v = t.newValue; const { min, max } = cur.policy.range;
      if (typeof v !== 'number' || v < min || v > max) reasons.push(`${cur.id}「${cur.title}」を現場で変えられるのは ${min.toLocaleString('ja-JP')}〜${max.toLocaleString('ja-JP')} の範囲です (依頼は ${typeof v === 'number' ? v.toLocaleString('ja-JP') : '数値が読み取れません'})`);
    }
  }
  return reasons;
}

async function doPlan(ch) {
  const nb = nbk.read();
  const { json, model } = await askJson({ system: P.PLAN_SYSTEM, prompt: P.planPrompt({ ...nb, apiNote: apiSection() }, ch.request) });
  ch.model = model;
  const plan = { understanding: json.understanding || '', kind: json.kind || 'その他', impact: json.impact || '', question: json.question || '', targets: [] };
  let n = nb.promises.length;
  for (const t of json.targets || []) {
    const cur = nb.promises.find((p) => p.id === t.id);
    const isNew = !cur;
    for (const k of t.cases || []) { const bad = checkCaseShape(k); if (bad) throw new Error(`計画の確認例の形が正しくありません: ${bad}`); }
    if (!(t.cases || []).length) throw new Error('計画に確認例がありません');
    plan.targets.push({
      id: isNew ? `P${String(++n).padStart(2, '0')}` : cur.id, isNew, action: isNew ? '追加' : t.action,
      title: t.title || cur?.title, statement: t.action === '実装' && cur ? cur.statement : t.statement,
      newValue: typeof t.newValue === 'number' ? t.newValue : null,
      cases: t.action === '実装' && cur ? cur.cases : t.cases, reason: t.reason || '',
      before: cur ? { statement: cur.statement, cases: cur.cases } : null,
    });
  }
  ch.plan = plan;
  if (!plan.targets.length) { ch.status = '確認が必要'; ch.note = plan.question || '依頼からどの約束を変えるか読み取れませんでした。言い方を変えてもう一度お願いします。'; return; }
  const reasons = gate(nb, plan);
  if (reasons.length) {
    ch.status = '引き継ぎ'; ch.escalation = reasons;
    nbk.appendDecision(`**引き継ぎ** 依頼「${ch.request}」(${ch.by}) は現場では確定できないため、情報システム部と開発担当に引き継ぎました。\n\n${reasons.map((r) => `- ${r}`).join('\n')}`);
  } else ch.status = '計画の確認待ち';
}

// ================= 3. 改修と検証 =================
const wsDir = (ch) => at('workspaces', ch.id, 'app');
const targetsOf = (ch) => ch.plan.targets;
function promisesToCheck(ch) {
  const nb = nbk.read();
  const changed = new Map(targetsOf(ch).map((t) => [t.id, t]));
  const list = nb.promises.filter((p) => !changed.has(p.id) && p.status === '守られている').map((p) => ({ id: p.id, title: p.title, statement: p.statement, cases: p.cases, role: '変えていない約束' }));
  for (const t of targetsOf(ch)) list.push({ id: t.id, title: t.title, statement: t.statement, cases: t.cases, role: t.isNew ? '新しい約束' : '変えた約束' });
  return list.sort((a, b) => a.id.localeCompare(b.id));
}

async function runVerify(ch) {
  ch.step = '確認例を実行しています';
  const list = promisesToCheck(ch);
  const results = await verify(wsDir(ch), list);
  ch.results = list.map((p) => ({ id: p.id, title: p.title, role: p.role, ...results.find((r) => r.id === p.id) }));
  ch.verifiedAt = now();
  ch.diff = diffText(at('app'), wsDir(ch));
  const allOk = ch.results.every((r) => r.ok);
  ch.status = allOk ? '検証に合格' : '検証で不合格';
  ch.step = '';
  try { await startApp(wsDir(ch), PREVIEW_PORT); ch.preview = true; } catch { ch.preview = false; }
}

async function runBuilder(ch, failures) {
  const nb = nbk.read();
  const ids = new Set(targetsOf(ch).map((t) => t.id));
  const guard = hashDir(at('notebook')) + hashDir(at('factory')) + hashDir(at('app'));
  ch.step = failures ? 'AI が不具合を直しています' : 'AI がコードを直しています';
  const r = await ask({
    system: P.BUILD_SYSTEM, cwd: wsDir(ch), tools: 'Read,Edit,Write,Glob,Grep',
    prompt: P.buildPrompt({ request: ch.request, targets: targetsOf(ch), others: nb.promises.filter((p) => !ids.has(p.id)), failures }),
  });
  if (guard !== hashDir(at('notebook')) + hashDir(at('factory')) + hashDir(at('app'))) throw new Error('作業フォルダの外が書き換えられたため、止めました');
  ch.builderNotes = [...(ch.builderNotes || []), { at: now(), text: r.text.split('\n').filter((l) => l.trim() && !l.trim().startsWith('🔊')).join('\n').trim(), repair: Boolean(failures) }];
}

async function doBuild(ch) {
  rmSync(at('workspaces', ch.id), { recursive: true, force: true });
  cpSync(at('app'), wsDir(ch), { recursive: true });
  await runBuilder(ch, null);
  await runVerify(ch);
}

const failureText = (ch) => ch.results.filter((r) => !r.ok).map((r) => `${r.id} ${r.title}:\n${(r.cases || []).filter((c) => !c.ok).map((c) => `  - ${c.label}: ${c.steps.flatMap((s) => s.problems).join(' / ')}`).join('\n')}${r.error ? `  - ${r.error}` : ''}`).join('\n');

// ================= 4. 確定 =================
async function doConfirm(ch, by) {
  // 押された時点でもう一度、全部の確認例を実行する。画面の表示ではなく、この結果で決める
  await runVerify(ch);
  if (ch.status !== '検証に合格') throw new Error('確定の直前の検証で不合格になったため、反映を止めました');
  const nb = nbk.read();
  const release = nb.version;
  cpSync(at('app'), at('releases', `v${release}`, 'app'), { recursive: true });
  rmSync(at('app'), { recursive: true, force: true });
  cpSync(wsDir(ch), at('app'), { recursive: true });
  nb.version += 1;
  for (const t of targetsOf(ch)) {
    const cur = nb.promises.find((p) => p.id === t.id);
    if (cur) {
      cur.history = [...(cur.history || []), { version: cur.version, statement: cur.statement, cases: cur.cases, status: cur.status, until: now(), changeId: ch.id }];
      Object.assign(cur, { title: t.title, statement: t.statement, cases: t.cases, version: cur.version + 1, status: '守られている' });
    } else {
      nb.promises.push({ id: t.id, title: t.title, statement: t.statement, category: '業務', source: { section: `変更依頼 ${ch.id}`, quote: ch.request, by: ch.by }, cases: t.cases, policy: { change: '現場', range: null, fix: '現場', quote: '' }, version: 1, status: '守られている', history: [] });
    }
  }
  nbk.write(nb);
  const evidence = nbk.saveEvidence(ch.id, { 依頼: ch.request, 依頼した人: ch.by, 計画を認めた人: ch.planApprovedBy, 確定した人: by, 検証した時刻: ch.verifiedAt, 結果: ch.results, コードの差分: ch.diff, 改修係の説明: ch.builderNotes });
  const lines = targetsOf(ch).map((t) => `- ${t.id} (${t.action}) ${t.before ? `「${t.before.statement}」→ ` : ''}「${t.statement}」`).join('\n');
  nbk.appendChange(`**${ch.id}** 依頼「${ch.request}」\n\n${lines}\n\n検証: ${ch.results.length} 個の約束、${ch.results.reduce((n, r) => n + r.ran, 0)} 個の確認例がすべて合格。証跡: ${evidence}\n\nアプリは第 ${release} 版 (releases/v${release}) から第 ${nb.version} 版になりました。`);
  nbk.appendDecision(`**確定** ${ch.id}「${ch.request}」。依頼: ${ch.by} / 計画の承認: ${ch.planApprovedBy} / 確定: ${by}。\n\n理由: ${ch.plan.understanding}`);
  Object.assign(ch, { status: '確定済み', confirmedBy: by, confirmedAt: now(), evidence, releasedVersion: nb.version });
  await stopApp(PREVIEW_PORT); ch.preview = false;
  await startApp(at('app'), LIVE_PORT);
}

// ================= 画面からの口 =================
const app = new Hono();
const body = async (c) => { try { return await c.req.json(); } catch { return {}; } };
const fail = (c, e, code = 400) => c.json({ error: e.message || String(e) }, code);
const findChange = (c) => state.changes.find((x) => x.id === c.req.param('id'));
const withCases = (p) => ({ ...p, described: (p.cases || []).map(describeCase) });

app.get('/api/state', (c) => {
  const nb = nbk.read();
  return c.json({
    doc: { name: DOC_NAME, text: docText() },
    job: state.job ? { label: state.job.label, seconds: Math.round((Date.now() - state.job.startedAt) / 1000) } : null,
    ingest: state.ingest ? { ...state.ingest, candidates: (state.ingest.candidates || []).map(withCases) } : null,
    notebook: nb ? { ...nb, promises: nb.promises.map(withCases) } : null,
    changes: state.changes.map((ch) => ({ ...ch, plan: ch.plan ? { ...ch.plan, targets: ch.plan.targets.map((t) => ({ ...withCases(t), beforeDescribed: t.before ? t.before.cases.map(describeCase) : null })) } : null })),
    files: nb ? { decisions: nbk.readText('decisions.md'), changes: nbk.readText('changes.md') } : null,
    maxRepairs: MAX_REPAIRS,
  });
});

app.post('/api/ingest', (c) => {
  try {
    if (nbk.exists()) throw new Error('約束はすでに登録されています');
    state.ingest = { status: '読み込み中', step: '', failStatus: '失敗' };
    background('文書を読み込んでいます', state.ingest, () => doIngest(state.ingest));
    save(); return c.json({ ok: true });
  } catch (e) { return fail(c, e); }
});

app.post('/api/ingest/approve', async (c) => {
  try {
    const { by } = await body(c); const ing = state.ingest;
    if (!by) throw new Error('認める人の名前を入れてください');
    if (!ing || ing.status !== '確認待ち') throw new Error('確認待ちの読み込み結果がありません');
    const usable = ing.candidates.filter((x) => !x.problems.length);
    const nb = {
      app: ing.app, docSource: DOC_NAME, version: 1, approvedBy: by, approvedAt: now(), general: ing.general,
      promises: usable.map((x) => ({ id: x.id, title: x.title, statement: x.statement, category: x.category, source: x.source, cases: x.cases, policy: x.policy, version: 1, status: x.result?.ok ? '守られている' : '未達', history: [] })),
    };
    nbk.write(nb); nbk.start(`${ing.app} / もとの文書: ${DOC_NAME}`);
    nbk.saveEvidence('ingest', { 読み込んだ文書: DOC_NAME, 認めた人: by, 候補: ing.candidates });
    const gaps = nb.promises.filter((p) => p.status === '未達');
    nbk.appendDecision(`**約束の登録** ${by} が、文書から取り出した ${nb.promises.length} 個の約束を認めました。${gaps.length ? `\n\nこのうち ${gaps.map((g) => g.id).join('・')} は、文書に書いてあるのに今のアプリが守っていません (未達)。` : ''}${ing.candidates.length - usable.length ? `\n\n根拠や確認例に問題のあった ${ing.candidates.length - usable.length} 個は登録していません。` : ''}`);
    ing.status = '登録済み'; save();
    return c.json({ ok: true });
  } catch (e) { return fail(c, e); }
});

app.post('/api/changes', async (c) => {
  try {
    const { request, by } = await body(c);
    if (!nbk.exists()) throw new Error('先に文書を読み込んで約束を登録してください');
    if (!request?.trim() || !by) throw new Error('依頼の内容と名前を入れてください');
    if (state.changes.some((x) => ['計画の確認待ち', '改修中', '検証に合格', '検証で不合格'].includes(x.status))) throw new Error('進行中の変更があります。確定するか取り下げてから、次の依頼を出してください');
    const ch = { id: `C${String(state.changes.length + 1).padStart(3, '0')}`, request: request.trim(), by, at: now(), status: '計画を作成中', repairs: 0, failStatus: '失敗' };
    state.changes.push(ch);
    background('変更の計画を作っています', ch, () => doPlan(ch));
    save(); return c.json({ ok: true, id: ch.id });
  } catch (e) { return fail(c, e); }
});

app.post('/api/changes/:id/approve', async (c) => {
  try {
    const ch = findChange(c); const { by } = await body(c);
    if (!ch || ch.status !== '計画の確認待ち') throw new Error('確認待ちの計画がありません');
    if (!by) throw new Error('認める人の名前を入れてください');
    ch.planApprovedBy = by; ch.planApprovedAt = now(); ch.status = '改修中';
    background('AI が改修して検証しています', ch, () => doBuild(ch));
    save(); return c.json({ ok: true });
  } catch (e) { return fail(c, e); }
});

app.post('/api/changes/:id/repair', (c) => {
  try {
    const ch = findChange(c);
    if (!ch || ch.status !== '検証で不合格') throw new Error('直す対象がありません');
    if (ch.repairs >= MAX_REPAIRS) throw new Error(`AI による直しは ${MAX_REPAIRS} 回までです。開発担当に引き継いでください`);
    ch.repairs += 1; const failures = failureText(ch); ch.status = '改修中';
    background('AI が直して検証し直しています', ch, async () => { await runBuilder(ch, failures); await runVerify(ch); });
    save(); return c.json({ ok: true });
  } catch (e) { return fail(c, e); }
});

// デモ用: 作業中のコードにわざと不具合を混ぜる (承認済みでも編集できてしまうようにする)
app.post('/api/changes/:id/fault', (c) => {
  try {
    const ch = findChange(c);
    if (!ch || !['検証に合格', '検証で不合格'].includes(ch.status)) throw new Error('検証の済んだ作業中の変更がありません');
    const file = join(wsDir(ch), 'src', 'rules.js'); const src = readFileSync(file, 'utf8');
    const mark = "if (expense.status === '承認済み') return";
    if (!src.includes(mark)) throw new Error('不具合を混ぜる場所が見つかりませんでした');
    writeFileSync(file, src.replace(mark, "if (expense.status === '承認ずみ') return"));
    ch.faultInjected = true; ch.status = '改修中';
    background('不具合を混ぜた状態で検証しています', ch, () => runVerify(ch));
    save(); return c.json({ ok: true });
  } catch (e) { return fail(c, e); }
});

app.post('/api/changes/:id/confirm', async (c) => {
  try {
    const ch = findChange(c); const { by } = await body(c);
    if (!ch || ch.status !== '検証に合格') throw new Error('検証に合格した変更だけが確定できます');
    if (!by) throw new Error('確定する人の名前を入れてください');
    ch.failStatus = '検証で不合格';
    background('最後の検証をして確定しています', ch, () => doConfirm(ch, by));
    save(); return c.json({ ok: true });
  } catch (e) { return fail(c, e); }
});

app.post('/api/changes/:id/discard', async (c) => {
  try {
    const ch = findChange(c);
    if (!ch || ['確定済み', '取り下げ'].includes(ch.status)) throw new Error('取り下げる対象がありません');
    if (state.job) throw new Error('処理が終わってから取り下げてください');
    ch.status = '取り下げ'; await stopApp(PREVIEW_PORT); ch.preview = false;
    save(); return c.json({ ok: true });
  } catch (e) { return fail(c, e); }
});

// 業務アプリを同じ窓口から見せる (/live = 確定版、/preview = 作業中)
async function proxy(c, port, prefix) {
  const url = new URL(c.req.url);
  const path = url.pathname.slice(prefix.length) || '/';
  try {
    const res = await fetch(`http://127.0.0.1:${port}${path}${url.search}`, { method: c.req.method, headers: { 'content-type': c.req.header('content-type') || 'application/json' }, body: ['GET', 'HEAD'].includes(c.req.method) ? undefined : await c.req.text() });
    return new Response(await res.arrayBuffer(), { status: res.status, headers: { 'content-type': res.headers.get('content-type') || 'text/plain', 'cache-control': 'no-store' } });
  } catch { return c.html('<p style="font-family:sans-serif;padding:16px;color:#706d65">アプリはまだ動いていません。</p>', 503); }
}
app.all('/live/*', (c) => proxy(c, LIVE_PORT, '/live'));
app.all('/preview/*', (c) => proxy(c, PREVIEW_PORT, '/preview'));

app.get('/', (c) => { c.header('cache-control', 'no-store'); return c.html(readFileSync(at('factory', 'public', 'index.html'), 'utf8')); });

await startApp(at('app'), LIVE_PORT);
const live = state.changes.find((x) => ['検証に合格', '検証で不合格'].includes(x.status));
if (live && existsSync(wsDir(live))) { try { await startApp(wsDir(live), PREVIEW_PORT); } catch { /* 作業中のアプリが壊れていても本体は動かす */ } }
serve({ fetch: app.fetch, port: PORT, hostname: '127.0.0.1' }, () => console.log(`Promise Factory: http://127.0.0.1:${PORT}`));
