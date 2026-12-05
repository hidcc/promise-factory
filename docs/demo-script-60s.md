# Promise Factory — 60 秒デモの台本

話す人が無理なく言える速さ (英語で約 120 語、1 秒あたり 2 語) に合わせています。
実行に時間がかかる所は早送りにし、画面の右上に倍率を出します。
数字は、実際に通した結果です (架空のデータ)。

| # | 秒 | 見せる画面 | 画面で起きること | 話す文 (英語) | 意味 (日本語) |
|---|---|---|---|---|---|
| 1 | 0–6 | タイトル | 「Promise Factory」と一文 | Your FDE built the system — and left. Who keeps it true, and who grows it? | FDE はシステムを作って去った。誰が守り、誰が育てるのか。 |
| 2 | 6–14 | 登録 (Setup) → ファクトリー | 引き継ぎ書を読み込む。読み込み係が光り、約束が 10 個並ぶ。8 個は文書どおり、2 個は食い違い | Promise Factory reads the handover document and turns every rule into a promise — with test cases it runs against the live app. | 引き継ぎ書を読み、決まりを 1 つずつ約束にする。確認例を今のアプリで実行する。 |
| 3 | 14–22 | 戦略 (Strategy) | 数字とファネル。「AI に提案を頼む」→ 売上の見込み順の提案。1 位「予算不足の休眠商談を掘り起こす」 | Then it reads the business numbers and proposes what to build next — ranked by revenue. | 業務の数字を読み、次に作るものを売上の見込み順に提案する。 |
| 4 | 22–40 | ファクトリー (Factory floor) | 進行役の帯。アーキテクトが光る → DB・バックエンド・フロントエンドが同時に光る → レビュアー → 安全係 → 実行係。矢印の上を点が流れる (早送り) | One click, and the factory runs. The Architect splits the work. Three engineers code in parallel, each locked to its own files. A reviewer reads the diff. But pass or fail is never decided by an AI — a safety gate and the promise tests decide. | 1 回押すと工場が動く。アーキテクトが仕事を分け、3 人のエンジニアが同時に書く。書けるのは自分の担当だけ。レビュアーが差分を読む。合否は AI が決めない。安全係と約束の検証が決める。 |
| 5 | 40–48 | 変更依頼 (Changes) | 約束ごとの合否がすべて緑。人が「確定」を押す | Every promise still holds, so a human approves — and it ships. | すべての約束が守られているので、人が認めて、反映される。 |
| 6 | 48–60 | 反映の前と後 (図) | 左: 反映前。右: 反映後。約束 10 → 11、版 0 → 1、再商談からの受注額 130 万円 → 1,330 万円 (30 日あたり)、判定「効いた」 | Before and after. One new promise, one new version — and thirty days later, revived deals went from 1.3 to 13.3 million yen. Measured, not claimed. | 前と後。約束が 1 つ増え、版が 1 つ進み、30 日後、掘り起こした商談の受注は 130 万円から 1,330 万円に。言い分ではなく、実測。 |

## 話すときの目安

- 全体で約 120 語。場面 4 が一番長いので、ここだけ少し急がず、画面の光る順に合わせて区切って言う。
- 場面 6 の数字は、ゆっくり、はっきり言う (1.3 → 13.3 million yen)。
- 言い終わらなくても画面は進むので、遅れたら場面 5 の文を短くする (「Every promise holds. A human approves.」)。

## 画面の操作 (手で実演するとき)

1. 上のプロジェクトで「営業 CRM」を選ぶ。
2. 「登録」→「この文書を読み込む」。約 2 分。そのあいだ「ファクトリー」で読み込み係が動くのを見せる。
3. 「登録」に戻り、結果を見せて「この約束で登録する」。
4. 「戦略」→「AI に提案を頼む」。約 30 秒。
5. 1 位の提案の「確かめて拡張する」。すぐ「ファクトリー」に切り替える。数分。
6. 「変更依頼」で合否を見せ、「確定」。
7. 「戦略」→「デモ: 30 日進める」。効果の約束に判定が出る。
