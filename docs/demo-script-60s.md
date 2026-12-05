# Promise Factory — 60 秒デモの台本

話す人が無理なく言える速さ (英語で約 120 語、1 秒あたり 2 語) に合わせています。
実行に時間がかかる所は早送りにし、画面の右上に倍率を出します。
数字は、実際に通した結果です (架空のデータ)。

| # | 秒 | 見せる画面 | 画面で起きること | 話す文 (英語) | 意味 (日本語) |
|---|---|---|---|---|---|
| 1 | 0–9.5 | 登録 (Setup) → ファクトリー → 登録 | 引き継ぎ書。「読み込む」を押す。読み込み係が光る (早送り)。約束の一覧が出て「登録」を押す | Your FDE built the system and left a handover document. Promise Factory reads it and turns every rule into a promise, with test cases it runs against the live app. | FDE はシステムを作り、引き継ぎ書を残して去った。それを読み、決まりを 1 つずつ約束にして、確認例を今のアプリで実行する。 |
| 2 | 9.5–18 | 戦略 (Strategy) | 業務の数字。「AI に提案を頼む」を押す (早送り)。1 位の提案が出て「確かめて拡張する」を押す | Then it reads the business numbers and proposes what to build next, ranked by revenue. | 業務の数字を読み、次に作るものを売上の見込み順に提案する。 |
| 3 | 18–39 | ファクトリー (Factory floor) | 係の図。アーキテクト → DB・バックエンド・フロントエンドが同時に光る → レビュアー → デバッガー → 安全係 → 実行係 (早送り) | One click, and the factory runs. The Architect splits the work. Three AI engineers code in parallel, each locked to its own files. A reviewer reads the diff. But pass or fail is never decided by an AI: a safety gate and the promise tests decide. | 1 回押すと工場が動く。アーキテクトが仕事を分け、3 つのエンジニアが同時に書く。書けるのは自分の担当だけ。レビュアーが差分を読む。合否は AI が決めない。安全係と約束の検証が決める。 |
| 4 | 39–48 | 変更依頼 (Changes) | 約束がすべて合格。「確定」を押す | Every promise still holds, so a human approves, and it ships. | すべての約束が守られているので、人が認めて、反映される。 |
| 5 | 48–60 | 戦略 → 業務アプリ | 「30 日進める」を押す。効果の約束に判定が出る。反映後の業務アプリ | Thirty days later, the result is measured on the app's own data, not claimed. An FDE that stays: Promise Factory. | 30 日後、結果は業務アプリの実データで測る。言い分ではない。去らない FDE、Promise Factory。 |

動画には、スライドは入っていません。すべて実際の画面です。右上の印が「Live · real clicks」のときは人が押している場面、「AI agents working · ▶▶ ×倍率」のときは AI を待つ場面 (早送り) です。
作り方は [video/README.md](video/README.md) にあります。

## 話すときの目安

- 全体で約 125 語。場面 3 が一番長いので、ここだけ少し急がず、画面の光る順に合わせて区切って言う。
- 言い終わらなくても画面は進むので、遅れたら場面 4 の文を短くする (「Every promise holds. A human approves.」)。

## 画面の操作 (手で実演するとき)

1. 上のプロジェクトで「営業 CRM」を選ぶ。
2. 「登録」→「この文書を読み込む」。約 2 分。そのあいだ「ファクトリー」で読み込み係が動くのを見せる。
3. 「登録」に戻り、結果を見せて「この約束で登録する」。
4. 「戦略」→「AI に提案を頼む」。約 30 秒。
5. 1 位の提案の「確かめて拡張する」。すぐ「ファクトリー」に切り替える。数分。
6. 「変更依頼」で合否を見せ、「確定」。
7. 「戦略」→「デモ: 30 日進める」。効果の約束に判定が出る。
