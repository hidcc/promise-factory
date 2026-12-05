// WASM にした関所が、Lean の書き出した表 (proofs/transitions.json) と全件一致することを確かめる
import { readFileSync } from 'node:fs';
const here = new URL('.', import.meta.url).pathname;
const wasm = readFileSync(process.argv[2] || here + 'target/wasm32-unknown-unknown/release/pf_gate.wasm');
const { instance } = await WebAssembly.instantiate(wasm, {});
const g = instance.exports;
const t = JSON.parse(readFileSync(here + '../proofs/transitions.json', 'utf8'));
const ST = ['planning', 'needsInfo', 'awaitingPlan', 'escalated', 'building', 'passed', 'failed', 'confirmed', 'discarded', 'errored'];
const KINDS = ['planReady', 'approvePlan', 'adminApprove', 'adminReject', 'verified', 'repair', 'injectFault', 'confirm', 'discard', 'error'];
const ROLES = ['admin', 'employee', 'system'];
const n = (b) => (b ? 1 : 0);
let bad = 0;
for (const row of t.transitions) {
  const f = row.from; const e = row.event;
  const r = g.pf_step(ST.indexOf(f.status), f.repairs, n(f.adminApproved), n(f.lastVerifyPass), KINDS.indexOf(e.kind), n(e.a), n(e.b));
  const got = r < 0 ? null : { status: ST[r & 255], repairs: (r >> 8) & 255, adminApproved: Boolean((r >> 16) & 1), lastVerifyPass: Boolean((r >> 17) & 1) };
  if (JSON.stringify(got) !== JSON.stringify(row.to)) { bad++; if (bad < 5) console.error('遷移が違います', JSON.stringify(row), JSON.stringify(got)); }
}
for (const p of t.permissions) if (Boolean(g.pf_may(ROLES.indexOf(p.role), KINDS.indexOf(p.event), 1, 1)) !== p.allowed) { bad++; console.error('権限が違います', JSON.stringify(p)); }
for (const x of t.gate) {
  const got = g.pf_gate_change(n(x.fieldMayChange), n(x.range), BigInt(x.range?.[0] ?? 0), BigInt(x.range?.[1] ?? 0), n(x.value !== null), BigInt(x.value ?? 0));
  if (Boolean(got) !== x.allowed) { bad++; console.error('範囲の判定が違います', JSON.stringify(x)); }
}
console.log(`WASM と Lean の表: ${t.transitions.length} 遷移 / ${t.permissions.length} 権限 / ${t.gate.length} 範囲の判定、不一致 ${bad}`);
process.exit(bad ? 1 : 0);
