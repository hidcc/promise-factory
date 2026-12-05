# 証明 (Lean 4)

変更依頼の進み方と、関所の数値の判定を Lean 4 で定義し、安全性を証明している。

| 定理 | 意味 |
|---|---|
| `confirm_requires_pass` | 確定に入れるのは、合格の状態から、直前の検証も合格だったときだけ |
| `pass_states_verified` | 合格・確定済みに着いたなら、直前の検証は必ず合格している |
| `terminal_no_step` | 確定済み・取り下げからは、どこにも進めない |
| `escalated_exit` / `escalated_to_building_needs_admin` | 管理者の判断待ちから改修へ進めるのは管理者の承認だけ。従業員には起こせない |
| `out_of_scope_escalates` | 現場の範囲の外の計画は、必ず管理者の判断待ちになる |
| `repairs_bounded` | AI の直しの回数は上限 (2 回) を超えない |
| `humans_cannot_declare_pass` / `humans_cannot_declare_scope` | 合否と範囲の判定は、人には起こせない |
| `gate_sound` / `gate_blocks_locked` | 関所を通ったなら値は幅の中。変えられない約束はどんな値でも通らない |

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
- AI が書くコードの正しさ、確認例が約束を十分に表しているか、は証明の外。そこは確認例の実行と人の承認で受ける。
