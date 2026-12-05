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

/-! ## 証明の型

証明はすべて、次の 3 つの型のどれかで書く。型ごとに決まった 1 つの手順 (タクティク) で検査する。

1. 一歩の性質 `∀ s e s', step s e = some s' → …`  … `machine`
2. 不変条件 `Invariant I` (最初に成り立ち、一歩で壊れない) … `⟨by simp […], by machine⟩`。
   着ける状態すべてで成り立つことは `Invariant.holds` が一度だけ示す
3. 権限の性質 `∀ r …, may r e = true → …` … `roles`

`machine` は、出来事 15 通り × 状態 10 通りを全部場合分けして計算で確かめる。
新しい性質を足すときは、型を選んで文を書き、同じタクティクを置くだけでよい。
-/

/-- 出来事と状態をすべて場合分けして、定義の計算で確かめる -/
macro "machine" : tactic => `(tactic|
  (intro s e
   rcases s with ⟨st, r, a, l⟩
   rcases e with ⟨(_|_), (_|_)⟩ | _ | _ | _ | ⟨(_|_)⟩ | _ | _ | ⟨(_|_)⟩ | _ | _
   all_goals cases st
   all_goals intro s' h
   all_goals simp [step] at h
   all_goals (first | subst h | (obtain ⟨hlt, h⟩ := h; subst h))
   all_goals intros
   all_goals try simp_all [may, maxRepairs]
   all_goals try omega))

/-- 役割をすべて場合分けして確かめる -/
macro "roles" : tactic => `(tactic| (intro r; cases r <;> simp [may]))

/-- 不変条件: 最初に成り立ち、どの一歩でも壊れない -/
structure Invariant (I : State → Prop) : Prop where
  init : I initial
  keep : ∀ s e s', step s e = some s' → I s → I s'

/-- 不変条件は、着ける状態すべてで成り立つ -/
theorem Invariant.holds {I : State → Prop} (h : Invariant I) {s : State} (hr : Reachable s) : I s := by
  induction hr with
  | init => exact h.init
  | next e _ hs ih => exact h.keep _ e _ hs ih

/-! ### 型 1: 一歩の性質 -/

/-- 確定に入れるのは、「合格」の状態から、直前の検証も合格だったときだけ -/
theorem confirm_requires_pass : ∀ s e s', step s e = some s' → s'.status = .confirmed →
    s.status = .passed ∧ e = .confirm true := by machine

/-- 確定済みと取り下げからは、どこにも進めない -/
theorem terminal_no_step : ∀ s e s', step s e = some s' →
    s.status ≠ .confirmed ∧ s.status ≠ .discarded := by machine

/-- 管理者の判断待ちから出られるのは、管理者の承認・却下・取り下げだけ -/
theorem escalated_exit : ∀ s e s', step s e = some s' → s.status = .escalated →
    e = .adminApprove ∨ e = .adminReject ∨ e = .discard := by machine

/-- 管理者の判断待ちから改修に進むには、管理者の承認が要る。従業員には起こせない -/
theorem escalated_to_building_needs_admin : ∀ s e s', step s e = some s' →
    s.status = .escalated → s'.status = .building →
    e = .adminApprove ∧ s'.adminApproved = true ∧ may .employee e = false ∧ may .admin e = true := by machine

/-- 現場の範囲の外の計画は、管理者の判断待ち以外には進めない -/
theorem out_of_scope_escalates : ∀ s e s', step s e = some s' →
    e = .planReady true false → s'.status = .escalated := by machine

/-- 改修に入る道は 4 つだけ: 計画の承認・管理者の承認・直し・不具合の混入 -/
theorem building_entry : ∀ s e s', step s e = some s' → s'.status = .building →
    e = .approvePlan ∨ e = .adminApprove ∨ e = .repair ∨ e = .injectFault := by machine

/-! ### 型 2: 不変条件 -/

/-- 合格・確定済みなら、直前の検証は合格している -/
def PassVerified (s : State) : Prop :=
  s.status = .passed ∨ s.status = .confirmed → s.lastVerifyPass = true

theorem passVerified_invariant : Invariant PassVerified :=
  ⟨by simp [PassVerified, initial], by unfold PassVerified; machine⟩

/-- AI による直しの回数は、上限を超えない -/
def RepairsBounded (s : State) : Prop := s.repairs ≤ maxRepairs

theorem repairsBounded_invariant : Invariant RepairsBounded :=
  ⟨by simp [RepairsBounded, initial], by unfold RepairsBounded; machine⟩

theorem pass_states_verified {s : State} (hr : Reachable s) : PassVerified s :=
  passVerified_invariant.holds hr

theorem repairs_bounded {s : State} (hr : Reachable s) : RepairsBounded s :=
  repairsBounded_invariant.holds hr

/-! ### 型 3: 権限の性質 -/

/-- 「検証に合格した」という出来事は、人には起こせない -/
theorem humans_cannot_declare_pass : ∀ r p, may r (.verified p) = true → r = .system := by roles

/-- 「現場の範囲に入っている」という出来事も、人には起こせない -/
theorem humans_cannot_declare_scope : ∀ r a b, may r (.planReady a b) = true → r = .system := by roles

/-- 管理者の承認・却下は、管理者にしか起こせない -/
theorem only_admin_decides : ∀ r, may r .adminApprove = true ∨ may r .adminReject = true → r = .admin := by roles

end PromiseFactory
