// 日付を進める口、フォローの連絡の記録、経営の数字。
import { Hono, type Context } from "hono";
import type { DatabaseSync } from "node:sqlite";
import { all, one, run, id, audit, advanceDay, today, now, type Row } from "./db.ts";
import { dailyJob } from "./followup.ts";

interface Opp { id: string; stage: string; amount: number; owner_id: string; owner_name: string; quoted_day: number | null; closed_day: number | null; last_contact_day: number | null; lost_reason: string | null; reapproach_count: number; revived_from: string | null }

/** 不成立のまま何日たったら「休眠」と数えるか */
export const DORMANT_AFTER_DAYS = 14;

export function growth(db: DatabaseSync) {
  const app = new Hono();

  const userOf = (c: Context) => one<{ id: string; role: string }>(db, "SELECT id, role FROM users WHERE id=?", c.req.header("x-user") ?? "u_admin") ?? { id: "u_admin", role: "ADMIN" };

  app.get("/today", (c) => c.json({ today: today(db) }));

  // 1 日進める。夜の処理 (followup.ts の dailyJob) もここで動く
  // 日付を進める。{ "days": n } を付けると n 日分 (最大 60)。1 日進むたびに夜の処理が 1 回動く
  app.post("/daily", async (c) => {
    const b = await c.req.json<{ days?: number }>().catch(() => ({} as { days?: number }));
    const n = Math.min(Math.max(Math.floor(Number(b.days ?? 1)) || 1, 1), 60);
    let d = today(db);
    for (let i = 0; i < n; i++) { d = advanceDay(db); dailyJob(db, d); }
    return c.json({ today: d });
  });

  // 担当者がフォローの連絡をしたことを記録する。連絡するのは人で、システムが代わりに送ることはしない
  app.post("/opportunities/:id/contact", (c) => {
    const u = userOf(c);
    if (!["FS", "ADMIN"].includes(u.role)) return c.json({ error: "フォローの連絡を記録できるのは FS" }, 403);
    const o = one<Row>(db, "SELECT id, stage FROM opportunities WHERE id=?", c.req.param("id"));
    if (!o) return c.json({ error: "商談が無い" }, 404);
    if (o.stage !== "quote") return c.json({ error: "フォローの連絡を記録できるのは、見積の段階の商談だけ" }, 409);
    run(db, "UPDATE opportunities SET last_contact_day=?, follow_up_due=0, follow_up_count=follow_up_count+1, updated_at=? WHERE id=?", today(db), now(), o.id);
    audit(db, u.id, "opportunity.contact", "opportunity", String(o.id));
    return c.json({ ok: true });
  });

  // 担当者が、休眠商談 (不成立のままの商談) に再アプローチの連絡をしたことを記録する。連絡するのは人
  app.post("/opportunities/:id/reapproach", (c) => {
    const u = userOf(c);
    if (!["FS", "ADMIN"].includes(u.role)) return c.json({ error: "再アプローチを記録できるのは FS" }, 403);
    const o = one<Row>(db, "SELECT id, stage FROM opportunities WHERE id=?", c.req.param("id"));
    if (!o) return c.json({ error: "商談が無い" }, 404);
    if (o.stage !== "lost") return c.json({ error: "再アプローチを記録できるのは、不成立の商談だけ" }, 409);
    run(db, "UPDATE opportunities SET reapproach_due=0, reapproach_count=reapproach_count+1, updated_at=? WHERE id=?", now(), o.id);
    audit(db, u.id, "opportunity.reapproach", "opportunity", String(o.id));
    return c.json({ ok: true });
  });

  // 再アプローチに顧客が応じたとき、元の商談は不成立のまま残し、新しい再商談を見積の段階で作る
  app.post("/opportunities/:id/revive", (c) => {
    const u = userOf(c);
    if (!["FS", "ADMIN"].includes(u.role)) return c.json({ error: "再商談を作れるのは FS" }, 403);
    const o = one<Row>(db, "SELECT * FROM opportunities WHERE id=?", c.req.param("id"));
    if (!o) return c.json({ error: "商談が無い" }, 404);
    if (o.stage !== "lost" || Number(o.reapproach_count) < 1) return c.json({ error: "再商談を作れるのは、再アプローチを記録した不成立の商談だけ" }, 409);
    const nid = id("o");
    run(db, "INSERT INTO opportunities (id,account_id,name,stage,amount,close_date,owner_id,created_at,updated_at,revived_from) VALUES (?,?,?,?,?,?,?,?,?,?)",
      nid, o.account_id, `再商談: ${o.name}`, "quote", o.amount, o.close_date, o.owner_id, now(), now(), o.id);
    run(db, "UPDATE opportunities SET quoted_day=?, last_contact_day=? WHERE id=?", today(db), today(db), nid);
    audit(db, u.id, "opportunity.revive", "opportunity", nid, { from: o.id });
    return c.json({ id: nid });
  });

  // 設定。営業企画部が変えることのある選択肢と必須項目
  app.get("/config", (c) => c.json({
    stages: ["qualify", "propose", "quote", "negotiate", "won", "lost"],
    lostReasons: all<{ value: string }>(db, "SELECT value FROM lost_reasons ORDER BY position").map((r) => r.value),
    requiredOpportunityFields: ["Name", "AccountId", "StageName", "CloseDate"],
  }));
  // 不成立の理由の選択肢の名前を変える (管理者)。過去の商談の理由も新しい名前に置き換わる
  app.post("/config/lost-reasons/rename", async (c) => {
    const u = userOf(c);
    if (u.role !== "ADMIN") return c.json({ error: "設定を変えられるのは管理者" }, 403);
    const b = await c.req.json<{ from: string; to: string }>();
    if (!b.from || !b.to || !one(db, "SELECT 1 FROM lost_reasons WHERE value=?", b.from)) return c.json({ error: "その選択肢は無い" }, 400);
    run(db, "UPDATE lost_reasons SET value=? WHERE value=?", b.to, b.from);
    run(db, "UPDATE opportunities SET lost_reason=? WHERE lost_reason=?", b.to, b.from);
    audit(db, u.id, "config.lost_reason.rename", "config", "lost_reasons", b);
    return c.json({ ok: true });
  });

  // 経営の数字。since を付けると、その日より後に見積を出した商談だけで数える
  app.get("/metrics", (c) => {
    const since = Number(c.req.query("since") ?? -1);
    const day = today(db);
    const scope = all<Opp>(db, "SELECT o.id, o.stage, o.amount, o.owner_id, (SELECT name FROM users WHERE id=o.owner_id) owner_name, o.quoted_day, o.closed_day, o.last_contact_day, o.lost_reason, o.reapproach_count, o.revived_from FROM opportunities o WHERE o.quoted_day IS NOT NULL AND o.quoted_day > ?", since);
    const closed = scope.filter((o) => (o.stage === "won" || o.stage === "lost") && o.closed_day !== null);
    const won = closed.filter((o) => o.stage === "won");
    const open = scope.filter((o) => o.stage === "quote");
    const pct = (a: number, b: number) => (b ? Math.round((a / b) * 1000) / 10 : 0);
    const rate = (list: Opp[]) => pct(list.filter((o) => o.stage === "won").length, list.length);
    const group = (label: string, key: (o: Opp) => string, names: string[]) => ({ label, unit: "%", rows: names.map((name) => { const list = closed.filter((o) => key(o) === name); return { name, value: rate(list), n: list.length }; }) });
    const wait = (o: Opp) => ((o.closed_day ?? 0) - (o.last_contact_day ?? 0) <= 3 ? "3 日以内" : "4 日以上");
    const size = (o: Opp) => (o.amount < 1_000_000 ? "100 万円未満" : o.amount < 3_000_000 ? "100〜300 万円" : "300 万円以上");
    // 休眠商談: 不成立のまま一定の日数がたち、再商談も生まれていないもの (期間では絞らない。今の状態)
    const everything = all<Opp>(db, "SELECT o.id, o.stage, o.amount, o.owner_id, '' owner_name, o.quoted_day, o.closed_day, o.last_contact_day, o.lost_reason, o.reapproach_count, o.revived_from FROM opportunities o WHERE o.closed_day IS NOT NULL");
    const revivedIds = new Set(all<{ revived_from: string }>(db, "SELECT revived_from FROM opportunities WHERE revived_from IS NOT NULL").map((r) => r.revived_from));
    const dormantAll = everything.filter((o) => o.stage === "lost" && day - (o.closed_day ?? day) >= DORMANT_AFTER_DAYS && !revivedIds.has(o.id));
    const untouched = dormantAll.filter((o) => o.reapproach_count === 0);
    const approached = everything.filter((o) => o.stage === "lost" && o.reapproach_count > 0);
    const reasons = [...new Set(everything.filter((o) => o.stage === "lost").map((o) => o.lost_reason ?? "(理由なし)"))].sort();
    const revived = scope.filter((o) => o.revived_from !== null);
    const sum = (list: Opp[]) => list.reduce((s, o) => s + o.amount, 0);
    const n = (sql: string) => Number(one<{ c: number }>(db, sql)?.c ?? 0);
    return c.json({
      now: day,
      periodDays: day - Math.max(since, 0),
      funnel: [
        { label: "リード", count: n("SELECT count(*) c FROM leads") },
        { label: "商談化 (SQL)", count: n("SELECT count(*) c FROM leads WHERE status IN ('sql','converted')") },
        { label: "見積を出した商談", count: n("SELECT count(*) c FROM opportunities WHERE quoted_day IS NOT NULL") },
        { label: "成立 (受注)", count: n("SELECT count(*) c FROM opportunities WHERE stage='won' AND closed_day IS NOT NULL") },
        { label: "休眠 (不成立のまま、再アプローチなし)", count: untouched.length, amount: sum(untouched), alert: true },
      ],
      sample: closed.length,
      metrics: [
        { key: "winRate", label: "受注率", value: pct(won.length, closed.length), unit: "%", better: "up" },
        { key: "wonAmount", label: "受注額", value: won.reduce((s, o) => s + o.amount, 0), unit: "円", per: "period", better: "up" },
        { key: "staleQuotes", label: "4 日以上連絡していない見積", value: open.filter((o) => day - (o.last_contact_day ?? day) >= 4).length, unit: "件", better: "down" },
        { key: "revivedPipeline", label: "休眠商談から生まれた再商談の金額", value: sum(revived), unit: "円", per: "period", better: "up" },
        { key: "revivedWon", label: "再商談からの受注額", value: sum(revived.filter((o) => o.stage === "won")), unit: "円", per: "period", better: "up" },
        { key: "dormantDeals", label: "休眠商談 (再アプローチなし)", value: untouched.length, unit: "件", better: "down" },
      ],
      breakdowns: [
        group("最後に連絡してから決着までの日数ごとの受注率", wait, ["3 日以内", "4 日以上"]),
        group("金額ごとの受注率", size, ["100 万円未満", "100〜300 万円", "300 万円以上"]),
        group("担当者ごとの受注率", (o) => o.owner_name, [...new Set(closed.map((o) => o.owner_name))].sort()),
        { label: "再アプローチした不成立の商談が、再商談になった割合 (不成立の理由ごと)", unit: "%", rows: reasons.map((name) => { const list = approached.filter((o) => (o.lost_reason ?? "(理由なし)") === name); return { name, value: pct(list.filter((o) => revivedIds.has(o.id)).length, list.length), n: list.length }; }) },
        { label: "休眠商談 (再アプローチなし) の件数 (不成立の理由ごと)", unit: "件", rows: reasons.map((name) => { const list = untouched.filter((o) => (o.lost_reason ?? "(理由なし)") === name); return { name, value: list.length, n: list.length }; }) },
      ],
    });
  });

  // 過去の商談を書き出す (架空データを作るときだけ使う)
  app.get("/history-dump", (c) => c.json({ today: today(db), lostReasons: all(db, "SELECT value, position FROM lost_reasons ORDER BY position"), opportunities: all(db, "SELECT * FROM opportunities WHERE id LIKE 'o\\_%' ESCAPE '\\'") }));

  return app;
}
