/-
  関所の数値の判定。server/src/lifecycle.rs の gate_change と同じ定義。
-/
namespace PromiseFactory

structure Policy where
  fieldMayChange : Bool
  range : Option (Nat × Nat)
  deriving Repr

/-- 現場で変えてよいか。幅が決まっているなら、値がその中にあるときだけ -/
def gateChange (p : Policy) (v : Option Nat) : Bool :=
  if p.fieldMayChange then
    match p.range, v with
    | none, _ => true
    | some (lo, hi), some n => decide (lo ≤ n) && decide (n ≤ hi)
    | some _, none => false
  else false

/-- 関所の性質の型: 設定と値をすべて場合分けして、定義の計算で確かめる -/
macro "gate" : tactic => `(tactic|
  (intro p v
   rcases p with ⟨(_|_), (_|⟨lo, hi⟩)⟩ <;> cases v <;> simp_all [gateChange]))

/-- 通ったなら、現場で変えてよい約束で、値は幅の中にある -/
theorem gate_sound : ∀ p v, gateChange p v = true →
    p.fieldMayChange = true ∧
      (∀ lo hi, p.range = some (lo, hi) → ∃ n, v = some n ∧ lo ≤ n ∧ n ≤ hi) := by gate

/-- 現場で変えられない約束は、どんな値でも通らない -/
theorem gate_blocks_locked : ∀ p v, p.fieldMayChange = false → gateChange p v = false := by gate

/-- 幅が決まっているのに値が読み取れない計画は、通らない -/
theorem gate_needs_value : ∀ p v, p.range.isSome = true → v = none → gateChange p v = false := by gate

end PromiseFactory
