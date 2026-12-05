from gen import *
def tbl(head, rows):
    return '<table class="spec"><thead><tr>' + ''.join(f'<th>{x}</th>' for x in head) + '</tr></thead><tbody>' + ''.join('<tr>' + ''.join(f'<td>{x}</td>' for x in r) + '</tr>' for r in rows) + '</tbody></table>'
A = tbl(['層', '中身', '技術的な詳細'], [
 ['入口', 'Cloudflare Access + Tunnel', 'Access は self-hosted アプリ (セッション 24 時間)。Tunnel は名前つきトンネルを cloudflared の systemd ユーザーユニットで常駐し、<code>127.0.0.1:4200</code> へ中継。DNS は Access を作った後に向けた'],
 ['本体', 'Rust / axum 0.7', 'tokio、sqlx 0.8 (PostgreSQL)、reqwest 0.12 (rustls)。<code>cf-access-jwt-assertion</code> を jsonwebtoken 9 で検証 (RS256、aud と iss を照合、公開鍵は <code>/cdn-cgi/access/certs</code> を 1 時間保持)。見出しのメールだけは信じない'],
 ['関所', '<code>server/src/lifecycle.rs</code>', '状態 10・出来事 10 種・役割 3 の純粋関数 <code>step</code> / <code>may</code> / <code>gate_change</code>。画面からの操作はすべて <code>advance(状態, 役割, 出来事)</code> を通り、通らない操作は 400 で断る'],
 ['AI の係', 'Claude CLI (<code>claude -p</code>、sonnet)', '<code>trait Agent { CARD; Brief; Report }</code> で係ごとに入力と出力の型を分ける。道具を持つのは改修係だけ (Read / Edit / Write / Glob / Grep、作業フォルダ内)。計画係には「誰が変えてよいか」を渡さない'],
 ['実行係', '<code>server/src/runner.rs</code>', '確認例は HTTP の手順 (method・path・body・期待する status と body の部分一致)。検証用のアプリを別の番号で起動して実行する。番号はプロジェクトごとに 確定版 +1・作業中 +2・検証用 +3'],
 ['記録', 'PostgreSQL 16 (docker)', '表は users / projects / promises / changes / events / agent_runs の 6 つ。約束と変更の中身は jsonb。同じ内容を <code>data/projects/&lt;id&gt;/notebook/</code> に md と json で書き出す'],
 ['証明', 'Lean 4.36.0 (Mathlib なし)', '定理 14 本。頼る公理は propext と Quot.sound だけで sorry なし。<code>lake exe export</code> が 2,400 遷移・30 権限・28 範囲判定の表を書き出し、<code>cargo test</code> が Rust の実装と全件一致を確かめる'],
 ['弱いところ', '—', 'PC 1 台に載っている / 業務アプリの隔離はフォルダとプロセスだけ / Rust の実装は表の一致で確かめていて、実装そのものの証明ではない / 「承認段階の追加」など範囲の分類の一部は AI の読み取りに頼る'],
])
B = tbl(['今日入れたもの', '状態', '技術的な詳細'], [
 ['入口を Workers に', '本番', '<code>edge/</code> (Workers + Hono) を Access の後ろ・Tunnel の前のルートに配備。変更への操作 (承認・直し・確定など) は、本体の状態を読んで関所の WASM で判定し、通らないものは本体に届く前に 400 で断る (<code>x-pf-gate: edge</code>)。それ以外はそのまま本体へ中継する。判定に要る情報が取れないときは止めずに本体の関所に任せる'],
 ['関所を 1 つのコードに', '本番', '<code>gate/</code> (pf-gate)。本体は native、Workers は wasm32 で、同じ Rust の関数を使う。WASM も Lean の表 2,400 遷移・30 権限・28 範囲判定と全件一致 (<code>node gate/test-wasm.mjs</code>)'],
 ['変更ごとの隔離環境', '本番 (Docker)', '未確定のコード (作業中の見本と検証用) は <code>docker run --rm --read-only --cap-drop ALL --security-opt no-new-privileges --memory 256m --pids-limit 128 --user 1000:1000</code> で起動し、作業フォルダは読み取り専用で渡す。ネットワークはホストと共有のままで、外向きの通信は止めていない。確定版は直接起動'],
 ['変更 1 件 = Pull Request 1 本', '本番 (デモのプロジェクト)', '確定のたびに <code>change/&lt;番号&gt;</code> の枝を作り、顧客役のリポジトリへ push して PR を開き、main へ合流して版の札を付ける。コミット文に頼んだ人・確定した人・変えた約束・検証結果を入れる'],
 ['AI の係を API で', '本番', 'OpenAI の API (<code>/v1/responses</code>、既定は <code>gpt-6.2-sol</code>、<code>PF_OPENAI_MODEL</code> と <code>PF_OPENAI_EFFORT</code> で変更)。改修係の道具は、作業フォルダの中だけを読み書きできる 3 つ (一覧・読む・書く) を本体が用意し、続きは <code>previous_response_id</code> でつなぐ。<code>OPENAI_API_KEY</code> が無ければ Claude CLI に戻る。読み込み 41 秒・計画 7〜14 秒・改修 17〜18 秒 (試験用の本体で実測)'],
 ['工程 3 段・画面・証明の型・自動検査', '本番', '「頼む → AI が直して確かめる → 確定」。証明は 3 つの型。push のたびに 証明 → 表の差分なし → Rust → WASM の一致を検査'],
 ['まだのこと', '—', '画面と API の本体・DB は Linux PC のまま / 隔離環境の外向き通信の遮断 / Aeneas による実装の証明 / SSO / Slack・Teams'],
])
C = tbl(['部品', '今', '理想', '理由と条件'], [
 ['動かす場所', 'Linux PC 1 台', '変更ごとの隔離環境 (Cloudflare Containers など)。機密の強い会社は自社内の実行機', 'AI が直すコードと確認例の実行を、変更 1 件ごとに使い捨ての環境へ。PC が止まっても止まらない'],
 ['画面と API', 'axum', 'Workers + Hono。関所は今の Rust を WASM にして載せる', '関所の定義を 1 つに保ったまま入口を端に置ける。関所は純粋関数なので WASM 化の障害は小さい (未検証)'],
 ['AI の係', 'OpenAI の API を本体から直接呼ぶ。道具は 3 つ', '係ごとに入力・出力・時間・費用を記録し、係ごとにモデルを選ぶ。待ち行列を通して並べて動かす', '費用の見える化と、複数の変更を同時に進めるため'],
 ['記録', 'docker の PostgreSQL', '管理された PostgreSQL (Workers からは Hyperdrive)。会社ごとに分離。証拠のファイルは R2', '会社をまたいで見えないことを DB の側で保証する'],
 ['変更の出口', 'フォルダの写しを入れ替える', '顧客の GitHub に変更 1 件 = Pull Request 1 本', '確定の記録がそのまま開発側の履歴になる。顧客の既存のテストも一緒に走らせる'],
 ['証明', 'Lean の模型 + 表の全件一致', 'Aeneas で Rust の関所を Lean に機械抽出し、実装そのものを証明', '「模型と実装が同じか」をテストではなく証明にする。Aeneas が扱えるのは Rust の一部で、今のコードがそのまま通るかは未検証'],
 ['本人確認と役割', 'Access のメール + 自前の利用者表', '会社の SSO のグループを役割に対応づける', '管理者・従業員の出し分けを、会社の既存の名簿に合わせる'],
 ['依頼の入口', 'ブラウザ', 'Slack / Teams からも頼める', '現場の人が普段いる場所で頼めるようにする'],
])
CSS = '''
  h2.sec { font-family: var(--font-display); font-size: 20px; margin: 48px 0 6px; }
  p.sec { font-size: 13px; color: var(--color-neutral); margin: 0 0 16px; line-height: 1.7; }
  table.spec { width: 1240px; max-width: 100%; border-collapse: collapse; margin: 20px 0 8px; font-size: 13px; line-height: 1.75; }
  table.spec th { text-align: left; font-family: var(--font-mono); font-size: 11px; color: var(--color-muted); border-bottom: 1px solid var(--color-rule-2); padding: 6px 10px; }
  table.spec td { vertical-align: top; border-bottom: 1px solid var(--color-rule); padding: 8px 10px; }
  table.spec td:first-child { white-space: nowrap; font-weight: 600; }
  table.spec code { font-family: var(--font-mono); font-size: 12px; background: var(--color-paper-2); padding: 1px 4px; border-radius: 4px; }
  .back { font-size: 13px; }
'''
body = '<p class="back"><a href="./">← Promise Factory に戻る</a></p>'
for k, det in (('a', A), ('b', B), ('c', C)):
    t, l, f = D[k]
    body += f'<h2 class="sec">{"①②③"["abc".index(k)]} {t}</h2><p class="sec">{l}</p>' + f() + LEG + det
body += FOOT
out = page('Promise Factory の構成 — 今・今日・理想', '同じ部品を 3 つの時点で並べた図と、その技術的な詳細。理想の構成は案で、まだ確かめていない点を表に書いた。', body).replace('</style>', CSS + '</style>', 1)
open('stack.src.html', 'w').write(out)
