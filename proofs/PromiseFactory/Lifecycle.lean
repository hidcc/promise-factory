/-
  変更依頼の進み方 (ライフサイクル)。
  server/src/lifecycle.rs と同じ定義。ここで安全性を証明し、Rust 側は
  Export.lean が書き出す遷移表 (transitions.json) との全件一致をテストで確かめる。
-/
namespace PromiseFactory

inductive Status where
  | planning | needsInfo | awaitingPlan | escalated | building
  | passed | failed | confirmed | discarded | errored
  deriving DecidableEq, Repr

structure State where
  status : Status
  repairs : Nat
  adminApproved : Bool
  lastVerifyPass : Bool
  deriving DecidableEq, Repr

def maxRepairs : Nat := 2

def initial : State := ⟨.planning, 0, false, false⟩

inductive Event where
  | planReady (hasTargets inScope : Bool)
  | approvePlan
  | adminApprove
  | adminReject
  | verified (allPass : Bool)
  | repair
  | injectFault
  | confirm (finalPass : Bool)
  | discard
  | error
  deriving DecidableEq, Repr

/-- 次の状態。進めない組み合わせは none -/
def step (s : State) (e : Event) : Option State :=
  match e, s.status with
  | .planReady false _, .planning => some { s with status := .needsInfo }
  | .planReady true true, .planning => some { s with status := .awaitingPlan }
  | .planReady true false, .planning => some { s with status := .escalated }
  | .approvePlan, .awaitingPlan => some { s with status := .building }
  | .adminApprove, .escalated => some { s with status := .building, adminApproved := true }
  | .adminReject, .escalated => some { s with status := .discarded }
  | .verified true, .building => some { s with status := .passed, lastVerifyPass := true }
  | .verified false, .building => some { s with status := .failed, lastVerifyPass := false }
  | .repair, .failed =>
      if s.repairs < maxRepairs then
        some { s with status := .building, repairs := s.repairs + 1, lastVerifyPass := false }
      else none
  | .injectFault, .passed => some { s with status := .building, lastVerifyPass := false }
  | .confirm true, .passed => some { s with status := .confirmed, lastVerifyPass := true }
  | .confirm false, .passed => some { s with status := .failed, lastVerifyPass := false }
  | .discard, .needsInfo => some { s with status := .discarded }
  | .discard, .awaitingPlan => some { s with status := .discarded }
  | .discard, .escalated => some { s with status := .discarded }
  | .discard, .passed => some { s with status := .discarded }
  | .discard, .failed => some { s with status := .discarded }
  | .discard, .errored => some { s with status := .discarded }
  | .error, .planning => some { s with status := .errored, lastVerifyPass := false }
  | .error, .building => some { s with status := .errored, lastVerifyPass := false }
  | _, _ => none

inductive Role where
  | admin | employee | system
  deriving DecidableEq, Repr

/-- その役割がその出来事を起こしてよいか。合否や範囲の判定は人が起こせない -/
def may (r : Role) (e : Event) : Bool :=
  match e with
  | .planReady _ _ | .verified _ | .error => r == .system
  | .adminApprove | .adminReject => r == .admin
  | .approvePlan | .repair | .injectFault | .confirm _ | .discard => r != .system

