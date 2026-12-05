// 過去 60 日分の架空の商談 (data/history.json) を読み込む。空で始めたいときは CRM_NO_HISTORY=1
import type { DatabaseSync } from "node:sqlite";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { ROOT, run, tx } from "./db.ts";

export function loadHistory(db: DatabaseSync) {
  const file = join(ROOT, "data", "history.json");
  if (process.env.CRM_NO_HISTORY) { db.exec("UPDATE clock SET day = 0 WHERE id=1"); return; }
  if (!existsSync(file)) return;
  const h = JSON.parse(readFileSync(file, "utf8")) as { today: number; lostReasons?: { value: string; position: number }[]; opportunities: Record<string, unknown>[] };
  tx(db, () => {
    for (const o of h.opportunities) {
      const cols = Object.keys(o);
      run(db, `INSERT INTO opportunities (${cols.join(",")}) VALUES (${cols.map(() => "?").join(",")})`, ...cols.map((k) => o[k]));
    }
    if (h.lostReasons?.length) {
      run(db, "DELETE FROM lost_reasons");
      for (const r of h.lostReasons) run(db, "INSERT INTO lost_reasons (value, position) VALUES (?,?)", r.value, r.position);
    }
    run(db, "UPDATE clock SET day=? WHERE id=1", h.today);
  });
}
