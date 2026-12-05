# Promise Factory

開発担当 (FDE) が残した文書を読み込むと、その会社専用の「安全に直せる土台」ができます。現場の非エンジニアは、その土台の上で、ふだんの言葉で社内ソフトを直せます。

動いているデモ: https://promise-7aec80b5.hidenori-lab.com/ (ログインなしで、ゲストとして入れます)

企画と要件は [docs/promise-factory.md](docs/promise-factory.md) にあります。

## デモ動画 / Demo video

90 秒のデモ動画です (英語)。下の画面でそのまま再生できます。

https://github.com/user-attachments/assets/92913ce9-5a2e-4369-bb8e-115fa1eea5de

動画のファイル: [フル HD 版](docs/video/promise-factory-demo.mp4) / [軽い版 (720p)](docs/video/promise-factory-demo-720p.mp4)

## 技術スタック / Tech stack

いま本番で動いている形です。入口は Cloudflare、本体は Rust (axum)、AI の係が 10・判定をする決まりの係が 7 です。
動く図は、デモの [/stack](https://promise-7aec80b5.hidenori-lab.com/stack) にあります (日本語 / 英語の切替つき)。

![Promise Factory の技術スタック図](docs/stack/stack-now-ja.png)

English:

![Promise Factory tech stack diagram](docs/stack/stack-now-en.png)

## 現在の構成 (2026-12-05 午後、Rust 版)

| 層 | 中身 |
|---|---|
| 本体 | Rust (axum)。`server/`。127.0.0.1:4200 |
| 記録 | PostgreSQL 16 (docker `promise-factory-pg`、127.0.0.1:5434)。ファイルにも書き出す (`data/projects/<id>/notebook/`) |
| 証明 | Lean 4。`proofs/` (進み方と関所の安全性。Rust とは遷移表の全件一致で突き合わせ) |
| 係 | 役割ごとに係を分け、進行役が順に仕事を渡す。1 つの係 = 1 つのファイル (`server/src/agents/`、構成は [server/src/agents/README.md](server/src/agents/README.md))。AI: 読み込み係・提案係・計画係・アーキテクト・DB エンジニア・バックエンドエンジニア・フロントエンドエンジニア・コードレビュアー・デバッガー・説明係。AI ではない: 進行役・照合係・関所・安全係・実行係・記録係・計測係・見張り係 |
| 画面 | `server/ui/index.html`。本番 / デモの切替、管理者 / 従業員の出し分け |
| 公開 | Cloudflare Tunnel + Access。本体も Access の署名 (JWT) を検証する (`server/src/access.rs`) |

起動は `systemctl --user restart promise-factory` (公開用)。手元だけで試すときは `server/.env` の
`PF_ACCESS_*` を外して `PF_DEV_USER` を足し、`./scripts/restart-rust.sh`。
`factory/` 以下の Node 版は最初の試作で、下の説明はその版のもの。

## 今の構成 (本番、2026-12-05)

図と技術的な詳細は、公開先の `/stack` (元は `docs/stack/`)。

| 部品 | 中身 | まだのこと |
|---|---|---|
| 入口 | `edge/`: Workers + Hono。Access の後ろ・Tunnel の前で、変更への操作を関所の WASM で事前に判定し、通らないものは本体に届く前に断る | 画面と API の本体を Workers に移すこと |
| 関所 | `gate/` (pf-gate)。本体 (native) と Workers (WASM) で同じ Rust のコード。WASM も Lean の表 2,400 件と全件一致 (`node gate/test-wasm.mjs`) | Aeneas で実装そのものを証明すること |
| AI の係 | OpenAI の API (`/v1/responses`、既定は `gpt-6.2-sol`)。`OPENAI_API_KEY` が無ければ Claude CLI。`PF_OPENAI_MODEL`・`PF_OPENAI_EFFORT` で変更。デバッガーの道具は作業フォルダの中だけの 3 つ (一覧・読む・書く) | 係ごとの費用の記録 |
| 隔離環境 | `PF_SANDBOX=docker`: 未確定のコード (見本・検証用) は、読み取り専用・権限なし・メモリ上限つきの Docker で動かす | 外向きの通信の遮断 (ネットワークはホストと共有) |
| 変更の出口 | 確定のたびに 枝 `change/<番号>` → Pull Request → main へ合流 → 版の札。`PF_DEMO_REPO` の先に push する | デモ以外のプロジェクトの出口の設定 |
| 試験用の本体 | `./scripts/test-instance.sh` (14300 番、DB は pf_test)。公開中のものに触れずに試せる | — |
| 管理された DB・SSO・Slack / Teams | — | 未着手 |

## 動かす

Node.js 22 と、手元で動く `claude` コマンド (Claude Code) が要ります。

```sh
npm install
npm start          # http://127.0.0.1:4100
```

最初からやり直すとき:

```sh
npm run reset
./scripts/restart.sh
```

4100〜4103 番を使います。4100 が Promise Factory、4101 が業務アプリの確定版、4102 が作業中の見本、4103 が確認例の実行用です。

## デモの流れ

1. 「この文書を読み込む」を押す。`fde-docs/handover.md` から 6 個の約束が出る。5 個は文書どおり動いていて、P06 (1 件 30 万円の上限) は文書とアプリが食い違う。
2. 「この約束を土台として認める」を押す。
3. 例の 1 つ目「5 万円から 3 万円に」を頼む。変えた後の確認例を読んで、計画を認める。
4. AI がコードを直し、すべての約束が実行される。右の「作業中」で 30,000 円を申請して確かめる。
5. 「デモ用: わざと不具合を混ぜる」を押す。P03 が不合格になり、確定できなくなる。
6. 「AI に直させて、検証し直す」を押す。合格に戻る。
7. 「確定する」を押す。`notebook/` に記録が残る。
8. 例の 4 つ目「承認済みの経費も修正できるように」を頼む。コードに触れずに引き継ぎになる。

## 用意したもの (架空)

- 会社「みなと商事」、人物、経費のデータはすべて架空です。
- `fde-docs/handover.md` の 2.6 (1 件 30 万円の上限) は、わざとアプリに入れていません。読み込みで食い違いが見つかることを見せるためです。
- 「デモ用: わざと不具合を混ぜる」は、作業中のコードの 1 か所を書き換えて、承認済みの経費を編集できるようにします。検証が不具合を止めることを見せるためです。

## 仕組み

| ファイル | 役割 |
|---|---|
| `factory/server.js` | 全体の流れ。根拠の照合、現場で確定できる範囲の判定、確定の関所もここ |
| `factory/prompts.js` | 読み込み係・計画係・デバッガーへの指示 |
| `factory/runner.js` | 確認例の実行。合否はここで決まる (AI は関わらない) |
| `factory/notebook.js` | Notebook の読み書き。正本は `notebook/promises.json` |
| `factory/llm.js` | AI の呼び出し口。別のモデルに替えるときはここだけ直す |
| `factory/public/index.html` | 画面 |
| `seed/app/` | 業務アプリの最初の版。`app/` はここから作られる確定版 |

AI が決めないこと:

- 約束の根拠の一文が文書にあるか (文字の照合)
- 確認例の合否 (実際に実行した結果)
- 現場で確定できる変更か (文書から取り出した範囲との照合)
- 確定してよいか (確定の直前に全部を実行し直す)

## 限界

- 安全と言えるのは、登録した約束と実行した確認例の範囲だけです。
- 確認例は API を呼ぶ形に限ります。画面の見た目は確かめていません。
- 文書に書かれていないルールは守れません。
- 現場で確定できるかの判定には、AI が付けた変更の種類も使っています。人が計画を認める手順で補っています。
- 認証はありません。名前は自己申告です。手元で動かす前提です。
