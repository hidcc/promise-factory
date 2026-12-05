import gen, all as ja, re
from gen import *
TR = {
'管理者・従業員':'Admin / Employee','本人確認 (メール)':'identity (email)','rust 本体・JWT 検証':'rust core · jwt check','AI の係 ×4':'AI agents ×4','読み込み・計画・改修・説明':'read · plan · build · explain',
'業務アプリ':'Business app','確定版 / 作業中 / 検証用':'live / preview / check','関所':'Gate','lifecycle.rs・ai ではない':'lifecycle.rs · not ai','docker・正本':'docker · source of truth','実行係':'Runner','runner.rs・合否を決める':'runner.rs · decides pass/fail',
'定理 14 本':'14 theorems','遷移表':'Transition table','2,400 遷移の json':'2,400 transitions (json)','コードを直す':'edits code','遷移を検査':'checks transition','結果を記録':'stores results','確認例を実行':'runs check cases',
'Linux PC (Ubuntu 26.04・systemd)':'Linux PC (Ubuntu 26.04 · systemd)','push で起動':'on push','失敗なら赤':'red on failure','状態を配る':'serves state','同じ画面内':'same UI','見本を見る':'sees preview',
'new・lake build + cargo test':'new · lake build + cargo test','証明の型 3 つ':'3 proof schemas','new・machine / roles / gate':'new · machine / roles / gate','画面 (3 段)':'UI (3 steps)','new・頼む→確かめる→確定':'new · request→verify→confirm',
'構成図ページ':'Architecture page','new・/stack':'new · /stack','審査員の入口':'Judge access','new・access に追加':'new · added to access',
'変更ごとの隔離環境 (Cloudflare Containers)':'Sandbox per change (Cloudflare Containers)','証明':'Proofs','顧客の GitHub':"Customer's GitHub",'依頼を積む':'enqueue','1 変更 = 1 環境':'1 change = 1 sandbox','確定で PR':'PR on confirm',
'結果・証拠':'results · evidence','Rust を抽出':'extract Rust','実装を証明':'prove the code','browser / slack / teams':'browser / slack / teams','会社の sso・役割':'company sso · roles','画面と api':'ui and api','変更の待ち行列':'change queue',
'係ごとの agent・道具を制限':'agent per role · limited tools','業務アプリの写し':'Copy of the app','顧客の言語を問わない':'any language','変更 1 件 = 1 本':'one per change','顧客の test も実行':"runs customer's tests too",'関所 (WASM)':'Gate (WASM)','rust・workers 内':'rust · inside workers',
'会社ごとに分離・証拠は r2':'per-tenant · evidence in r2','記録係':'Librarian','監査の記録・署名つき':'audit log · signed','約束の確認例・ai ではない':'promise checks · not ai','rust → lean の機械抽出':'rust → lean extraction','実装そのものを証明':'proves the real code',
}
def tr(s): return TR.get(s, s)
_node, _group, _h, _v = gen.node, gen.group, gen.h, gen.v
def en_on():
    gen.node = lambda c, r, icon, name, role, dark=False: _node(c, r, icon, tr(name), tr(role), dark)
    gen.group = lambda cls, c0, c1, r0, r1, icon, label, dk=None: _group(cls, c0, c1, r0, r1, icon, tr(label), dk)
    gen.h = lambda c0, c1, r, cls='n', label='': _h(c0, c1, r, cls, tr(label))
    gen.v = lambda c, r0, r1, cls='n', label='': _v(c, r0, r1, cls, tr(label))
