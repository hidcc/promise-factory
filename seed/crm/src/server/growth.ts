// 日付を進める口、フォローの連絡の記録、経営の数字。
import { Hono } from "hono";
import type { DatabaseSync } from "node:sqlite";
import { all, one, run, audit, advanceDay, today, now, type Row } from "./db.ts";
import { dailyJob } from "./followup.ts";

interface Opp { id: string; stage: string; amount: number; owner_id: string; owner_name: string; quoted_day: number | null; closed_day: number | null; last_contact_day: number | null }

export function growth(db: DatabaseSync) {
  const app = new Hono();

  app.get("/today", (c) => c.json({ today: today(db) }));

  // 1 日進める。夜の処理 (followup.ts の dailyJob) もここで動く
  app.post("/daily", (c) => {
    const d = advanceDay(db);
    dailyJob(db, d);
    return c.json({ today: d });
  });

  // 担当者がフォローの連絡をしたことを記録する。連絡するのは人で、システムが代わりに送ることはしない
  app.post("/opportunities/:id/contact", (c) => {
    const uid = c.req.header("x-user") ?? "u_admin";
    const u = one<{ id: string; role: string }>(db, "SELECT id, role FROM users WHERE id=?", uid) ?? { id: "u_admin", role: "ADMIN" };
    if (!["FS", "ADMIN"].includes(u.role)) return c.json({ error: "フォローの連絡を記録できるのは FS" }, 403);
    const o = one<Row>(db, "SELECT id, stage FROM opportunities WHERE id=?", c.req.param("id"));
    if (!o) return c.json({ error: "商談が無い" }, 404);
    if (o.stage !== "quote") return c.json({ error: "フォローの連絡を記録できるのは、見積の段階の商談だけ" }, 409);
    run(db, "UPDATE opportunities SET last_contact_day=?, follow_up_due=0, follow_up_count=follow_up_count+1, updated_at=? WHERE id=?", today(db), now(), o.id);
    audit(db, u.id, "opportunity.contact", "opportunity", String(o.id));
    return c.json({ ok: true });
  });

  // 経営の数字。since を付けると、その日より後に見積を出した商談だけで数える
  app.get("/metrics", (c) => {
    const since = Number(c.req.query("since") ?? -1);
    const day = today(db);
    const scope = all<Opp>(db, "SELECT o.id, o.stage, o.amount, o.owner_id, (SELECT name FROM users WHERE id=o.owner_id) owner_name, o.quoted_day, o.closed_day, o.last_contact_day FROM opportunities o WHERE o.quoted_day IS NOT NULL AND o.quoted_day > ?", since);
    const closed = scope.filter((o) => (o.stage === "won" || o.stage === "lost") && o.closed_day !== null);
    const won = closed.filter((o) => o.stage === "won");
    const open = scope.filter((o) => o.stage === "quote");
    const pct = (a: number, b: number) => (b ? Math.round((a / b) * 1000) / 10 : 0);
    const rate = (list: Opp[]) => pct(list.filter((o) => o.stage === "won").length, list.length);
    const group = (label: string, key: (o: Opp) => string, names: string[]) => ({ label, unit: "%", rows: names.map((name) => { const list = closed.filter((o) => key(o) === name); return { name, value: rate(list), n: list.length }; }) });
    const wait = (o: Opp) => ((o.closed_day ?? 0) - (o.last_contact_day ?? 0) <= 3 ? "3 日以内" : "4 日以上");
    const size = (o: Opp) => (o.amount < 1_000_000 ? "100 万円未満" : o.amount < 3_000_000 ? "100〜300 万円" : "300 万円以上");
    return c.json({
      now: day,
      sample: closed.length,
      metrics: [
        { key: "winRate", label: "受注率", value: pct(won.length, closed.length), unit: "%", better: "up" },
        { key: "wonAmount", label: "受注額", value: won.reduce((s, o) => s + o.amount, 0), unit: "円", better: "up" },
        { key: "avgDaysToClose", label: "見積から決着までの日数", value: closed.length ? Math.round((closed.reduce((s, o) => s + ((o.closed_day ?? 0) - (o.quoted_day ?? 0)), 0) / closed.length) * 10) / 10 : 0, unit: "日", better: "down" },
        { key: "staleQuotes", label: "4 日以上連絡していない見積", value: open.filter((o) => day - (o.last_contact_day ?? day) >= 4).length, unit: "件", better: "down" },
      ],
      breakdowns: [
        group("最後に連絡してから決着までの日数ごとの受注率", wait, ["3 日以内", "4 日以上"]),
        group("金額ごとの受注率", size, ["100 万円未満", "100〜300 万円", "300 万円以上"]),
        group("担当者ごとの受注率", (o) => o.owner_name, [...new Set(closed.map((o) => o.owner_name))].sort()),
      ],
    });
  });

  // 過去の商談を書き出す (架空データを作るときだけ使う)
  app.get("/history-dump", (c) => c.json({ today: today(db), opportunities: all(db, "SELECT * FROM opportunities WHERE id LIKE 'o\\_%' ESCAPE '\\'") }));

  return app;
}
