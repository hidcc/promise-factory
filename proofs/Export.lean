import PromiseFactory
/-
  step / may / gateChange を実際に評価して、遷移表を transitions.json に書き出す。
  Rust のテストが、この表と実装の全件一致を確かめる。
-/
open PromiseFactory

def allStatus : List Status :=
  [.planning, .needsInfo, .awaitingPlan, .escalated, .building, .passed, .failed, .confirmed, .discarded, .errored]

def statusName : Status → String
  | .planning => "planning" | .needsInfo => "needsInfo" | .awaitingPlan => "awaitingPlan"
  | .escalated => "escalated" | .building => "building" | .passed => "passed" | .failed => "failed"
  | .confirmed => "confirmed" | .discarded => "discarded" | .errored => "errored"

def allEvents : List Event :=
  [.planReady false false, .planReady false true, .planReady true false, .planReady true true,
   .approvePlan, .adminApprove, .adminReject, .verified false, .verified true, .repair, .injectFault,
   .confirm false, .confirm true, .discard, .error]

def boolJson (b : Bool) : String := if b then "true" else "false"

def eventKind : Event → String
  | .planReady _ _ => "planReady" | .approvePlan => "approvePlan" | .adminApprove => "adminApprove"
  | .adminReject => "adminReject" | .verified _ => "verified" | .repair => "repair"
  | .injectFault => "injectFault" | .confirm _ => "confirm" | .discard => "discard" | .error => "error"

def eventJson (e : Event) : String :=
  let k := "{\"kind\":\"" ++ eventKind e ++ "\""
  match e with
  | .planReady a b => k ++ ",\"a\":" ++ boolJson a ++ ",\"b\":" ++ boolJson b ++ "}"
  | .verified a => k ++ ",\"a\":" ++ boolJson a ++ "}"
  | .confirm a => k ++ ",\"a\":" ++ boolJson a ++ "}"
  | _ => k ++ "}"

def stateJson (s : State) : String :=
  "{\"status\":\"" ++ statusName s.status ++ "\",\"repairs\":" ++ toString s.repairs ++
  ",\"adminApproved\":" ++ boolJson s.adminApproved ++ ",\"lastVerifyPass\":" ++ boolJson s.lastVerifyPass ++ "}"

def allStates : List State := Id.run do
  let mut out := []
  for st in allStatus do
    for r in [0, 1, 2, 3] do
      for a in [false, true] do
        for l in [false, true] do
          out := out ++ [State.mk st r a l]
  return out

def transitions : List String := Id.run do
  let mut out := []
  for s in allStates do
    for e in allEvents do
      let to := match step s e with
        | some n => stateJson n
        | none => "null"
      out := out ++ ["{\"from\":" ++ stateJson s ++ ",\"event\":" ++ eventJson e ++ ",\"to\":" ++ to ++ "}"]
  return out

def kindSamples : List Event :=
  [.planReady true true, .approvePlan, .adminApprove, .adminReject, .verified true, .repair, .injectFault,
   .confirm true, .discard, .error]

def permissions : List String := Id.run do
  let mut out := []
  for (r, name) in [(Role.admin, "admin"), (Role.employee, "employee"), (Role.system, "system")] do
    for e in kindSamples do
      out := out ++ ["{\"role\":\"" ++ name ++ "\",\"event\":\"" ++ eventKind e ++ "\",\"allowed\":" ++ boolJson (may r e) ++ "}"]
  return out

def optNat : Option Nat → String
  | some n => toString n
  | none => "null"

def gates : List String := Id.run do
  let mut out := []
  for f in [false, true] do
    for rg in [none, some (10000, 100000)] do
      for v in [none, some 0, some 9999, some 10000, some 30000, some 100000, some 100001] do
        let r := match rg with
          | some (lo, hi) => "[" ++ toString lo ++ "," ++ toString hi ++ "]"
          | none => "null"
        out := out ++ ["{\"fieldMayChange\":" ++ boolJson f ++ ",\"range\":" ++ r ++ ",\"value\":" ++ optNat v ++
          ",\"allowed\":" ++ boolJson (gateChange ⟨f, rg⟩ v) ++ "}"]
  return out

def main : IO Unit := do
  let body := "{\n\"maxRepairs\":" ++ toString maxRepairs ++
    ",\n\"transitions\":[\n" ++ ",\n".intercalate transitions ++
    "\n],\n\"permissions\":[\n" ++ ",\n".intercalate permissions ++
    "\n],\n\"gate\":[\n" ++ ",\n".intercalate gates ++ "\n]\n}\n"
  IO.FS.writeFile "transitions.json" body
  IO.println s!"transitions.json: {transitions.length} 遷移 / {permissions.length} 権限 / {gates.length} 範囲の判定"
