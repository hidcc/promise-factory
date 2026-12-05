import PromiseFactory
/- 各定理が、余計な公理 (sorry など) に頼っていないことを表示する。`lake env lean Axioms.lean` で実行。 -/
open PromiseFactory
#print axioms confirm_requires_pass
#print axioms terminal_no_step
#print axioms escalated_exit
#print axioms escalated_to_building_needs_admin
#print axioms out_of_scope_escalates
#print axioms building_entry
#print axioms only_admin_decides
#print axioms gate_needs_value
#print axioms pass_states_verified
#print axioms repairs_bounded
#print axioms humans_cannot_declare_pass
#print axioms humans_cannot_declare_scope
#print axioms gate_sound
#print axioms gate_blocks_locked