/-- initial から step を 0 回以上たどって着ける状態 -/
inductive Reachable : State → Prop where
  | init : Reachable initial
  | next {s s' : State} (e : Event) : Reachable s → step s e = some s' → Reachable s'

/-! ## 証明 -/

/-- 確定に入れるのは、「合格」の状態から、直前の検証も合格だったときだけ -/
theorem confirm_requires_pass {s s' : State} {e : Event}
    (h : step s e = some s') (hc : s'.status = .confirmed) :
    s.status = .passed ∧ e = .confirm true := by
  obtain ⟨st, r, a, l⟩ := s
  cases e <;> cases st <;> simp [step] at h <;>
    first
      | (subst h; simp_all)
      | (rename_i b; cases b <;> simp at h <;> subst h <;> simp_all)
      | (rename_i b c; cases b <;> cases c <;> simp at h <;> subst h <;> simp_all)
      | (obtain ⟨_, h⟩ := h; subst h; simp_all)

/-- 確定済みと取り下げからは、どこにも進めない -/
theorem terminal_no_step {s : State} (e : Event)
    (h : s.status = .confirmed ∨ s.status = .discarded) : step s e = none := by
  obtain ⟨st, r, a, l⟩ := s
  rcases h with h | h <;> simp at h <;> subst h <;> cases e <;> simp [step] <;>
    first
      | (rename_i b; cases b <;> simp)
      | (rename_i b c; cases b <;> cases c <;> simp)

/-- 管理者の判断待ちから出られるのは、管理者の承認・却下・取り下げだけ -/
theorem escalated_exit {s s' : State} {e : Event}
    (hs : s.status = .escalated) (h : step s e = some s') :
    e = .adminApprove ∨ e = .adminReject ∨ e = .discard := by
  obtain ⟨st, r, a, l⟩ := s
  simp at hs; subst hs
  cases e <;> simp [step] at h ⊢ <;>
    first
      | (rename_i b; cases b <;> simp at h)
      | (rename_i b c; cases b <;> cases c <;> simp at h)

/-- 管理者の判断待ちから改修に進むには、管理者の承認が要る。従業員には起こせない -/
theorem escalated_to_building_needs_admin {s s' : State} {e : Event}
    (hs : s.status = .escalated) (h : step s e = some s') (hb : s'.status = .building) :
    e = .adminApprove ∧ s'.adminApproved = true ∧ may .employee e = false ∧ may .admin e = true := by
  obtain ⟨st, r, a, l⟩ := s
  simp at hs; subst hs
  cases e <;> simp [step] at h <;>
    first
      | (subst h; simp_all [may])
      | (rename_i b; cases b <;> simp at h)
      | (rename_i b c; cases b <;> cases c <;> simp at h)

/-- 現場の範囲の外の計画は、必ず管理者の判断待ちになる -/
theorem out_of_scope_escalates {s : State} (hs : s.status = .planning) :
    step s (.planReady true false) = some { s with status := .escalated } := by
  obtain ⟨st, r, a, l⟩ := s
  simp at hs; subst hs
  simp [step]

/-- 1 歩ぶんの不変条件: 合格か確定済みなら、直前の検証は合格 -/
theorem step_keeps_pass_flag {s s' : State} {e : Event}
    (h : step s e = some s')
    (inv : s.status = .passed ∨ s.status = .confirmed → s.lastVerifyPass = true) :
    s'.status = .passed ∨ s'.status = .confirmed → s'.lastVerifyPass = true := by
  obtain ⟨st, r, a, l⟩ := s
  cases e <;> cases st <;> simp [step] at h <;>
    first
      | (subst h; simp_all)
      | (rename_i b; cases b <;> simp at h <;> subst h <;> simp_all)
      | (rename_i b c; cases b <;> cases c <;> simp at h <;> subst h <;> simp_all)
      | (obtain ⟨_, h⟩ := h; subst h; simp_all)

/-- 合格・確定済みの状態に着いたなら、直前の検証は必ず合格している -/
theorem pass_states_verified {s : State} (hr : Reachable s) :
    s.status = .passed ∨ s.status = .confirmed → s.lastVerifyPass = true := by
  induction hr with
  | init => simp [initial]
  | next e _ h ih => exact step_keeps_pass_flag h ih

theorem step_keeps_repairs {s s' : State} {e : Event}
    (h : step s e = some s') (inv : s.repairs ≤ maxRepairs) : s'.repairs ≤ maxRepairs := by
  obtain ⟨st, r, a, l⟩ := s
  cases e <;> cases st <;> simp [step] at h <;>
    first
      | (subst h; simp_all)
      | (rename_i b; cases b <;> simp at h <;> subst h <;> simp_all)
      | (rename_i b c; cases b <;> cases c <;> simp at h <;> subst h <;> simp_all)
      | (obtain ⟨hlt, h⟩ := h; subst h; simp_all [maxRepairs]; omega)

/-- AI による直しの回数は、上限を超えない -/
theorem repairs_bounded {s : State} (hr : Reachable s) : s.repairs ≤ maxRepairs := by
  induction hr with
  | init => simp [initial, maxRepairs]
  | next e _ h ih => exact step_keeps_repairs h ih

/-- 「検証に合格した」という出来事は、人には起こせない -/
theorem humans_cannot_declare_pass {r : Role} {p : Bool}
    (h : may r (.verified p) = true) : r = .system := by
  cases r <;> simp [may] at h ⊢

/-- 「現場の範囲に入っている」という出来事も、人には起こせない -/
theorem humans_cannot_declare_scope {r : Role} {a b : Bool}
    (h : may r (.planReady a b) = true) : r = .system := by
  cases r <;> simp [may] at h ⊢

end PromiseFactory
