// API。利用者は x-user ヘッダで渡す (v0 は役割の切り替えだけ。本番は Entra ID / Teams SSO)。
// AI は下書きまで。段階の変更・注文の確定・引き継ぎの既読は人の操作でしか起きない。全部 audit_log に残す。
import { Hono, type Context } from "hono";
import type { DatabaseSync } from "node:sqlite";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { all, one, run, id, now, audit, tx, ROOT, type Row } from "./db.ts";
import { loadConfig, whereAiRuns, type AiConfig } from "./ai.ts";
import { draftActivity, draftHandoff, type Claim } from "./draft.ts";
import { diffLines, parseOrderText, scoreCandidates, type OrderLine } from "./match.ts";
import { funnel } from "./funnel.ts";
import { knownTargets, oppsForMatch } from "./seed.ts";
import { goalTree, breakdown, focus, createObjective, rates, METRIC_LABEL } from "./goals.ts";

type Role = "MK" | "IS" | "FS" | "CS" | "ADMIN";
interface User { id: string; name: string; role: Role }

const PHASE_OF_STAGE: Record<string, string> = { qualify: "FS", propose: "FS", quote: "FS", negotiate: "FS", won: "CS", lost: "FS" };
const STAGES = ["qualify", "propose", "quote", "negotiate", "won", "lost"];

