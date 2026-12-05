import re, sys, html
T = open('/home/hiden/.claude/skills/stack-diagram/assets/template.html').read()
CX = [110 + 170 * i for i in range(7)]
RY = [120, 350, 580]
W = 1240
def node(c, r, icon, name, role, dark=False):
    return f'<div class="node" style="left:{CX[c]-66}px;top:{RY[r]}px"><div class="tile{" dark" if dark else ""}"><img src="%%ICON_{icon}%%" alt=""></div><div class="name"><span>{name}</span></div><div class="role"><span>{role}</span></div></div>'
def group(cls, c0, c1, r0, r1, icon, label, dk=None):
    l = CX[c0] - 80; t = RY[r0] - 60; w = CX[c1] + 80 - l; h = RY[r1] + 150 - t
    img = f'<img class="lt" src="%%ICON_{icon}%%" alt=""><img class="dk" src="%%ICON_{dk}%%" alt="">' if dk else f'<img src="%%ICON_{icon}%%" alt="">'
    return f'<div class="group {cls}" style="left:{l}px; top:{t}px; width:{w}px; height:{h}px;"><div class="g-label">{img}{label}</div></div>'
def h(c0, c1, r, cls='n', label=''):
    y = RY[r] + 30
    x0, x1 = (CX[c0] + 36, CX[c1] - 36) if c1 > c0 else (CX[c0] - 36, CX[c1] + 36)
    s = f'<path class="{cls}" d="M{x0} {y} H{x1}" marker-end="url(#ar)"/>'
    if label: s += f'<text class="el{" a" if cls == "e" else ""}" x="{(x0+x1)//2}" y="{y-8}" text-anchor="middle">{label}</text>'
    return s
def v(c, r0, r1, cls='n', label=''):
    x = CX[c]
    y0, y1 = (RY[r0] + 106, RY[r1] - 6) if r1 > r0 else (RY[r0] - 6, RY[r1] + 106)
    s = f'<path class="{cls}" d="M{x} {y0} V{y1}" marker-end="url(#ar)"/>'
    if label: s += f'<text class="el" x="{x+10}" y="{(y0+y1)//2+4}">{label}</text>'
    return s
N = [0]
def canvas(rows, groups, edges, nodes):
    H = RY[rows - 1] + 190
    N[0] += 1; mid = f'ar{N[0]}'; edges = [x.replace('url(#ar)', f'url(#{mid})') for x in edges]
    return f'''<div class="scroller"><div class="canvas" style="width:{W}px;height:{H}px">
{''.join(groups)}
<svg class="edges" viewBox="0 0 {W} {H}" style="width:{W}px;height:{H}px" aria-hidden="true"><defs><marker id="{mid}" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="context-stroke"/></marker></defs>
{''.join(edges)}</svg>
{''.join(nodes)}
</div></div>'''

import sys
G = sys.modules[__name__]
def now(extra=False):
    g = [G.group('ga', 1, 2, 0, 0, 'cloudflare', 'Cloudflare'),
         G.group('gb', 3, 5, 0, 2 if extra else 1, 'ubuntu', 'Linux PC (Ubuntu 26.04・systemd)'),
         G.group('ga-nested', 1, 2, 1, 1, 'lean', 'proofs/')]
    e = [G.h(0, 1, 0, 'e', 'HTTPS'), G.h(1, 2, 0, 'e', 'JWT'), G.h(2, 3, 0, 'e', '127.0.0.1:4200'),
         G.h(3, 4, 0, 'n', 'claude -p'), G.h(4, 5, 0, 'n', 'コードを直す'),
         G.v(3, 0, 1, 'n', '遷移を検査'), G.h(3, 4, 1, 'n', 'sqlx'), G.h(5, 4, 1, 'n', '結果を記録'), G.v(5, 1, 0, 'n', '確認例を実行'),
         G.h(1, 2, 1, 'n dash', 'lake exe export'), G.h(2, 3, 1, 'n dash', 'cargo test')]
    n = [G.node(0, 0, 'user', '管理者・従業員', 'browser'),
         G.node(1, 0, 'cloudflare', 'Cloudflare Access', '本人確認 (メール)'),
         G.node(2, 0, 'cloudflare', 'Cloudflare Tunnel', 'cloudflared'),
         G.node(3, 0, 'rust', 'axum', 'rust 本体・JWT 検証'),
         G.node(4, 0, 'claude', 'AI の係 ×4', '読み込み・計画・改修・説明'),
         G.node(5, 0, 'nodejs', '業務アプリ', '確定版 / 作業中 / 検証用'),
         G.node(3, 1, 'gate', '関所', 'lifecycle.rs・ai ではない'),
         G.node(4, 1, 'postgresql', 'PostgreSQL 16', 'docker・正本'),
         G.node(5, 1, 'runner', '実行係', 'runner.rs・合否を決める'),
         G.node(1, 1, 'lean', 'Lean 4', '定理 14 本'),
         G.node(2, 1, 'table', '遷移表', '2,400 遷移の json'),
         G.node(0, 1, 'github', 'GitHub', 'private repo')]
    return g, e, n

