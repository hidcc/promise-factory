// The Model のファネル。段ごとの件数と転換率、境目で止まっているもの。
import type { DatabaseSync } from "node:sqlite";
import { one, all } from "./db.ts";

const n = (db: DatabaseSync, sql: string, ...p: unknown[]) => Number((one<{ c: number }>(db, sql, ...p))?.c ?? 0);
const pct = (a: number, b: number) => (b ? Math.round((a / b) * 1000) / 10 : 0);

export function funnel(db: DatabaseSync) {
  const leads = n(db, "SELECT count(*) c FROM leads");
  const mql = n(db, "SELECT count(*) c FROM leads WHERE status IN ('mql','sql','converted')");
  const sql = n(db, "SELECT count(*) c FROM leads WHERE status IN ('sql','converted')");
  const opps = n(db, "SELECT count(*) c FROM opportunities");
  const won = n(db, "SELECT count(*) c FROM opportunities WHERE stage='won'");
  const lost = n(db, "SELECT count(*) c FROM opportunities WHERE stage='lost'");
  const open = opps - won - lost;
  const wonAmount = n(db, "SELECT coalesce(sum(amount),0) c FROM opportunities WHERE stage='won'");
  const pipeline = n(db, "SELECT coalesce(sum(amount),0) c FROM opportunities WHERE stage NOT IN ('won','lost')");
  const csAccounts = n(db, "SELECT count(*) c FROM accounts WHERE phase='CS'");
  const atRisk = n(db, "SELECT count(*) c FROM accounts WHERE phase='CS' AND health < 50");

  const stuck = {
    handoffs_waiting: n(db, "SELECT count(*) c FROM handoffs WHERE status='sent'"),
    drafts_waiting: n(db, "SELECT count(*) c FROM activities WHERE status='draft'"),
    orders_unconfirmed: n(db, "SELECT count(*) c FROM orders WHERE status='unconfirmed'"),
    orders_unmatched: n(db, "SELECT count(*) c FROM orders WHERE status='unmatched'"),
    order_diffs_open: n(db, "SELECT count(*) c FROM order_diffs WHERE resolved=0"),
    // 受注したのに CS への引き継ぎが無い商談
    won_without_cs_handoff: n(db, "SELECT count(*) c FROM opportunities o WHERE stage='won' AND NOT EXISTS (SELECT 1 FROM handoffs h WHERE h.opportunity_id=o.id AND h.to_phase='CS')"),
  };

  const stages = all<{ stage: string; c: number; amount: number }>(db,
    "SELECT stage, count(*) c, coalesce(sum(amount),0) amount FROM opportunities GROUP BY stage");

  return {
    steps: [
      { phase: "MK", label: "リード", count: leads },
      { phase: "MK", label: "MQL", count: mql, rate: pct(mql, leads) },
      { phase: "IS", label: "SQL (商談化)", count: sql, rate: pct(sql, mql) },
      { phase: "FS", label: "商談", count: opps },
      { phase: "FS", label: "受注", count: won, rate: pct(won, won + lost) },
      { phase: "CS", label: "継続中の取引先", count: csAccounts },
    ],
    money: { won: wonAmount, pipeline, open },
    cs: { accounts: csAccounts, at_risk: atRisk },
    stuck,
    stages,
  };
}