def en_off(): gen.node, gen.group, gen.h, gen.v = _node, _group, _h, _v
tbl = ja.tbl
A = tbl(['Layer', 'What', 'Technical detail'], [
 ['Entry', 'Cloudflare Access + Tunnel', 'Self-hosted Access app (24 h session). A named tunnel runs as a systemd user unit and forwards to <code>127.0.0.1:4200</code>.'],
 ['Core', 'Rust / axum 0.7', 'tokio, sqlx 0.8, reqwest 0.12 (rustls). Verifies <code>cf-access-jwt-assertion</code> with jsonwebtoken 9 (RS256, aud and iss checked, keys cached for 1 h). The email header alone is never trusted.'],
 ['Gate', '<code>server/src/lifecycle.rs</code>', 'Pure functions <code>step</code> / <code>may</code> / <code>gate_change</code> over 10 states, 10 event kinds, 3 roles. Every UI action goes through them.'],
 ['AI agents', 'Claude CLI (<code>claude -p</code>, sonnet)', '<code>trait Agent { CARD; Brief; Report }</code> gives each role its own input and output type. Only the Builder has tools (Read / Edit / Write / Glob / Grep in its workspace). The Planner never sees who may change what.'],
 ['Runner', '<code>server/src/runner.rs</code>', 'Check cases are HTTP steps with expected status and partial body match, run against a separate copy of the app. Ports per project: live +1, preview +2, check +3.'],
 ['Records', 'PostgreSQL 16 (docker)', 'Six tables: users, projects, promises, changes, events, agent_runs. Also exported as md and json under <code>data/projects/&lt;id&gt;/notebook/</code>.'],
 ['Proofs', 'Lean 4.36.0 (no Mathlib)', '14 theorems, only propext and Quot.sound, no sorry. <code>lake exe export</code> writes 2,400 transitions, 30 permissions, 28 gate rows; <code>cargo test</code> checks the Rust code matches all of them.'],
 ['Weak points', '—', 'Runs on one PC / app isolation is only folders and processes / the Rust code is checked against the table, not proved itself / some scope classification still relies on the AI reading the request.'],
])
B = tbl(['Today', 'Status', 'Technical detail'], [
 ['Three-step flow', 'done', 'Request → AI changes and verifies → Confirm. An in-scope plan proceeds as the requester\'s own approval (<code>ApprovePlan</code>) and runs straight through build and verification. The plan is reviewed next to the results before confirming. The Lean model is unchanged.'],
 ['Less text on screen', 'done', 'One-line verdict first. Passed promises are folded; only failures are open. Notes, log and diff sit under "Details".'],
 ['Uniform proofs', 'done', 'Three schemas only: step properties by <code>machine</code>, invariants via <code>Invariant I</code> and <code>Invariant.holds</code>, permissions by <code>roles</code>; numeric gate by <code>gate</code>.'],
 ['Check on every push', 'done (GitHub Actions)', '<code>lake build</code> → <code>lake exe export</code> → no diff in the table → <code>cargo test</code>.'],
 ['Architecture page', 'done', 'Served at <code>/stack</code>. Logos and fonts are embedded; no outside requests.'],
 ['Judge access', 'waiting for the owner', 'Add judges to the Access policy. New sign-ins are registered as employees.'],
])
C = tbl(['Part', 'Now', 'Ideal', 'Why / caveat'], [
 ['Where it runs', 'One Linux PC', 'A disposable sandbox per change (e.g. Cloudflare Containers), or a runner inside the customer network', 'AI edits and check runs are isolated per change, and nothing depends on one PC.'],
 ['UI and API', 'axum', 'Workers + Hono, with today\'s Rust gate compiled to WASM', 'One gate definition at the edge. The gate is pure, so WASM should be easy (not verified).'],
 ['AI agents', 'Claude CLI subprocess', 'Claude API, tools and visible data limited per role', 'No CLI settings leaking in; per-role cost and timing records.'],
 ['Records', 'PostgreSQL in docker', 'Managed PostgreSQL (Hyperdrive from Workers), separated per company; evidence files in R2', 'Tenant isolation guaranteed by the database.'],
 ['Change output', 'Swap a folder copy', 'One Pull Request per change in the customer\'s GitHub', 'The confirmation record becomes development history; the customer\'s own tests run too.'],
 ['Proofs', 'Lean model + full table match', 'Extract the Rust gate to Lean with Aeneas and prove the code itself', 'Turns "model equals code" from a test into a proof. Aeneas supports a subset of Rust; not verified for this code.'],
 ['Identity and roles', 'Access email + own user table', 'Map company SSO groups to roles', 'Follows the company\'s existing directory.'],
 ['Where to ask', 'Browser', 'Slack / Teams as well', 'People can ask where they already work.'],
])
EN_D = {'a': ('Now', 'What runs today: the Rust core on a Linux PC, Cloudflare as entry and lock.'), 'b': ('After today', 'Today\'s additions (new) on top of the current stack.'), 'c': ('Ideal', 'No single PC: each change is built in its own sandbox and returned as a PR.')}
LEG_EN = '<div class="legend"><span><span class="sw"></span>request path</span><span><span class="sw n"></span>internal</span><span><span class="sw n dash"></span>dev / checks</span></div>'
def section(lang):
    out = ''
    for i, k in enumerate('abc'):
        t, l, f = D[k]
        if lang == 'en': en_on(); t, l = EN_D[k]
        fig = f(); en_off()
        out += f'<h2 class="sec">{"①②③"[i]} {t}</h2><p class="sec">{l}</p>' + fig + (LEG_EN if lang == 'en' else LEG) + {'ja': (ja.A, ja.B, ja.C), 'en': (A, B, C)}[lang][i]
    return f'<div data-l="{lang}">{out}</div>'
# gen の a/b/c は gen.node などをモジュール経由で引くようにする
src = open('gen.py').read()
CSS = ja.CSS + '''
  html[data-lang="ja"] [data-l="en"], html[data-lang="en"] [data-l="ja"] { display: none; }
  .bar { display: flex; justify-content: space-between; align-items: center; font-size: 13px; }
  .lang button { font: inherit; border: 1px solid var(--color-rule-2); background: transparent; color: var(--color-ink); padding: 4px 12px; cursor: pointer; }
  .lang button[aria-pressed="true"] { background: var(--color-ink); color: var(--color-paper); }
'''
JS = '''<script>
const L = localStorage.getItem('pf-lang') || 'ja';
function setL(l) { document.documentElement.dataset.lang = l; document.documentElement.lang = l; localStorage.setItem('pf-lang', l); document.querySelectorAll('.lang button').forEach((b) => b.setAttribute('aria-pressed', b.dataset.lang === l)); }
document.querySelectorAll('.lang button').forEach((b) => b.addEventListener('click', () => setL(b.dataset.lang))); setL(L);
</script>'''
body = '<div class="bar"><a href="./">← Promise Factory</a><span class="lang"><button data-lang="ja">JP</button><button data-lang="en">EN</button></span></div>' + section('ja') + section('en') + FOOT
out = page('Promise Factory — Architecture / 構成', '今・今日・理想の 3 枚。Now, after today, and the ideal.', body).replace('</style>', CSS + '</style>', 1).replace('</body>', JS + '</body>')
open('stack.src.html', 'w').write(out)
