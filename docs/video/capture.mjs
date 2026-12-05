// 実際に押して進める通しを撮る (見えるカーソルつき)。試験用の本体 14300、英語の表示
import { chromium } from 'playwright';
import fs from 'fs';
const OUT = '/home/hiden/dev/promise-factory-video/v5'; const B = 'http://127.0.0.1:14300';
const state = async () => (await fetch(`${B}/api/p/crm/state`)).json();
const b = await chromium.launch();
const ctx = await b.newContext({ viewport: { width: 1440, height: 810 }, deviceScaleFactor: 2, recordVideo: { dir: OUT + '/raw', size: { width: 1920, height: 1080 } } });
await ctx.addInitScript(() => { localStorage.setItem('pf-lang', 'en'); localStorage.pfPid = 'crm';
  addEventListener('DOMContentLoaded', () => { if (window.top !== window) return; const c = document.createElement('div'); c.id = 'fakecur';
    c.innerHTML = '<svg width="26" height="26" viewBox="0 0 24 24"><path d="M4 2l15 9-6.500 1.500L16 20l-3 1.500-3.500-7.500L5 18z" fill="#111" stroke="#fff" stroke-width="1.500" stroke-linejoin="round"/></svg>';
    c.style.cssText = 'position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;transform:translate(700px,400px);transition:transform .55s cubic-bezier(.3,.7,.2,1);filter:drop-shadow(0 2px 3px rgba(0,0,0,.35))';
    document.body.appendChild(c); const pos = JSON.parse(sessionStorage.cur || '[700,400]'); c.style.transform = `translate(${pos[0]}px,${pos[1]}px)`;
    addEventListener('mousemove', (e) => { c.style.transform = `translate(${e.clientX - 4}px,${e.clientY - 2}px)`; sessionStorage.cur = JSON.stringify([e.clientX - 4, e.clientY - 2]); }, true);
    addEventListener('mousedown', (e) => { const r = document.createElement('div'); r.style.cssText = `position:fixed;left:${e.clientX - 22}px;top:${e.clientY - 22}px;width:44px;height:44px;border-radius:50%;border:3px solid #0b6bcb;background:rgba(11,107,203,.18);z-index:2147483646;pointer-events:none;transition:all .5s ease-out`; document.body.appendChild(r); requestAnimationFrame(() => { r.style.transform = 'scale(1.9)'; r.style.opacity = '0'; }); setTimeout(() => r.remove(), 600); }, true); }); });
const p = await ctx.newPage(); const t0 = Date.now(); const marks = [];
const mark = (name, extra = {}) => { marks.push({ name, t: (Date.now() - t0) / 1000, ...extra }); fs.writeFileSync(OUT + '/marks.json', JSON.stringify(marks, null, 1)); console.log(name, marks.at(-1).t.toFixed(1), JSON.stringify(extra)); };
const w = (ms) => p.waitForTimeout(ms);
const idle = async () => { for (let i = 0; i < 1500; i++) { await w(1500); if (!(await state()).job) return; } };
const click = async (sel, name) => { const l = p.locator(sel).first(); await l.scrollIntoViewIfNeeded(); await w(300); const bx = await l.boundingBox(); const x = bx.x + bx.width / 2, y = bx.y + bx.height / 2;
  await p.mouse.move(x, y); await w(800); mark(name, { x, y }); await p.mouse.down(); await w(90); await p.mouse.up(); await w(500); };
const nav = async (id, name) => { const sel = `#nav a[href="#/${id}"]`; if (await p.locator(sel).count()) await click(sel, name); else { await p.evaluate((h) => { location.hash = h; }, '#/' + id); mark(name, {}); } await w(900); };
const box = async (sel, name) => { const bx = await p.locator(sel).first().boundingBox(); mark(name, bx || {}); };
await p.goto(B + '/#/setup'); await w(3000); mark('start');
await click('[data-act=ingest]', 'click-ingest'); await w(1200); await nav('floor', 'nav-floor1'); await p.locator('svg.floor').scrollIntoViewIfNeeded(); await box('svg.floor', 'graph1'); await idle(); mark('ingest-done');
await nav('setup', 'nav-setup'); await w(2500); await p.mouse.wheel(0, 260); await w(1800); mark('review'); await p.mouse.wheel(0, -260); await w(500);
await click('[data-act=accept]', 'click-accept'); await w(2200);
await nav('growth', 'nav-growth'); await w(2200); await click('[data-act=propose]', 'click-propose'); await idle(); mark('propose-done'); await w(1200);
const ad = p.locator('[data-act=adopt]').first(); await ad.scrollIntoViewIfNeeded(); await w(2600); mark('proposal-shown'); await click('[data-act=adopt]', 'click-adopt'); await w(1800);
await nav('floor', 'nav-floor2'); await p.locator('svg.floor').evaluate((e) => e.scrollIntoView({ block: 'start' })); await p.mouse.wheel(0, -60); await w(500); await box('svg.floor', 'graph2'); mark('build-start'); await idle(); mark('build-done'); await w(1500);
let s = await state(); const ch = s.changes.at(-1); console.log('change', ch.id, ch.status, JSON.stringify(ch.safety));
await nav('changes', 'nav-changes'); if (!/changes\/C/.test(p.url())) { const row = p.locator(`a[href="#/changes/${ch.id}"]`); if (await row.count()) await click(`a[href="#/changes/${ch.id}"]`, 'click-change'); else await p.evaluate((h) => { location.hash = h; }, '#/changes/' + ch.id); }
await w(2800); mark('change-shown'); await p.mouse.wheel(0, 420); await w(2200); mark('change-scrolled'); await p.mouse.wheel(0, -420); await w(600);
if (await p.locator('[data-act=confirm]:not([disabled])').count()) { await click('[data-act=confirm]', 'click-confirm'); await idle(); await w(2500); mark('confirmed'); } else { console.log('NOT PASSED'); mark('confirmed'); }
await nav('growth', 'nav-growth2'); await w(1800); await click('[data-act=advance]', 'click-advance'); await idle(); mark('advance-done'); await w(1500);
const oc = p.locator('text=/Outcome promise/i').first(); if (await oc.count()) await oc.scrollIntoViewIfNeeded(); await w(4500); mark('outcome');
await nav('app', 'nav-app'); await w(5500); mark('end');
fs.writeFileSync(OUT + '/final-state.json', JSON.stringify(await state()));
await ctx.close(); await b.close(); console.log('DONE');