def a():
    g, e, n = now(); e.append(G.h(0, 1, 1, 'n dash', 'git push')); return canvas(2, g, e, n)
def b():
    g = [G.group('ga', 1, 3, 0, 0, 'cloudflare', 'Cloudflare'),
         G.group('gb', 4, 6, 0, 2, 'ubuntu', 'Linux PC (Ubuntu 26.04・systemd)'),
         G.group('ga-nested', 1, 2, 1, 1, 'lean', 'proofs/')]
    e = [G.h(0, 1, 0, 'e', 'HTTPS'), G.h(1, 2, 0, 'e', 'JWT'), G.h(2, 3, 0, 'e', '通った操作だけ'), G.h(3, 4, 0, 'e', '127.0.0.1:4200'),
         G.h(4, 5, 0, 'n', '係ごとに依頼'), G.h(5, 6, 0, 'n', 'コードを直す'),
         G.v(4, 0, 1, 'n', '遷移を検査'), G.h(4, 5, 1, 'n', 'sqlx'), G.h(6, 5, 1, 'n', '結果を記録'), G.v(6, 1, 0, 'n', '確認例を実行'),
         G.v(4, 1, 2, 'n', '確定を記録'), G.h(4, 3, 2, 'n', '枝と PR'), G.h(4, 5, 2, 'n', '確定版を入替'),
         G.h(1, 2, 1, 'n dash', 'lake exe export'), G.h(2, 4, 1, 'n dash', 'cargo test'), G.v(2, 1, 0, 'n dash', 'WASM も一致'),
         G.v(1, 2, 1, 'n dash', 'lake build'), G.h(0, 1, 2, 'n dash', 'push で起動')]
    n = [G.node(0, 0, 'user', '管理者・従業員', 'browser'),
         G.node(1, 0, 'cloudflare', 'Cloudflare Access', '本人確認 (メール)'),
         G.node(2, 0, 'hono', 'Workers + Hono', 'new・関所 (WASM) で事前判定'),
         G.node(3, 0, 'cloudflare', 'Cloudflare Tunnel', 'cloudflared'),
         G.node(4, 0, 'rust', 'axum', 'rust 本体・JWT 検証'),
         G.node(5, 0, 'openai', 'AI の係 ×4', 'new・openai api (gpt-6.2-sol)'),
         G.node(6, 0, 'docker', '隔離環境', 'new・未確定のコードは docker'),
         G.node(4, 1, 'gate', '関所 (pf-gate)', 'new・native と wasm で同じ rust'),
         G.node(5, 1, 'postgresql', 'PostgreSQL 16', 'docker・正本'),
         G.node(6, 1, 'runner', '実行係', 'runner.rs・合否を決める'),
         G.node(1, 1, 'lean', 'Lean 4', '定理 14 本・型 3 つ'),
         G.node(2, 1, 'table', '遷移表', '2,400 遷移の json'),
         G.node(0, 2, 'github', 'GitHub', 'private repo'),
         G.node(1, 2, 'actions', 'GitHub Actions', 'new・証明 + rust + wasm'),
         G.node(3, 2, 'pr', 'Pull Request', 'new・変更 1 件 = 1 本'),
         G.node(4, 2, 'ledger', '記録係 (git)', 'new・枝 → main → 版の札'),
         G.node(5, 2, 'nodejs', '業務アプリ', '確定版')]
    return canvas(3, g, e, n)
