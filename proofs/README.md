# 証明 (Lean 4)

変更依頼の進み方と、関所の数値の判定を Lean 4 で定義し、安全性を証明している。

## 証明の型 (書き方は 3 つだけ)

| 型 | 文の形 | 検査の手順 |
|---|---|---|
| 1. 一歩の性質 | `∀ s e s', step s e = some s' → …` | `by machine` (出来事 15 × 状態 10 を全部場合分けして計算) |
| 2. 不変条件 | `Invariant I` (最初に成り立ち、一歩で壊れない) | `⟨by simp […], by unfold I; machine⟩`。着ける状態すべてへは `Invariant.holds` が一度だけ示す |
| 3. 権限の性質 | `∀ r …, may r e = true → …` | `by roles` |
| 関所の数値 | `∀ p v, … gateChange p v …` | `by gate` |

新しい性質を足すときは、型を選んで文を書き、同じ手順を置くだけでよい。

| 定理 | 型 | 意味 |
|---|---|---|
| `confirm_requires_pass` | 1 | 確定に入れるのは、合格の状態から、直前の検証も合格だったときだけ |
| `terminal_no_step` | 1 | 確定済み・取り下げからは、どこにも進めない |
| `escalated_exit` / `escalated_to_building_needs_admin` | 1 | 管理者の判断待ちから改修へ進めるのは管理者の承認だけ。従業員には起こせない |
| `out_of_scope_escalates` | 1 | 現場の範囲の外の計画は、管理者の判断待ち以外には進めない |
| `building_entry` | 1 | 改修に入る道は、計画の承認・管理者の承認・直し・不具合の混入の 4 つだけ |
| `passVerified_invariant` → `pass_states_verified` | 2 | 合格・確定済みなら、直前の検証は合格している |
| `repairsBounded_invariant` → `repairs_bounded` | 2 | AI の直しの回数は上限 (2 回) を超えない |
| `humans_cannot_declare_pass` / `humans_cannot_declare_scope` / `only_admin_decides` | 3 | 合否と範囲の判定は人には起こせない。管理者の承認・却下は管理者だけ |
| `gate_sound` / `gate_blocks_locked` / `gate_needs_value` | 関所 | 通ったなら値は幅の中。変えられない約束は通らない。値が読めない計画は通らない |

## 確かめ方

```sh
lake build                    # 証明を検査する
lake env lean Axioms.lean     # 各定理が頼る公理を表示する (sorry なし)
lake exe export               # transitions.json を書き出す
cd ../server && cargo test    # Rust の実装が、その表と全件一致することを確かめる
```

## どこまで証明しているか

- 証明の対象は Lean で書いた模型 (`step` / `may` / `gateChange`)。
- Rust の実装 (`server/src/lifecycle.rs`) は Lean から機械的に作ったものではない。Lean が書き出す表
  (状態 160 × 出来事 15 = 2,400 遷移、権限 30、範囲の判定 28) と全件一致することをテストで確かめている。
  直しの回数は 0〜3 の範囲だけを突き合わせている。
- push のたびに GitHub Actions (`.github/workflows/proofs.yml`) が、証明の検査・表の書き出しと差分なし・`cargo test` を行う。
- AI が書くコードの正しさ、確認例が約束を十分に表しているか、は証明の外。そこは確認例の実行と人の承認で受ける。
