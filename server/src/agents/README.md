# 係 (エージェント) の構成

Promise Factory は、1 つの大きな AI に全部を任せません。役割ごとに係を分け、**進行役 (オーケストレーター)** が順に仕事を渡します。

- 1 つの係 = 1 つのファイル。係ごとに「受け取る情報 (Brief)」「返す情報 (Report)」「使える道具」「書いてよい範囲」が決まっています。
- 係どうしは直接やりとりしません。進行役 (`../factory.rs`) が返事を受け取り、次の係に要る分だけを渡します。
- **合否・範囲・安全の判定は、AI ではない係が受け持ちます。** AI の係は判定を変えられません。
- 係の動きは `../live.rs` が起きた順に覚え、画面の「ファクトリー」タブにリアルタイムで出ます。

## 流れ

```mermaid
flowchart LR
  subgraph 約束を作る
    reader[読み込み係 AI] --> checker[照合係]
  end
  subgraph 拡張する
    strategist[提案係 AI] --> planner[計画係 AI] --> gate[関所] --> architect[アーキテクト AI]
    architect --> data[DB エンジニア AI]
    architect --> api[バックエンドエンジニア AI]
    architect --> ui[フロントエンドエンジニア AI]
    data --> reviewer[コードレビュアー AI]
    api --> reviewer
    ui --> reviewer
    reviewer --> safety[安全係] --> verifier[実行係] --> librarian[記録係]
    reviewer -. 指摘 .-> builder[デバッガー AI]
    verifier -. 不合格 .-> builder
    builder -.-> safety
    verifier -. 不合格 .-> explainer[説明係 AI]
  end
  subgraph 回し続ける
    measurer[計測係] --- watcher[見張り係]
  end
  librarian --> measurer
```

DB エンジニア・バックエンドエンジニア・フロントエンドエンジニアは **同時に** 動きます。アーキテクトが決めた「取り決め」(列の名前、API の項目) を頼りに、互いの作業を見ずに自分の担当だけを直します。

## AI の係

| 係 | role | ファイル | 仕事 | 道具 | 書いてよい範囲 |
|---|---|---|---|---|---|
| 読み込み係 | `reader` | [reader.rs](reader.rs) | 開発担当の文書から、約束と確認例の候補を取り出す | なし | なし |
| 提案係 | `strategist` | [strategist.rs](strategist.rs) | 業務アプリの数字から、売上に効く順に次の一手を提案する | なし | なし |
| 計画係 | `planner` | [planner.rs](planner.rs) | 依頼を、約束の変更の計画 (確認例つき) にする | なし | なし |
| アーキテクト | `architect` | [architect.rs](architect.rs) | コードを読み、変更を担当に分け、取り決めを決める | 一覧・読む | **なし (読むだけ)** |
| DB エンジニア | `data` | [specialists.rs](specialists.rs) | 表・列・初期データを直す | 一覧・読む・書く | **アーキテクトが渡したファイルだけ** |
| バックエンドエンジニア | `api` | [specialists.rs](specialists.rs) | サーバーの受け口と業務の決まりを直す | 一覧・読む・書く | **アーキテクトが渡したファイルだけ** |
| フロントエンドエンジニア | `ui` | [specialists.rs](specialists.rs) | 画面 (HTML・CSS・小さな JS) を直す | 一覧・読む・書く | **アーキテクトが渡したファイルだけ** |
| コードレビュアー | `reviewer` | [reviewer.rs](reviewer.rs) | 差分を読み、食い違い・計画に無い変更を指摘する | なし (差分を渡す) | なし |
| デバッガー | `builder` | [builder.rs](builder.rs) | レビューの指摘と、検証で通らなかった所を、ファイルをまたいで直す | 一覧・読む・書く | 作業フォルダの中 |
| 説明係 | `explainer` | [explainer.rs](explainer.rs) | 検証で落ちたときに、何が起きたかを現場の言葉で説明する | なし | なし |

## AI ではない係 (決まりで動く)

| 係 | role | 実装 | 仕事 |
|---|---|---|---|
| 進行役 | `orchestrator` | `../factory.rs` | 係に順に仕事を渡し、返事を次の係に要る分だけ詰め直す |
| 照合係 | `checker` | `../factory.rs` (`ingest`) | 約束の根拠の一文が、本当に文書にあるかを文字で照合する |
| 関所 | `gatekeeper` | `../factory.rs` (`judge`)・`../lifecycle.rs` | 現場で確定できる範囲かを決める。進み方の規則も守る |
| 安全係 | `safety` | `../factory.rs` (`safety_scan`) | 差分に、外部への通信・コマンドの実行・削除が足されていないかを調べる。見つけたら確定できない |
| 実行係 | `verifier` | `../runner.rs` | 確認例を、隔離した検証用のアプリで実行し、合否を返す |
| 記録係 | `librarian` | `../store.rs` | 約束・変更・承認・実行結果を PostgreSQL と git に残す |
| 計測係 | `measurer` | `../factory.rs` | 確定のあとの実データで、効果の約束が当たったかを判定する |
| 見張り係 | `watcher` | `../factory.rs` (`drift_check`) | 業務アプリの設定が控えから変わっていないかを比べる |

## 共通の仕組み ([mod.rs](mod.rs))

- `Agent` トレイト: 係の札 (`Card`)・渡す情報・返事の読み方・作業フォルダ・書いてよい範囲 (`writable`)。
- `Llm`: AI の呼び出し口 (OpenAI の API、または手元の Claude CLI)。道具は「一覧・読む・書く」の 3 つを自前で渡し、作業フォルダの外と、担当の外のファイルへの書き込みを断ります。
- `dispatch`: 係に仕事を頼む。返事を読めなければ 1 回だけやり直す (道具を使う係はやり直さない)。
- `cards()`: 画面の「エージェント」タブに出す、係の一覧。

## 係を足すには

1. `agents/` にファイルを作り、`Agent` を実装する (Brief・Report・`CARD`)。
2. `mod.rs` の `mod` と `pub use`、`cards()` に足す。
3. `../factory.rs` の進行役の流れの中で `self.ask(pid, &係, &brief)` を呼ぶ。実行の記録とリアルタイムの表示は自動で付きます。
4. 画面の図に出すなら、`../../ui/index.html` の `FNODES` と `FEDGES` に足す。