def c():
    g = [G.group('ga', 1, 3, 0, 0, 'cloudflare', 'Cloudflare'),
         G.group('gb', 4, 5, 0, 1, 'sandbox', '変更ごとの隔離環境 (Cloudflare Containers)'),
         G.group('ga-nested', 0, 1, 1, 1, 'lean', '証明'),
         G.group('ga-nested', 6, 6, 0, 1, 'github', '顧客の GitHub', 'github_dark')]
    e = [G.h(0, 1, 0, 'e', 'HTTPS'), G.h(1, 2, 0, 'e', 'JWT'), G.h(2, 3, 0, 'e', '依頼を積む'), G.h(3, 4, 0, 'e', '1 変更 = 1 環境'),
         G.h(4, 5, 0, 'n', 'コードを直す'), G.v(5, 1, 0, 'n', '確認例を実行'), G.h(5, 6, 0, 'n', '確定で PR'), G.v(6, 0, 1, 'n dash', 'CI'),
         G.v(2, 0, 1, 'n', '遷移を検査'), G.h(2, 3, 1, 'n', 'Hyperdrive'), G.h(4, 3, 1, 'n', '結果・証拠'),
         G.h(2, 1, 1, 'n dash', 'Rust を抽出'), G.h(1, 0, 1, 'n dash', '実装を証明')]
    n = [G.node(0, 0, 'user', '管理者・従業員', 'browser / slack / teams'),
         G.node(1, 0, 'cloudflare', 'Cloudflare Access', '会社の sso・役割'),
         G.node(2, 0, 'hono', 'Workers + Hono', '画面と api'),
         G.node(3, 0, 'queue', 'Cloudflare Queues', '変更の待ち行列'),
         G.node(4, 0, 'openai', 'AI の係 (API)', '係ごとの記録・費用・モデルを選べる'),
         G.node(5, 0, 'sandbox', '業務アプリの写し', '顧客の言語を問わない'),
         G.node(6, 0, 'pr', 'Pull Request', '変更 1 件 = 1 本'),
         G.node(6, 1, 'actions', 'GitHub Actions', '顧客の test も実行'),
         G.node(2, 1, 'rust', '関所 (WASM)', 'rust・workers 内'),
         G.node(3, 1, 'postgresql', 'PostgreSQL', '会社ごとに分離・証拠は r2'),
         G.node(4, 1, 'ledger', '記録係', '監査の記録・署名つき'),
         G.node(5, 1, 'runner', '実行係', '約束の確認例・ai ではない'),
         G.node(1, 1, 'extract', 'Aeneas', 'rust → lean の機械抽出'),
         G.node(0, 1, 'lean', 'Lean 4', '実装そのものを証明')]
    return canvas(2, g, e, n)

LEG = '<div class="legend"><span><span class="sw"></span>利用者の要求の通り道</span><span><span class="sw n"></span>内部のつながり</span><span><span class="sw n dash"></span>開発・検査のとき</span></div>'
FOOT = '<div class="foot"><span>Promise Factory / 2026-12-05</span><span>icons: svgl / devicon / Lucide / leanprover (GitHub) · made with <a href="https://github.com/caru-ini/stack-diagram" target="_blank" rel="noopener">stack-diagram</a></span></div>'
def page(title, lede, body):
    t = T.replace('<html lang="en">', '<html lang="ja">').replace('<title><!-- TITLE --></title>', f'<title>{title}</title>')
    i = t.index('<body>'); head = t[:i]
    return head + f'<body>\n<div class="page">\n<header class="head"><div><div class="kicker">promise-factory / stack / 2026-12-05</div><h1>{title}</h1></div><p class="lede">{lede}</p></header>\n{body}\n</div>\n</body>\n</html>'
D = {'a': ('今の構成', 'いま動いている形。Rust の本体が Linux PC にあり、Cloudflare は入口と鍵。', a),
     'b': ('今日の構成 (本番)', '理想の構成のうち、費用のかからない部分を本番に入れた形。new が今日入れたもの。', b),
     'c': ('理想の構成', 'PC に頼らず、変更ごとに隔離した環境で直し、顧客の GitHub に PR で返す形。', c)}
if __name__ == '__main__':
    for k, (t, l, f) in D.items():
        open(f'{k}.src.html', 'w').write(page(f'Promise Factory — {t}', l, f() + LEG + FOOT))