export function api(db: DatabaseSync) {
  const app = new Hono();

  const userOf = (c: Context): User => {
    const uid = c.req.header("x-user") ?? "u_admin";
    return one<User>(db, "SELECT id, name, role FROM users WHERE id=?", uid) ?? { id: "u_admin", name: "管理者", role: "ADMIN" };
  };
  const allow = (u: User, roles: Role[]) => u.role === "ADMIN" || roles.includes(u.role);
  const deny = (c: Context, why: string) => c.json({ error: why }, 403);
  const parse = <T>(s: unknown, fallback: T): T => { try { return s ? (JSON.parse(String(s)) as T) : fallback; } catch { return fallback; } };

  // ---------- 共通 ----------
  app.get("/meta", (c) => {
    const cfg = loadConfig();
    return c.json({
      users: all(db, "SELECT id, name, role FROM users ORDER BY rowid"),
      ai: { engine: cfg.engine, where: whereAiRuns(cfg) },
      data_location: `この PC の SQLite (${process.env.CRM_DB ?? "data/crm.db"})。顧客テナントに置く場合は同じ構成を顧客の Azure に載せる`,
      mode: process.env.CRM_MODE === "overlay" ? "overlay" : "standalone",
    });
  });

  // ---------- ホーム: あなたの番 ----------
  app.get("/home", (c) => {
    const u = userOf(c);
    const mine = u.role === "ADMIN" ? "1=1" : "owner_id = ?";
    const p = u.role === "ADMIN" ? [] : [u.id];
    const drafts = all(db, `SELECT id, kind, subject, occurred_at, account_id, (SELECT name FROM accounts a WHERE a.id=activities.account_id) account_name FROM activities WHERE status='draft' AND ${mine} ORDER BY occurred_at DESC`, ...p);
    const handoffs = all(db, `SELECT h.id, h.from_phase, h.to_phase, h.created_at, a.name account_name, (SELECT name FROM users WHERE id=h.from_user) from_name FROM handoffs h JOIN accounts a ON a.id=h.account_id WHERE h.status='sent' ${u.role === "ADMIN" ? "" : "AND h.to_user = ?"} ORDER BY h.created_at`, ...p);
    const orders = allow(u, ["FS", "CS"]) ? all(db, "SELECT id, sender, channel, received_at, status FROM orders WHERE status IN ('unconfirmed','unmatched') ORDER BY received_at DESC") : [];
    const stale = all(db, `SELECT a.id, a.name, a.phase, (SELECT max(occurred_at) FROM activities x WHERE x.account_id=a.id AND x.status='confirmed') last_at FROM accounts a WHERE ${u.role === "ADMIN" ? "1=1" : "a.owner_id = ?"} AND coalesce((SELECT max(occurred_at) FROM activities x WHERE x.account_id=a.id AND x.status='confirmed'), '0') < ? ORDER BY last_at`, ...p, new Date(Date.now() - 14 * 86400_000).toISOString());
    const stalled = allow(u, ["FS"]) ? all(db, `SELECT o.id, o.name, o.stage, o.close_date, a.name account_name FROM opportunities o JOIN accounts a ON a.id=o.account_id WHERE o.stage NOT IN ('won','lost') AND o.close_date < ? ${u.role === "ADMIN" ? "" : "AND o.owner_id = ?"} ORDER BY o.close_date`, new Date(Date.now() + 14 * 86400_000).toISOString().slice(0, 10), ...p) : [];
    const cases = allow(u, ["CS"]) ? all(db, "SELECT k.id, k.subject, k.priority, a.name account_name FROM cases k JOIN accounts a ON a.id=k.account_id WHERE k.status!='closed' AND k.priority='high'") : [];
    const won_no_cs = allow(u, ["FS", "CS"]) ? all(db, "SELECT o.id, o.name, a.name account_name FROM opportunities o JOIN accounts a ON a.id=o.account_id WHERE o.stage='won' AND NOT EXISTS (SELECT 1 FROM handoffs h WHERE h.opportunity_id=o.id AND h.to_phase='CS')") : [];
    return c.json({ user: u, drafts, handoffs, orders, stale, stalled, cases, won_no_cs });
  });

  // ---------- リード (MK / IS) ----------
  app.get("/leads", (c) => c.json(all(db, "SELECT l.*, (SELECT name FROM users WHERE id=l.owner_id) owner_name FROM leads l ORDER BY score DESC")));
  app.post("/leads", async (c) => {
    const u = userOf(c);
    if (!allow(u, ["MK", "IS"])) return deny(c, "リードを追加できるのは MK と IS");
    const b = await c.req.json<{ company: string; name: string; title?: string; email?: string; source: string; campaign?: string }>();
    const lid = id("l");
    run(db, "INSERT INTO leads (id,company,name,title,email,source,campaign,score,status,owner_id,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
      lid, b.company, b.name, b.title ?? null, b.email ?? null, b.source, b.campaign ?? null, 10, "new", u.role === "IS" ? u.id : null, now());
    audit(db, u.id, "lead.create", "lead", lid, b);
    return c.json({ id: lid });
  });
  app.post("/leads/:id/status", async (c) => {
    const u = userOf(c);
    if (!allow(u, ["MK", "IS"])) return deny(c, "リードの状態を変えられるのは MK と IS");
    const { status } = await c.req.json<{ status: string }>();
    run(db, "UPDATE leads SET status=?, owner_id=coalesce(owner_id, ?) WHERE id=?", status, u.role === "IS" ? u.id : null, c.req.param("id"));
    audit(db, u.id, "lead.status", "lead", c.req.param("id"), { status });
    return c.json({ ok: true });
  });
  // 商談化: 取引先と商談を作り、IS→FS の引き継ぎの下書きを返す (送るのは人)
  app.post("/leads/:id/convert", async (c) => {
    const u = userOf(c);
    if (!allow(u, ["IS"])) return deny(c, "商談化できるのは IS");
    const b = await c.req.json<{ opportunity_name: string; fs_user: string }>();
    const lead = one<Row>(db, "SELECT * FROM leads WHERE id=?", c.req.param("id"));
    if (!lead) return c.json({ error: "リードが無い" }, 404);
    const out = tx(db, () => {
      let accId = (one<{ id: string }>(db, "SELECT id FROM accounts WHERE name=?", lead.company))?.id;
      if (!accId) {
        accId = id("a");
        run(db, "INSERT INTO accounts (id,name,owner_id,phase,created_at) VALUES (?,?,?,?,?)", accId, lead.company, b.fs_user, "FS", now());
        run(db, "INSERT INTO contacts (id,account_id,name,title,email) VALUES (?,?,?,?,?)", id("ct"), accId, lead.name, lead.title, lead.email);
      } else run(db, "UPDATE accounts SET phase='FS', owner_id=? WHERE id=?", b.fs_user, accId);
      const oid = id("o");
      run(db, "INSERT INTO opportunities (id,account_id,name,stage,amount,owner_id,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?)", oid, accId, b.opportunity_name, "qualify", 0, b.fs_user, now(), now());
      run(db, "UPDATE leads SET status='converted', converted_account_id=?, converted_opportunity_id=? WHERE id=?", accId, oid, lead.id);
      run(db, "UPDATE activities SET account_id=?, opportunity_id=? WHERE lead_id=?", accId, oid, lead.id);
      audit(db, u.id, "lead.convert", "lead", String(lead.id), { account: accId, opportunity: oid });
      return { account_id: accId, opportunity_id: oid };
    });
    return c.json(out);
  });

  // ---------- 取引先 ----------
  app.get("/accounts", (c) => c.json(all(db, `SELECT a.*, (SELECT name FROM users WHERE id=a.owner_id) owner_name,
      (SELECT count(*) FROM opportunities o WHERE o.account_id=a.id AND o.stage NOT IN ('won','lost')) open_opps,
      (SELECT max(occurred_at) FROM activities x WHERE x.account_id=a.id AND x.status='confirmed') last_activity
    FROM accounts a ORDER BY a.name`)));
  app.get("/accounts/:id", (c) => {
    const aid = c.req.param("id");
    const account = one(db, "SELECT a.*, (SELECT name FROM users WHERE id=a.owner_id) owner_name FROM accounts a WHERE id=?", aid);
    if (!account) return c.json({ error: "取引先が無い" }, 404);
    return c.json({
      account,
      contacts: all(db, "SELECT * FROM contacts WHERE account_id=?", aid),
      opportunities: all(db, "SELECT * FROM opportunities WHERE account_id=? ORDER BY updated_at DESC", aid),
      activities: activitiesWithCitations("account_id=? AND status='confirmed'", aid),
      handoffs: all(db, "SELECT h.*, (SELECT name FROM users WHERE id=h.from_user) from_name, (SELECT name FROM users WHERE id=h.to_user) to_name FROM handoffs h WHERE account_id=? ORDER BY created_at DESC", aid).map(withHandoffCitations),
      cases: all(db, "SELECT * FROM cases WHERE account_id=?", aid),
      orders: all(db, "SELECT id, order_no, received_at, status FROM orders WHERE opportunity_id IN (SELECT id FROM opportunities WHERE account_id=?)", aid),
    });
  });

  function activitiesWithCitations(where: string, ...p: unknown[]) {
    return all<Row>(db, `SELECT x.*, (SELECT name FROM users WHERE id=x.owner_id) owner_name, (SELECT name FROM users WHERE id=x.confirmed_by) confirmed_name FROM activities x WHERE ${where} ORDER BY occurred_at DESC`, ...p)
      .map((a) => ({ ...a, citations: all(db, "SELECT quote, claim FROM citations WHERE owner_type='activity' AND owner_id=?", a.id) }));
  }
  function withHandoffCitations(h: Row) {
    return { ...h, open_questions: parse(h.open_questions, []), citations: all(db, "SELECT c.quote, c.claim, c.activity_id, x.subject FROM citations c LEFT JOIN activities x ON x.id=c.activity_id WHERE c.owner_type='handoff' AND c.owner_id=?", h.id) };
  }

  // ---------- 商談 ----------
  app.get("/opportunities", (c) => c.json(all(db, "SELECT o.*, a.name account_name, (SELECT name FROM users WHERE id=o.owner_id) owner_name FROM opportunities o JOIN accounts a ON a.id=o.account_id ORDER BY o.close_date")));
  app.get("/opportunities/:id", (c) => {
    const oid = c.req.param("id");
    const opp = one(db, "SELECT o.*, a.name account_name, a.phase account_phase, (SELECT name FROM users WHERE id=o.owner_id) owner_name FROM opportunities o JOIN accounts a ON a.id=o.account_id WHERE o.id=?", oid);
    if (!opp) return c.json({ error: "商談が無い" }, 404);
    return c.json({
      opportunity: opp,
      lines: all(db, "SELECT * FROM opportunity_lines WHERE opportunity_id=?", oid),
      activities: activitiesWithCitations("opportunity_id=? AND status='confirmed'", oid),
      handoffs: all(db, "SELECT h.*, (SELECT name FROM users WHERE id=h.from_user) from_name, (SELECT name FROM users WHERE id=h.to_user) to_name FROM handoffs h WHERE opportunity_id=?", oid).map(withHandoffCitations),
      orders: all(db, "SELECT * FROM orders WHERE opportunity_id=?", oid).map((o) => ({ ...o, lines: parse(o.lines_json, []), diffs: all(db, "SELECT * FROM order_diffs WHERE order_id=?", o.id) })),
    });
  });
  app.post("/opportunities/:id/stage", async (c) => {
    const u = userOf(c);
    if (!allow(u, ["FS"])) return deny(c, "商談の段階を変えられるのは FS");
    const { stage, lost_reason } = await c.req.json<{ stage: string; lost_reason?: string }>();
    if (!STAGES.includes(stage)) return c.json({ error: "段階が不正" }, 400);
    const oid = c.req.param("id");
    tx(db, () => {
      run(db, "UPDATE opportunities SET stage=?, lost_reason=?, updated_at=? WHERE id=?", stage, stage === "lost" ? lost_reason ?? null : null, now(), oid);
      run(db, "UPDATE accounts SET phase=? WHERE id=(SELECT account_id FROM opportunities WHERE id=?) AND phase != 'CS'", PHASE_OF_STAGE[stage], oid);
      audit(db, u.id, "opportunity.stage", "opportunity", oid, { stage, lost_reason });
    });
    return c.json({ ok: true, suggest_handoff: stage === "won" ? { from: "FS", to: "CS" } : null });
  });

  // ---------- 活動: 取り込み → 下書き → 確定 ----------
  app.get("/activities/drafts", (c) => c.json(all<Row>(db, "SELECT x.*, a.name account_name, o.name opportunity_name FROM activities x LEFT JOIN accounts a ON a.id=x.account_id LEFT JOIN opportunities o ON o.id=x.opportunity_id WHERE x.status='draft' ORDER BY occurred_at DESC")
    .map((x) => ({ ...x, draft: parse(x.draft_json, {}) }))));
  app.post("/activities/capture", async (c) => {
    const u = userOf(c);
    const b = await c.req.json<{ text: string; kind?: string; subject?: string }>();
    if (!b.text?.trim()) return c.json({ error: "本文が空" }, 400);
    const d = await draftActivity(b.text, knownTargets(db));
    const xid = id("x");
    run(db, "INSERT INTO activities (id,kind,subject,occurred_at,account_id,opportunity_id,owner_id,source_text,draft_json,draft_engine,status) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
      xid, b.kind ?? "note", b.subject ?? b.text.slice(0, 24), now(), d.account_id, d.opportunity_id, u.id, b.text,
      JSON.stringify({ account_reasons: d.account_reasons, summary: d.summary, claims: d.claims }), d.engine, "draft");
    audit(db, u.id, "activity.capture", "activity", xid, { engine: d.engine });
    return c.json({ id: xid, ...d });
  });
  app.post("/activities/:id/confirm", async (c) => {
    const u = userOf(c);
    const xid = c.req.param("id");
    const act = one<Row>(db, "SELECT * FROM activities WHERE id=? AND status='draft'", xid);
    if (!act) return c.json({ error: "下書きが無い" }, 404);
    const b = await c.req.json<{ account_id: string | null; opportunity_id: string | null; summary: string; claims: Claim[] }>();
    // 出典は元の文にあるものだけ。人が手で書いた引用でも、元の文に無ければ記録しない
    const claims = (b.claims ?? []).filter((x) => x.quote && String(act.source_text).includes(x.quote));
    tx(db, () => {
      run(db, "UPDATE activities SET account_id=?, opportunity_id=?, summary=?, status='confirmed', confirmed_by=?, confirmed_at=? WHERE id=?", b.account_id, b.opportunity_id, b.summary, u.id, now(), xid);
      claims.forEach((x, i) => run(db, "INSERT INTO citations (id,owner_type,owner_id,activity_id,quote,claim) VALUES (?,?,?,?,?,?)", `${xid}_c${i}`, "activity", xid, xid, x.quote, `[${x.label}] ${x.claim}`));
      audit(db, u.id, "activity.confirm", "activity", xid, { account_id: b.account_id, opportunity_id: b.opportunity_id, citations: claims.length, dropped: (b.claims?.length ?? 0) - claims.length });
    });
    return c.json({ ok: true, citations: claims.length });
  });
  app.post("/activities/:id/discard", (c) => {
    const u = userOf(c);
    run(db, "UPDATE activities SET status='discarded' WHERE id=? AND status='draft'", c.req.param("id"));
    audit(db, u.id, "activity.discard", "activity", c.req.param("id"));
    return c.json({ ok: true });
  });

  // ---------- 引き継ぎ ----------
  app.post("/handoffs/draft", async (c) => {
    const b = await c.req.json<{ account_id: string; opportunity_id?: string; from_phase: string; to_phase: string }>();
    const account = one<{ name: string }>(db, "SELECT name FROM accounts WHERE id=?", b.account_id);
    if (!account) return c.json({ error: "取引先が無い" }, 404);
    const acts = all<{ id: string; subject: string; occurred_at: string }>(db, "SELECT id, subject, occurred_at FROM activities WHERE account_id=? AND status='confirmed' ORDER BY occurred_at", b.account_id)
      .map((a) => ({ ...a, claims: all<{ quote: string; claim: string }>(db, "SELECT quote, claim FROM citations WHERE owner_type='activity' AND owner_id=?", a.id).map((x) => {
        const m = x.claim.match(/^\[(.+?)\]\s*(.*)$/);
        return { label: m?.[1] ?? "その他", claim: m?.[2] ?? x.claim, quote: x.quote };
      }) }));
    return c.json(await draftHandoff(account, b.from_phase, b.to_phase, acts));
  });
  app.post("/handoffs", async (c) => {
    const u = userOf(c);
    const b = await c.req.json<{ account_id: string; opportunity_id?: string; from_phase: string; to_phase: string; to_user: string; brief: string; open_questions: string[]; citations: (Claim & { activity_id: string })[]; engine: string }>();
    const hid = id("h");
    tx(db, () => {
      run(db, "INSERT INTO handoffs (id,account_id,opportunity_id,from_phase,to_phase,from_user,to_user,brief,open_questions,engine,status,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
        hid, b.account_id, b.opportunity_id ?? null, b.from_phase, b.to_phase, u.id, b.to_user, b.brief, JSON.stringify(b.open_questions ?? []), b.engine, "sent", now());
      (b.citations ?? []).forEach((x, i) => run(db, "INSERT INTO citations (id,owner_type,owner_id,activity_id,quote,claim) VALUES (?,?,?,?,?,?)", `${hid}_c${i}`, "handoff", hid, x.activity_id, x.quote, `[${x.label}] ${x.claim}`));
      if (b.to_phase === "CS") run(db, "UPDATE accounts SET phase='CS', owner_id=?, health=coalesce(health, 70) WHERE id=?", b.to_user, b.account_id);
      audit(db, u.id, "handoff.send", "handoff", hid, { from: b.from_phase, to: b.to_phase, to_user: b.to_user });
    });
    return c.json({ id: hid });
  });
  app.get("/handoffs", (c) => c.json(all(db, "SELECT h.*, a.name account_name, (SELECT name FROM users WHERE id=h.from_user) from_name, (SELECT name FROM users WHERE id=h.to_user) to_name FROM handoffs h JOIN accounts a ON a.id=h.account_id ORDER BY h.created_at DESC").map(withHandoffCitations)));
  app.post("/handoffs/:id/ack", (c) => {
    const u = userOf(c);
    const h = one<Row>(db, "SELECT * FROM handoffs WHERE id=?", c.req.param("id"));
    if (!h) return c.json({ error: "引き継ぎが無い" }, 404);
    if (u.role !== "ADMIN" && h.to_user !== u.id) return deny(c, "既読にできるのは受け取る人だけ");
    run(db, "UPDATE handoffs SET status='acknowledged', acknowledged_at=? WHERE id=?", now(), h.id);
    audit(db, u.id, "handoff.ack", "handoff", String(h.id));
    return c.json({ ok: true });
  });

  // ---------- 注文の確定 ----------
  app.get("/orders", (c) => c.json(all(db, "SELECT o.id, o.received_at, o.channel, o.sender, o.quote_no, o.order_no, o.status, o.opportunity_id, (SELECT name FROM opportunities WHERE id=o.opportunity_id) opportunity_name, (SELECT count(*) FROM order_diffs d WHERE d.order_id=o.id AND d.resolved=0) open_diffs FROM orders o ORDER BY o.received_at DESC")));
  app.get("/orders/:id", (c) => {
    const o = one<Row>(db, "SELECT * FROM orders WHERE id=?", c.req.param("id"));
    if (!o) return c.json({ error: "注文が無い" }, 404);
    const lines = parse<OrderLine[]>(o.lines_json, []);
    const cands = parse<{ opportunity_id: string; score: number; reasons: string[] }[]>(o.candidates_json, []).map((k) => {
      const opp = one<Row>(db, "SELECT o.*, a.name account_name FROM opportunities o JOIN accounts a ON a.id=o.account_id WHERE o.id=?", k.opportunity_id);
      const oppLines = all<OrderLine>(db, "SELECT product_code, product_name, quantity, unit_price FROM opportunity_lines WHERE opportunity_id=?", k.opportunity_id);
      return { ...k, opportunity: opp, lines: oppLines, diffs: diffLines(lines, oppLines) };
    });
    return c.json({ order: { ...o, lines }, candidates: cands, diffs: all(db, "SELECT * FROM order_diffs WHERE order_id=?", o.id) });
  });
  app.post("/orders/paste", async (c) => {
    const u = userOf(c);
    if (!allow(u, ["FS", "CS"])) return deny(c, "注文を取り込めるのは FS と CS");
    const { text, channel } = await c.req.json<{ text: string; channel?: "fax" | "email" | "paste" }>();
    const p = parseOrderText(text);
    const cands = scoreCandidates(p, oppsForMatch(db));
    const rid = id("r");
    run(db, "INSERT INTO orders (id,received_at,channel,sender,raw_text,quote_no,order_no,lines_json,due_date,status,candidates_json) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
      rid, now(), channel ?? "paste", p.sender || "(社名を読み取れず)", text, p.quote_no, p.order_no, JSON.stringify(p.lines), p.due_date, cands.length ? "unconfirmed" : "unmatched", JSON.stringify(cands));
    audit(db, u.id, "order.paste", "order", rid, { lines: p.lines.length, candidates: cands.length });
    return c.json({ id: rid, parsed: p, candidates: cands });
  });
  app.post("/orders/:id/confirm", async (c) => {
    const u = userOf(c);
    if (!allow(u, ["FS", "CS"])) return deny(c, "注文を確定できるのは FS と CS");
    const { opportunity_id } = await c.req.json<{ opportunity_id: string }>();
    const o = one<Row>(db, "SELECT * FROM orders WHERE id=? AND status!='confirmed'", c.req.param("id"));
    if (!o) return c.json({ error: "未確定の注文が無い" }, 404);
    const lines = parse<OrderLine[]>(o.lines_json, []);
    const oppLines = all<OrderLine>(db, "SELECT product_code, product_name, quantity, unit_price FROM opportunity_lines WHERE opportunity_id=?", opportunity_id);
    const diffs = diffLines(lines, oppLines);
    tx(db, () => {
      run(db, "UPDATE orders SET status='confirmed', opportunity_id=?, confirmed_by=?, confirmed_at=? WHERE id=?", opportunity_id, u.id, now(), o.id);
      // 商談の数量は黙って書き換えない。ずれは差異一覧に残し、人が直す
      diffs.forEach((d) => run(db, "INSERT INTO order_diffs (id,order_id,field,product_code,order_value,opportunity_value) VALUES (?,?,?,?,?,?)", id("d"), o.id, d.field, d.product_code, d.order_value, d.opportunity_value));
      run(db, "UPDATE opportunities SET stage='won', updated_at=? WHERE id=?", now(), opportunity_id);
      run(db, "UPDATE accounts SET phase=CASE WHEN phase='CS' THEN 'CS' ELSE 'FS' END WHERE id=(SELECT account_id FROM opportunities WHERE id=?)", opportunity_id);
      run(db, "INSERT INTO citations (id,owner_type,owner_id,activity_id,quote,claim) VALUES (?,?,?,?,?,?)", id("cit"), "order", o.id, null, String(o.raw_text).split("\n").slice(0, 4).join(" / "), `[受注] 注文 ${o.order_no ?? o.id} を商談の結果として確定`);
      audit(db, u.id, "order.confirm", "order", String(o.id), { opportunity_id, diffs: diffs.length });
    });
    return c.json({ ok: true, diffs, suggest_handoff: { from: "FS", to: "CS" } });
  });
  app.post("/orders/:id/unmatched", (c) => {
    const u = userOf(c);
    run(db, "UPDATE orders SET status='unmatched' WHERE id=? AND status='unconfirmed'", c.req.param("id"));
    audit(db, u.id, "order.unmatched", "order", c.req.param("id"));
    return c.json({ ok: true });
  });
  app.post("/order-diffs/:id/resolve", async (c) => {
    const u = userOf(c);
    const { note } = await c.req.json<{ note?: string }>();
    run(db, "UPDATE order_diffs SET resolved=1, note=? WHERE id=?", note ?? null, c.req.param("id"));
    audit(db, u.id, "order_diff.resolve", "order_diff", c.req.param("id"), { note });
    return c.json({ ok: true });
  });
  app.get("/order-diffs", (c) => c.json(all(db, "SELECT d.*, o.sender, o.order_no FROM order_diffs d JOIN orders o ON o.id=d.order_id ORDER BY d.resolved, o.received_at DESC")));

  // ---------- CS ----------
  app.get("/cases", (c) => c.json(all(db, "SELECT k.*, a.name account_name, a.health FROM cases k JOIN accounts a ON a.id=k.account_id ORDER BY CASE k.priority WHEN 'high' THEN 0 WHEN 'medium' THEN 1 ELSE 2 END")));
  app.post("/cases", async (c) => {
    const u = userOf(c);
    const b = await c.req.json<{ account_id: string; subject: string; priority: string }>();
    const kid = id("k");
    run(db, "INSERT INTO cases (id,account_id,subject,priority,status,owner_id,created_at) VALUES (?,?,?,?,?,?,?)", kid, b.account_id, b.subject, b.priority, "new", u.id, now());
    audit(db, u.id, "case.create", "case", kid, b);
    return c.json({ id: kid });
  });
  app.post("/cases/:id/status", async (c) => {
    const u = userOf(c);
    const { status } = await c.req.json<{ status: string }>();
    run(db, "UPDATE cases SET status=? WHERE id=?", status, c.req.param("id"));
    audit(db, u.id, "case.status", "case", c.req.param("id"), { status });
    return c.json({ ok: true });
  });

  // ---------- 目標の分解 (目的 → ゴール → ToDo) ----------
  app.get("/goals", (c) => {
    const owner = c.req.query("owner") || null;
    return c.json({ tree: goalTree(db, owner), rates: rates(db), metrics: METRIC_LABEL });
  });
  app.post("/goals", async (c) => {
    const u = userOf(c);
    const b = await c.req.json<{ parent_id?: string; title: string; metric?: string; target?: number; period_start?: string; period_end?: string; owner_id?: string; phase?: string; due_date?: string }>();
    if (!b.title?.trim()) return c.json({ error: "題名が空" }, 400);
    if (!b.parent_id) {
      if (!allow(u, [])) return deny(c, "目的を立てられるのは管理者");
      const gid = createObjective(db, { title: b.title, metric: b.metric, target: b.target, period_start: b.period_start ?? now().slice(0, 10), period_end: b.period_end ?? now().slice(0, 10), owner_id: b.owner_id });
      audit(db, u.id, "goal.objective", "goal", gid, b);
      return c.json({ id: gid });
    }
    const parent = one<Row>(db, "SELECT * FROM goals WHERE id=?", b.parent_id);
    if (!parent) return c.json({ error: "親が無い" }, 404);
    const gid = id(parent.level === "objective" ? "g" : "t");
    run(db, "INSERT INTO goals (id,parent_id,level,title,phase,owner_id,period_start,period_end,due_date,rationale,priority,source,status,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
      gid, parent.id, parent.level === "objective" ? "kpi" : "todo", b.title, b.phase ?? parent.phase ?? u.role, b.owner_id ?? u.id, parent.period_start, parent.period_end, b.due_date ?? null, "手で追加", 3, "manual", "open", now());
    audit(db, u.id, "goal.add", "goal", gid, b);
    return c.json({ id: gid });
  });
  app.post("/goals/:id/breakdown", async (c) => {
    const u = userOf(c);
    if (!allow(u, [])) return deny(c, "分解し直せるのは管理者");
    try {
      const r = await breakdown(db, c.req.param("id"));
      audit(db, u.id, "goal.breakdown", "goal", c.req.param("id"), r);
      return c.json(r);
    } catch (e) { return c.json({ error: String((e as Error).message) }, 404); }
  });
  app.post("/goals/:id/done", async (c) => {
    const u = userOf(c);
    const { done } = await c.req.json<{ done: boolean }>();
    const g = one<Row>(db, "SELECT * FROM goals WHERE id=? AND level='todo'", c.req.param("id"));
    if (!g) return c.json({ error: "ToDo が無い" }, 404);
    if (u.role !== "ADMIN" && g.owner_id && g.owner_id !== u.id) return deny(c, "自分の ToDo だけ完了にできる");
    run(db, "UPDATE goals SET status=?, done_at=? WHERE id=?", done ? "done" : "open", done ? now() : null, g.id);
    audit(db, u.id, done ? "goal.done" : "goal.reopen", "goal", String(g.id));
    return c.json({ ok: true });
  });
  app.get("/focus", (c) => { const u = userOf(c); return c.json(focus(db, u.id, u.role)); });

  // ---------- 指標・監査・設定・書き出し ----------
  app.get("/funnel", (c) => c.json(funnel(db)));
  app.get("/audit", (c) => c.json(all(db, "SELECT l.*, (SELECT name FROM users WHERE id=l.user_id) user_name FROM audit_log l ORDER BY id DESC LIMIT 200")));
  app.get("/settings/ai", (c) => { const cfg = loadConfig(); return c.json({ ...cfg, http: cfg.http ? { ...cfg.http, api_key: cfg.http.api_key ? "••••" : "" } : undefined, where: whereAiRuns(cfg) }); });
  app.post("/settings/ai", async (c) => {
    const u = userOf(c);
    if (u.role !== "ADMIN") return deny(c, "AI の設定を変えられるのは管理者");
    const b = await c.req.json<AiConfig>();
    const prev = loadConfig();
    if (b.http && b.http.api_key === "••••") b.http.api_key = prev.http?.api_key;
    writeFileSync(join(ROOT, "data", "llm.json"), JSON.stringify(b, null, 2));
    audit(db, u.id, "settings.ai", "settings", "ai", { engine: b.engine });
    return c.json({ ok: true, where: whereAiRuns(b) });
  });

  // Salesforce の標準オブジェクトの列名で書き出す (取り込みツールにそのまま渡せる形)
  const EXPORTS: Record<string, { sql: string; cols: [string, string][] }> = {
    Account: { sql: "SELECT * FROM accounts", cols: [["Id", "id"], ["Name", "name"], ["Industry", "industry"], ["NumberOfEmployees", "employees"], ["BillingState", "prefecture"], ["OwnerId", "owner_id"]] },
    Contact: { sql: "SELECT * FROM contacts", cols: [["Id", "id"], ["AccountId", "account_id"], ["LastName", "name"], ["Title", "title"], ["Email", "email"], ["Phone", "phone"]] },
    Lead: { sql: "SELECT * FROM leads", cols: [["Id", "id"], ["Company", "company"], ["LastName", "name"], ["Title", "title"], ["Email", "email"], ["LeadSource", "source"], ["Status", "status"]] },
    Opportunity: { sql: "SELECT * FROM opportunities", cols: [["Id", "id"], ["AccountId", "account_id"], ["Name", "name"], ["StageName", "stage"], ["Amount", "amount"], ["CloseDate", "close_date"], ["NextStep", "next_step"], ["OwnerId", "owner_id"]] },
    Task: { sql: "SELECT * FROM activities WHERE status='confirmed'", cols: [["Id", "id"], ["WhatId", "opportunity_id"], ["Subject", "subject"], ["ActivityDate", "occurred_at"], ["Description", "summary"], ["OwnerId", "owner_id"]] },
  };
  app.get("/export/:object", (c) => {
    const spec = EXPORTS[c.req.param("object").replace(/\.csv$/, "")];
    if (!spec) return c.json({ error: "対象外", objects: Object.keys(EXPORTS) }, 404);
    const esc = (v: unknown) => { const s = v == null ? "" : String(v); return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s; };
    const rows = all<Row>(db, spec.sql);
    const csv = [spec.cols.map(([h]) => h).join(","), ...rows.map((r) => spec.cols.map(([, k]) => esc(r[k])).join(","))].join("\n");
    audit(db, userOf(c).id, "export", c.req.param("object"), undefined, { rows: rows.length });
    return c.body("﻿" + csv, 200, { "content-type": "text/csv; charset=utf-8" });
  });

  return app;
}
