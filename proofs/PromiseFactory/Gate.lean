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

/-- 通ったなら、現場で変えてよい約束で、値は幅の中にある -/
theorem gate_sound {p : Policy} {v : Option Nat} (h : gateChange p v = true) :
    p.fieldMayChange = true ∧
      (∀ lo hi, p.range = some (lo, hi) → ∃ n, v = some n ∧ lo ≤ n ∧ n ≤ hi) := by
  obtain ⟨f, rg⟩ := p
  cases f with
  | false => simp [gateChange] at h
  | true =>
    refine ⟨rfl, ?_⟩
    intro lo hi hr
    simp at hr
    subst hr
    cases v with
    | none => simp [gateChange] at h
    | some n =>
      simp [gateChange] at h
      exact ⟨n, rfl, h.1, h.2⟩

/-- 現場で変えられない約束は、どんな値でも通らない -/
theorem gate_blocks_locked {p : Policy} {v : Option Nat} (h : p.fieldMayChange = false) :
    gateChange p v = false := by
  simp [gateChange, h]

end PromiseFactory
