// Promise Factory の入口 (Cloudflare Workers + Hono)。
// 関所は、本体と同じ Rust のコード (gate/) を WASM にしたもの。ここでは判定だけを行い、状態は持たない。
import { Hono } from 'hono';
import gateModule from './gate.wasm';

const gate = new WebAssembly.Instance(gateModule, {}).exports;
const ST = ['planning', 'needsInfo', 'awaitingPlan', 'escalated', 'building', 'passed', 'failed', 'confirmed', 'discarded', 'errored'];
const KINDS = ['planReady', 'approvePlan', 'adminApprove', 'adminReject', 'verified', 'repair', 'injectFault', 'confirm', 'discard', 'error'];
const ROLES = ['admin', 'employee', 'system'];
const n = (b) => (b ? 1 : 0);

const app = new Hono();

app.get('/gate', (c) => c.json({ name: 'promise-factory-edge', gate: 'pf-gate (Rust → WASM)', statuses: ST, events: KINDS, roles: ROLES }));

// その役割が、その状態で、その出来事を起こしてよいか。よければ次の状態を返す
app.post('/gate/advance', async (c) => {
  const b = await c.req.json().catch(() => null);
  const s = b?.state; const e = b?.event;
  const si = ST.indexOf(s?.status); const ki = KINDS.indexOf(e?.kind); const ri = ROLES.indexOf(b?.role);
  if (si < 0 || ki < 0 || ri < 0 || !Number.isInteger(s.repairs) || s.repairs < 0 || s.repairs > 255) return c.json({ error: '状態・出来事・役割のどれかが読めません' }, 400);
  if (!gate.pf_may(ri, ki, n(e.a), n(e.b))) return c.json({ allowed: false, reason: 'この役割には、この操作をする権限がありません' }, 403);
  const r = gate.pf_step(si, s.repairs, n(s.adminApproved), n(s.lastVerifyPass), ki, n(e.a), n(e.b));
  if (r < 0) return c.json({ allowed: false, reason: '今の状態では、この操作はできません' }, 409);
  return c.json({ allowed: true, state: { status: ST[r & 255], repairs: (r >> 8) & 255, adminApproved: Boolean((r >> 16) & 1), lastVerifyPass: Boolean((r >> 17) & 1) } });
});

// その数値の変更を、現場で確定してよいか
app.post('/gate/change', async (c) => {
  const b = await c.req.json().catch(() => null);
  if (!b || typeof b.fieldMayChange !== 'boolean') return c.json({ error: 'fieldMayChange が要ります' }, 400);
  const range = Array.isArray(b.range) ? b.range : null; const has = Number.isInteger(b.value) && b.value >= 0;
  const ok = gate.pf_gate_change(n(b.fieldMayChange), n(range), BigInt(range?.[0] ?? 0), BigInt(range?.[1] ?? 0), n(has), BigInt(has ? b.value : 0));
  return c.json({ allowed: Boolean(ok) });
});

// ================= 本番の入口 =================
// 変更への操作は、本体に届く前にここで関所を通す。通らない操作は本体まで行かない (本体でも同じ関所をもう一度通る)。
// それ以外の要求は、そのまま本体 (Tunnel の先) へ渡す。判定に必要な情報が取れないときは止めずに本体へ渡し、本体の関所に任せる。
const ACTIONS = { approve: 1, 'admin-approve': 2, 'admin-reject': 3, repair: 5, fault: 6, confirm: 7, discard: 8 };

function toOrigin(req, env, path) {
  const url = new URL(req.url);
  if (path) { url.pathname = path; url.search = ''; }
  if (env.ORIGIN) { const o = new URL(env.ORIGIN); url.protocol = o.protocol; url.host = o.host; } // 手元の確認用
  return url;
}

async function precheck(req, env) {
  const m = new URL(req.url).pathname.match(/^\/api\/p\/([^/]+)\/changes\/([^/]+)\/([a-z-]+)$/);
  if (req.method !== 'POST' || !m || !(m[3] in ACTIONS)) return null;
  const res = await fetch(toOrigin(req, env, `/api/p/${m[1]}/state`), { headers: req.headers });
  if (!res.ok) return null;
  const s = await res.json();
  const ch = (s.changes || []).find((x) => x.id === m[2]); const ri = ROLES.indexOf(s.me?.role); const si = ST.indexOf(ch?.life?.status);
  if (!ch || ri < 0 || si < 0) return null;
  const k = ACTIONS[m[3]];
  if (!gate.pf_may(ri, k, 1, 0)) return 'この操作をする権限がありません';
  if (gate.pf_step(si, ch.life.repairs, n(ch.life.adminApproved), n(ch.life.lastVerifyPass), k, 1, 0) < 0) return '今の状態ではこの操作はできません';
  return null;
}

app.all('*', async (c) => {
  const req = c.req.raw; let checked = 'pass';
  try {
    const why = await precheck(req.clone(), c.env);
    if (why) return c.json({ error: why }, 400, { 'x-pf-gate': 'edge' });
  } catch (e) { checked = 'skipped'; }
  const res = await fetch(new Request(toOrigin(req, c.env), req));
  const out = new Response(res.body, res);
  out.headers.set('x-pf-edge', `promise-factory-edge; gate=${checked}`);
  return out;
});

export default app;
