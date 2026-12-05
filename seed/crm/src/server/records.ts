// Salesforce 風の汎用レコード API (sObject の describe / 一覧 / 1 件 / 作成 / 更新 / 削除、検索、レポート)。
// /lightning の画面はこれだけで動く。項目の定義 (OBJECTS) が画面のフォーム・一覧・詳細の元になる。
import { Hono, type Context } from "hono";
import type { DatabaseSync } from "node:sqlite";
import { all, one, run, id, now, audit, type Row } from "./db.ts";

type FieldType = "text" | "textarea" | "number" | "currency" | "date" | "datetime" | "picklist" | "reference" | "email" | "phone" | "percent" | "checkbox";
export interface Field { name: string; col: string; label: string; type: FieldType; required?: boolean; values?: [string, string][]; ref?: string; readonly?: boolean; list?: boolean; section?: string }
interface ObjectDef { name: string; label: string; plural: string; table: string; prefix: string; nameField: string; icon: string; color: string; fields: Field[]; where?: string; defaults?: Record<string, unknown> }

const STAGES: [string, string][] = [["qualify", "見極め"], ["propose", "提案"], ["quote", "見積"], ["negotiate", "交渉"], ["won", "成立 (受注)"], ["lost", "不成立 (失注)"]];
const USERS_REF = "User";

export const OBJECTS: Record<string, ObjectDef> = {
  Account: {
    name: "Account", label: "取引先", plural: "取引先", table: "accounts", prefix: "a", nameField: "name", icon: "account", color: "#7f8de1",
    defaults: { phase: "MK" },
    fields: [
      { name: "Name", col: "name", label: "取引先名", type: "text", required: true, list: true, section: "取引先情報" },
      { name: "Industry", col: "industry", label: "業種", type: "text", list: true, section: "取引先情報" },
      { name: "NumberOfEmployees", col: "employees", label: "従業員数", type: "number", list: true, section: "取引先情報" },
      { name: "BillingState", col: "prefecture", label: "都道府県", type: "text", list: true, section: "住所情報" },
      { name: "OwnerId", col: "owner_id", label: "取引先 所有者", type: "reference", ref: USERS_REF, list: true, section: "取引先情報" },
      { name: "Phase__c", col: "phase", label: "The Model の段", type: "picklist", values: [["MK", "マーケティング"], ["IS", "インサイドセールス"], ["FS", "フィールドセールス"], ["CS", "カスタマーサクセス"]], list: true, section: "取引先情報" },
      { name: "Health__c", col: "health", label: "健全度", type: "percent", section: "カスタマーサクセス" },
    ],
  },
  Contact: {
    name: "Contact", label: "取引先責任者", plural: "取引先責任者", table: "contacts", prefix: "ct", nameField: "name", icon: "contact", color: "#a094ed",
    fields: [
      { name: "Name", col: "name", label: "氏名", type: "text", required: true, list: true, section: "取引先責任者情報" },
      { name: "AccountId", col: "account_id", label: "取引先名", type: "reference", ref: "Account", required: true, list: true, section: "取引先責任者情報" },
      { name: "Title", col: "title", label: "役職", type: "text", list: true, section: "取引先責任者情報" },
      { name: "Email", col: "email", label: "メール", type: "email", list: true, section: "取引先責任者情報" },
      { name: "Phone", col: "phone", label: "電話", type: "phone", list: true, section: "取引先責任者情報" },
      { name: "DecisionMaker__c", col: "is_decision_maker", label: "決裁者", type: "checkbox", section: "取引先責任者情報" },
    ],
  },
  Lead: {
    name: "Lead", label: "リード", plural: "リード", table: "leads", prefix: "l", nameField: "name", icon: "lead", color: "#f88962",
    defaults: { status: "new", score: 10 },
    fields: [
      { name: "Name", col: "name", label: "氏名", type: "text", required: true, list: true, section: "リード情報" },
      { name: "Company", col: "company", label: "会社名", type: "text", required: true, list: true, section: "リード情報" },
      { name: "Title", col: "title", label: "役職", type: "text", section: "リード情報" },
      { name: "Email", col: "email", label: "メール", type: "email", list: true, section: "リード情報" },
      { name: "LeadSource", col: "source", label: "リードソース", type: "picklist", required: true, values: [["展示会", "展示会"], ["Web 資料", "Web 資料"], ["Web 問い合わせ", "Web 問い合わせ"], ["セミナー", "セミナー"], ["紹介", "紹介"]], list: true, section: "リード情報" },
      { name: "Campaign__c", col: "campaign", label: "キャンペーン", type: "text", section: "リード情報" },
      { name: "Status", col: "status", label: "リード状況", type: "picklist", values: [["new", "新規"], ["working", "対応中"], ["mql", "MQL"], ["sql", "SQL"], ["converted", "取引開始済み"], ["disqualified", "対象外"]], list: true, section: "リード情報" },
      { name: "Score__c", col: "score", label: "スコア", type: "number", list: true, section: "リード情報" },
      { name: "OwnerId", col: "owner_id", label: "リード所有者", type: "reference", ref: USERS_REF, list: true, section: "リード情報" },
      { name: "CreatedDate", col: "created_at", label: "作成日", type: "datetime", readonly: true, section: "システム情報" },
    ],
  },
  Opportunity: {
    name: "Opportunity", label: "商談", plural: "商談", table: "opportunities", prefix: "o", nameField: "name", icon: "opportunity", color: "#fcb95b",
    defaults: { stage: "qualify", amount: 0 },
    fields: [
      { name: "Name", col: "name", label: "商談名", type: "text", required: true, list: true, section: "商談情報" },
      { name: "AccountId", col: "account_id", label: "取引先名", type: "reference", ref: "Account", required: true, list: true, section: "商談情報" },
      { name: "StageName", col: "stage", label: "フェーズ", type: "picklist", required: true, values: STAGES, list: true, section: "商談情報" },
      { name: "Amount", col: "amount", label: "金額", type: "currency", list: true, section: "商談情報" },
      { name: "CloseDate", col: "close_date", label: "完了予定日", type: "date", required: true, list: true, section: "商談情報" },
      { name: "OwnerId", col: "owner_id", label: "商談 所有者", type: "reference", ref: USERS_REF, list: true, section: "商談情報" },
      { name: "QuoteNo__c", col: "quote_no", label: "見積番号", type: "text", section: "商談情報" },
      { name: "NextStep", col: "next_step", label: "次のステップ", type: "text", section: "追加情報" },
      { name: "LossReason__c", col: "lost_reason", label: "失注理由", type: "text", section: "追加情報" },
      { name: "LastModifiedDate", col: "updated_at", label: "最終更新日", type: "datetime", readonly: true, section: "システム情報" },
    ],
  },
  Case: {
    name: "Case", label: "ケース", plural: "ケース", table: "cases", prefix: "k", nameField: "subject", icon: "case", color: "#f2cf5b",
    defaults: { status: "new", priority: "medium" },
    fields: [
      { name: "Subject", col: "subject", label: "件名", type: "text", required: true, list: true, section: "ケース情報" },
      { name: "AccountId", col: "account_id", label: "取引先名", type: "reference", ref: "Account", required: true, list: true, section: "ケース情報" },
      { name: "Priority", col: "priority", label: "優先度", type: "picklist", values: [["high", "高"], ["medium", "中"], ["low", "低"]], list: true, section: "ケース情報" },
      { name: "Status", col: "status", label: "状況", type: "picklist", values: [["new", "新規"], ["working", "対応中"], ["closed", "クローズ"]], list: true, section: "ケース情報" },
      { name: "OwnerId", col: "owner_id", label: "ケース所有者", type: "reference", ref: USERS_REF, list: true, section: "ケース情報" },
      { name: "CreatedDate", col: "created_at", label: "作成日", type: "datetime", readonly: true, list: true, section: "システム情報" },
    ],
  },
  Task: {
    name: "Task", label: "ToDo", plural: "ToDo", table: "tasks", prefix: "tk", nameField: "subject", icon: "task", color: "#4bc076",
    defaults: { kind: "task", status: "open", priority: "normal" },
    fields: [
      { name: "Subject", col: "subject", label: "件名", type: "text", required: true, list: true, section: "ToDo 情報" },
      { name: "ActivityDate", col: "due_at", label: "期日", type: "date", list: true, section: "ToDo 情報" },
      { name: "Status", col: "status", label: "状況", type: "picklist", values: [["open", "未着手"], ["completed", "完了"]], list: true, section: "ToDo 情報" },
      { name: "Priority", col: "priority", label: "優先度", type: "picklist", values: [["high", "高"], ["normal", "中"], ["low", "低"]], list: true, section: "ToDo 情報" },
      { name: "WhatId", col: "what_id", label: "関連先", type: "reference", ref: "Any", list: true, section: "ToDo 情報" },
      { name: "OwnerId", col: "owner_id", label: "任命先", type: "reference", ref: USERS_REF, list: true, section: "ToDo 情報" },
      { name: "Description", col: "description", label: "コメント", type: "textarea", section: "ToDo 情報" },
    ],
  },
};

const TABLE_OF: Record<string, string> = { a: "Account", ct: "Contact", l: "Lead", o: "Opportunity", k: "Case", tk: "Task" };
/** id の頭から sObject を当てる (a01 → Account、o03 → Opportunity) */
export function objectOfId(rid: string): string | null {
  const m = rid.match(/^([a-z]+)/);
  if (!m) return null;
  if (rid.startsWith("ct")) return "Contact";
  if (rid.startsWith("tk")) return "Task";
  return TABLE_OF[m[1]] ?? null;
}

export function records(db: DatabaseSync) {
  const app = new Hono();
  const userOf = (c: Context) => one<{ id: string; name: string; role: string }>(db, "SELECT id, name, role FROM users WHERE id=?", c.req.header("x-user") ?? "u_admin") ?? { id: "u_admin", name: "管理者", role: "ADMIN" };

  const nameOf = (obj: string, rid: unknown): string | null => {
    if (!rid) return null;
    if (obj === USERS_REF) return one<{ name: string }>(db, "SELECT name FROM users WHERE id=?", rid)?.name ?? null;
    const o = OBJECTS[obj === "Any" ? objectOfId(String(rid)) ?? "" : obj];
    if (!o) return null;
    return one<{ n: string }>(db, `SELECT ${o.nameField} n FROM ${o.table} WHERE id=?`, rid)?.n ?? null;
  };
  const shape = (o: ObjectDef, r: Row) => {
    const out: Record<string, unknown> = { Id: r.id };
    for (const f of o.fields) {
      out[f.name] = r[f.col];
      if (f.type === "reference" && r[f.col]) {
        out[`${f.name}__name`] = nameOf(f.ref!, r[f.col]);
        if (f.ref === "Any") out[`${f.name}__type`] = objectOfId(String(r[f.col]));
      }
    }
    return out;
  };
  const objOr404 = (c: Context) => OBJECTS[c.req.param("obj") ?? ""];

  app.get("/sobjects", (c) => c.json(Object.values(OBJECTS).map(({ name, label, plural, icon, color }) => ({ name, label, plural, icon, color }))));
  app.get("/sobjects/:obj/describe", (c) => {
    const o = objOr404(c);
    if (!o) return c.json({ error: "その sObject は無い" }, 404);
    return c.json({ name: o.name, label: o.label, plural: o.plural, icon: o.icon, color: o.color, nameField: o.fields.find((f) => f.col === o.nameField)?.name, fields: o.fields.map(({ col, ...f }) => f) });
  });

  app.get("/sobjects/:obj", (c) => {
    const o = objOr404(c);
    if (!o) return c.json({ error: "その sObject は無い" }, 404);
    const u = userOf(c);
    const view = c.req.query("view") ?? "all";
    const q = c.req.query("q")?.trim();
    const sort = c.req.query("sort");
    const dir = c.req.query("dir") === "asc" ? "ASC" : "DESC";
    const where: string[] = [];
    const p: unknown[] = [];
    if (o.name === "Task") where.push("kind='task'");
    if (view === "mine" && o.fields.some((f) => f.col === "owner_id")) { where.push("owner_id = ?"); p.push(u.id); }
    if (view === "open") {
      if (o.name === "Opportunity") where.push("stage NOT IN ('won','lost')");
      if (o.name === "Case" || o.name === "Task") where.push("status NOT IN ('closed','completed')");
      if (o.name === "Lead") where.push("status NOT IN ('converted','disqualified')");
    }
    if (view === "won" && o.name === "Opportunity") where.push("stage='won'");
    if (q) { where.push(`${o.nameField} LIKE ?`); p.push(`%${q}%`); }
    // リストの絞り込み: ?f_StageName=quote&f_OwnerId=u_fs1 (項目は定義にあるものだけ)
    for (const [k, v] of Object.entries(c.req.queries())) {
      if (!k.startsWith("f_")) continue;
      const f = o.fields.find((x) => x.name === k.slice(2));
      if (!f || !v?.[0]) continue;
      where.push(`${f.col} IN (${v[0].split(",").map(() => "?").join(",")})`); p.push(...v[0].split(","));
    }
    const sf = o.fields.find((f) => f.name === sort);
    const order = sf ? `${sf.col} ${dir}` : o.fields.some((f) => f.col === "updated_at") ? "updated_at DESC" : o.fields.some((f) => f.col === "created_at") ? "created_at DESC" : `${o.nameField} ASC`;
    const rows = all<Row>(db, `SELECT * FROM ${o.table} ${where.length ? `WHERE ${where.join(" AND ")}` : ""} ORDER BY ${order} LIMIT 500`, ...p);
    return c.json({ total: rows.length, records: rows.map((r) => shape(o, r)) });
  });

  app.get("/sobjects/:obj/:id", (c) => {
    const o = objOr404(c);
    if (!o) return c.json({ error: "その sObject は無い" }, 404);
    const rid = c.req.param("id");
    const r = one<Row>(db, `SELECT * FROM ${o.table} WHERE id=?`, rid);
    if (!r) return c.json({ error: "レコードが無い" }, 404);
    const u = userOf(c);
    const related: Record<string, unknown[]> = {};
    const rel = (key: string, objName: string, sql: string, ...pp: unknown[]) => { related[key] = all<Row>(db, sql, ...pp).map((x) => shape(OBJECTS[objName], x)); };
    if (o.name === "Account") {
      rel("Contacts", "Contact", "SELECT * FROM contacts WHERE account_id=?", rid);
      rel("Opportunities", "Opportunity", "SELECT * FROM opportunities WHERE account_id=? ORDER BY updated_at DESC", rid);
      rel("Cases", "Case", "SELECT * FROM cases WHERE account_id=?", rid);
    }
    if (o.name === "Opportunity") {
      related.Products = all(db, "SELECT * FROM opportunity_lines WHERE opportunity_id=?", rid);
      rel("Contacts", "Contact", "SELECT * FROM contacts WHERE account_id=?", r.account_id);
    }
    if (o.name === "Contact") rel("Opportunities", "Opportunity", "SELECT * FROM opportunities WHERE account_id=?", r.account_id);
    const accountId = o.name === "Account" ? rid : (r.account_id as string | undefined);
    const tasks = all<Row>(db, `SELECT t.*, (SELECT name FROM users WHERE id=t.owner_id) owner_name FROM tasks t WHERE what_id=? ${o.name === "Account" ? "OR what_id IN (SELECT id FROM opportunities WHERE account_id=?)" : ""} ORDER BY due_at`, rid, ...(o.name === "Account" ? [rid] : []));
    const activities = all<Row>(db, `SELECT x.*, (SELECT name FROM users WHERE id=x.owner_id) owner_name FROM activities x WHERE status='confirmed' AND (${o.name === "Opportunity" ? "opportunity_id=?" : o.name === "Lead" ? "lead_id=?" : "account_id=?"}) ORDER BY occurred_at DESC`, o.name === "Opportunity" || o.name === "Lead" ? rid : accountId ?? "")
      .map((x) => ({ ...x, citations: all(db, "SELECT quote, claim FROM citations WHERE owner_type='activity' AND owner_id=?", x.id) }));
    const followed = !!one(db, "SELECT 1 FROM follows WHERE user_id=? AND record_id=?", u.id, rid);
    // 項目の変更履歴 (監査ログから)
    const history = all<Row>(db, "SELECT l.at, l.action, l.detail, (SELECT name FROM users WHERE id=l.user_id) user_name FROM audit_log l WHERE target_id=? ORDER BY id DESC LIMIT 30", rid)
      .map((h) => ({ ...h, detail: (() => { try { return JSON.parse(String(h.detail ?? "null")); } catch { return null; } })() }));
    return c.json({ record: shape(o, r), related, tasks, activities, followed, history });
  });

  const coerce = (f: Field, v: unknown) => {
    if (v === "" || v === undefined) return null;
    if (["number", "currency", "percent"].includes(f.type)) return Number(v);
    if (f.type === "checkbox") return v ? 1 : 0;
    return v;
  };

  // :id より先に登録する (/sobjects/:obj/:id に食われないように)
  // 複数選んで削除 (リストビューのチェック)
  app.post("/sobjects/:obj/bulk-delete", async (c) => {
    const o = objOr404(c);
    if (!o) return c.json({ error: "その sObject は無い" }, 404);
    const u = userOf(c);
    if (u.role !== "ADMIN" && o.name !== "Task") return c.json({ error: "削除できるのは管理者" }, 403);
    const { ids } = await c.req.json<{ ids: string[] }>();
    let n = 0, blocked = 0;
    for (const rid of ids ?? []) { try { run(db, `DELETE FROM ${o.table} WHERE id=?`, rid); n++; audit(db, u.id, "record.delete", o.name, rid); } catch { blocked++; } }
    return c.json({ deleted: n, blocked });
  });

  app.post("/sobjects/:obj", async (c) => {
    const o = objOr404(c);
    if (!o) return c.json({ error: "その sObject は無い" }, 404);
    const u = userOf(c);
    const b = await c.req.json<Record<string, unknown>>();
    const miss = o.fields.filter((f) => f.required && (b[f.name] === undefined || b[f.name] === "")).map((f) => f.label);
    if (miss.length) return c.json({ error: `必須項目が空: ${miss.join("、")}`, fields: miss }, 400);
    if (o.name === "Opportunity" && ["won", "lost"].includes(String(b.StageName)) && !["FS", "ADMIN"].includes(u.role)) return c.json({ error: "成立・不成立にできるのは FS" }, 403);
    const rid = id(o.prefix);
    const cols = ["id", ...Object.keys(o.defaults ?? {})];
    const vals: unknown[] = [rid, ...Object.values(o.defaults ?? {})];
    for (const f of o.fields) {
      if (f.readonly || b[f.name] === undefined) continue;
      const i = cols.indexOf(f.col);
      if (i >= 0) vals[i] = coerce(f, b[f.name]); else { cols.push(f.col); vals.push(coerce(f, b[f.name])); }
    }
    if (o.fields.some((f) => f.col === "owner_id") && !cols.includes("owner_id")) { cols.push("owner_id"); vals.push(u.id); }
    for (const tcol of ["created_at", "updated_at"]) if (all<{ name: string }>(db, `PRAGMA table_info(${o.table})`).some((x) => x.name === tcol) && !cols.includes(tcol)) { cols.push(tcol); vals.push(now()); }
    if (o.name === "Task" && !cols.includes("kind")) { cols.push("kind"); vals.push(b.kind === "event" ? "event" : "task"); }
    run(db, `INSERT INTO ${o.table} (${cols.join(",")}) VALUES (${cols.map(() => "?").join(",")})`, ...vals);
    audit(db, u.id, "record.create", o.name, rid, b);
    return c.json({ id: rid });
  });

  app.post("/sobjects/:obj/:id", async (c) => {
    const o = objOr404(c);
    if (!o) return c.json({ error: "その sObject は無い" }, 404);
    const u = userOf(c);
    const rid = c.req.param("id");
    const prev = one<Row>(db, `SELECT * FROM ${o.table} WHERE id=?`, rid);
    if (!prev) return c.json({ error: "レコードが無い" }, 404);
    const b = await c.req.json<Record<string, unknown>>();
    if (o.name === "Opportunity" && b.StageName && b.StageName !== prev.stage && ["won", "lost"].includes(String(b.StageName)) && !["FS", "ADMIN"].includes(u.role)) return c.json({ error: "成立・不成立にできるのは FS" }, 403);
    const sets: string[] = [];
    const vals: unknown[] = [];
    for (const f of o.fields) {
      if (f.readonly || !(f.name in b)) continue;
      if (f.required && (b[f.name] === "" || b[f.name] == null)) return c.json({ error: `${f.label} は必須` }, 400);
      sets.push(`${f.col}=?`); vals.push(coerce(f, b[f.name]));
    }
    if (all<{ name: string }>(db, `PRAGMA table_info(${o.table})`).some((x) => x.name === "updated_at")) { sets.push("updated_at=?"); vals.push(now()); }
    if (!sets.length) return c.json({ ok: true });
    run(db, `UPDATE ${o.table} SET ${sets.join(",")} WHERE id=?`, ...vals, rid);
    if (o.name === "Opportunity" && b.StageName === "won") run(db, "UPDATE accounts SET phase=CASE WHEN phase='CS' THEN 'CS' ELSE 'FS' END WHERE id=?", prev.account_id);
    audit(db, u.id, "record.update", o.name, rid, b);
    return c.json({ ok: true });
  });

  app.post("/sobjects/:obj/:id/delete", (c) => {
    const o = objOr404(c);
    if (!o) return c.json({ error: "その sObject は無い" }, 404);
    const u = userOf(c);
    if (u.role !== "ADMIN" && o.name !== "Task") return c.json({ error: "削除できるのは管理者" }, 403);
    const rid = c.req.param("id");
    try { run(db, `DELETE FROM ${o.table} WHERE id=?`, rid); } catch { return c.json({ error: "ほかのレコードから参照されているので削除できない" }, 409); }
    audit(db, u.id, "record.delete", o.name, rid);
    return c.json({ ok: true });
  });

  app.post("/follow/:id", (c) => {
    const u = userOf(c);
    const rid = c.req.param("id");
    if (one(db, "SELECT 1 FROM follows WHERE user_id=? AND record_id=?", u.id, rid)) run(db, "DELETE FROM follows WHERE user_id=? AND record_id=?", u.id, rid);
    else run(db, "INSERT INTO follows (user_id, record_id) VALUES (?, ?)", u.id, rid);
    return c.json({ ok: true });
  });

  // 電話の記録 (Log a Call)。手で書いた記録はそのまま確定 (AI を通さない)
  app.post("/log-call", async (c) => {
    const u = userOf(c);
    const b = await c.req.json<{ what_id: string; subject: string; description: string }>();
    const obj = objectOfId(b.what_id);
    const acc = obj === "Account" ? b.what_id : obj === "Opportunity" ? one<{ account_id: string }>(db, "SELECT account_id FROM opportunities WHERE id=?", b.what_id)?.account_id : null;
    const xid = id("x");
    run(db, "INSERT INTO activities (id,kind,subject,occurred_at,account_id,opportunity_id,lead_id,owner_id,source_text,summary,draft_engine,status,confirmed_by,confirmed_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
      xid, "call", b.subject || "電話", now(), acc ?? null, obj === "Opportunity" ? b.what_id : null, obj === "Lead" ? b.what_id : null, u.id, b.description, b.description, "manual", "confirmed", u.id, now());
    audit(db, u.id, "activity.log_call", obj ?? "", b.what_id);
    return c.json({ id: xid });
  });

  app.get("/search", (c) => {
    const q = (c.req.query("q") ?? "").trim();
    if (!q) return c.json([]);
    const out: unknown[] = [];
    for (const o of Object.values(OBJECTS)) {
      const extra = o.name === "Contact" || o.name === "Lead" ? ` OR email LIKE ?` : "";
      const rows = all<Row>(db, `SELECT * FROM ${o.table} WHERE (${o.nameField} LIKE ?${extra}) ${o.name === "Task" ? "AND kind='task'" : ""} LIMIT 8`, `%${q}%`, ...(extra ? [`%${q}%`] : []));
      if (rows.length) out.push({ object: o.name, label: o.plural, icon: o.icon, color: o.color, records: rows.map((r) => shape(o, r)) });
    }
    return c.json(out);
  });

  // レポート (固定の 6 本)。グラフはダッシュボードと共用
  const REPORTS: Record<string, { name: string; folder: string; run: () => { columns: string[]; rows: (string | number)[][]; chart?: { label: string; value: number }[] } }> = {
    pipeline_by_stage: { name: "フェーズ別 パイプライン", folder: "営業レポート", run: () => {
      const rs = all<{ stage: string; c: number; a: number }>(db, "SELECT stage, count(*) c, coalesce(sum(amount),0) a FROM opportunities GROUP BY stage");
      const order = STAGES.map(([s]) => s);
      const sorted = rs.sort((x, y) => order.indexOf(x.stage) - order.indexOf(y.stage));
      return { columns: ["フェーズ", "件数", "金額"], rows: sorted.map((r) => [STAGES.find(([s]) => s === r.stage)?.[1] ?? r.stage, r.c, r.a]), chart: sorted.filter((r) => !["won", "lost"].includes(r.stage)).map((r) => ({ label: STAGES.find(([s]) => s === r.stage)?.[1] ?? r.stage, value: r.a })) };
    } },
    won_by_owner: { name: "所有者別 成立金額", folder: "営業レポート", run: () => {
      const rs = all<{ n: string; c: number; a: number }>(db, "SELECT (SELECT name FROM users WHERE id=o.owner_id) n, count(*) c, coalesce(sum(amount),0) a FROM opportunities o WHERE stage='won' GROUP BY owner_id ORDER BY a DESC");
      return { columns: ["所有者", "件数", "成立金額"], rows: rs.map((r) => [r.n, r.c, r.a]), chart: rs.map((r) => ({ label: r.n, value: r.a })) };
    } },
    leads_by_source: { name: "リードソース別 リード", folder: "マーケティングレポート", run: () => {
      const rs = all<{ s: string; c: number; conv: number }>(db, "SELECT source s, count(*) c, sum(CASE WHEN status IN ('sql','converted') THEN 1 ELSE 0 END) conv FROM leads GROUP BY source ORDER BY c DESC");
      return { columns: ["リードソース", "リード", "SQL 以上"], rows: rs.map((r) => [r.s, r.c, r.conv]), chart: rs.map((r) => ({ label: r.s, value: r.c })) };
    } },
    closing_this_month: { name: "今月 完了予定の商談", folder: "営業レポート", run: () => {
      const m = now().slice(0, 7);
      const rs = all<Row>(db, "SELECT o.name, a.name an, o.stage, o.amount, o.close_date FROM opportunities o JOIN accounts a ON a.id=o.account_id WHERE substr(close_date,1,7) <= ? AND stage NOT IN ('won','lost') ORDER BY close_date", m);
      return { columns: ["商談名", "取引先", "フェーズ", "金額", "完了予定日"], rows: rs.map((r) => [String(r.name), String(r.an), STAGES.find(([s]) => s === r.stage)?.[1] ?? String(r.stage), Number(r.amount), String(r.close_date)]) };
    } },
    cases_by_priority: { name: "優先度別 未解決ケース", folder: "サービスレポート", run: () => {
      const rs = all<{ p: string; c: number }>(db, "SELECT priority p, count(*) c FROM cases WHERE status!='closed' GROUP BY priority");
      const L: Record<string, string> = { high: "高", medium: "中", low: "低" };
      return { columns: ["優先度", "件数"], rows: rs.map((r) => [L[r.p] ?? r.p, r.c]), chart: rs.map((r) => ({ label: L[r.p] ?? r.p, value: r.c })) };
    } },
    order_diffs: { name: "商談とずれた注文", folder: "標準レポート", run: () => {
      const rs = all<Row>(db, "SELECT o.sender, o.order_no, d.product_code, d.field, d.order_value, d.opportunity_value, d.resolved FROM order_diffs d JOIN orders o ON o.id=d.order_id");
      return { columns: ["送り主", "注文番号", "型番", "項目", "注文", "商談", "解決"], rows: rs.map((r) => [String(r.sender), String(r.order_no), String(r.product_code), String(r.field), String(r.order_value), String(r.opportunity_value), r.resolved ? "済" : "未"]) };
    } },
  };
  app.get("/reports", (c) => c.json(Object.entries(REPORTS).map(([key, r]) => ({ id: key, name: r.name, folder: r.folder }))));
  app.get("/reports/:id", (c) => {
    const r = REPORTS[c.req.param("id")];
    if (!r) return c.json({ error: "レポートが無い" }, 404);
    return c.json({ id: c.req.param("id"), name: r.name, folder: r.folder, ...r.run() });
  });

  // リードの取引開始 (取引先・取引先責任者・商談を作る)
  app.post("/sobjects/Lead/:id/convert", async (c) => {
    const u = userOf(c);
    if (!["IS", "FS", "ADMIN"].includes(u.role)) return c.json({ error: "取引開始できるのは IS と FS" }, 403);
    const lead = one<Row>(db, "SELECT * FROM leads WHERE id=?", c.req.param("id"));
    if (!lead) return c.json({ error: "リードが無い" }, 404);
    if (lead.status === "converted") return c.json({ error: "取引開始済み" }, 409);
    const b = await c.req.json<{ account_id?: string; opportunity_name?: string; no_opportunity?: boolean; owner_id?: string }>();
    const owner = b.owner_id ?? u.id;
    db.exec("BEGIN");
    try {
      let accId = b.account_id ?? one<{ id: string }>(db, "SELECT id FROM accounts WHERE name=?", lead.company)?.id;
      if (!accId) { accId = id("a"); run(db, "INSERT INTO accounts (id,name,owner_id,phase,created_at) VALUES (?,?,?,?,?)", accId, lead.company, owner, "FS", now()); }
      else run(db, "UPDATE accounts SET phase=CASE WHEN phase IN ('MK','IS') THEN 'FS' ELSE phase END WHERE id=?", accId);
      const ctId = id("ct");
      run(db, "INSERT INTO contacts (id,account_id,name,title,email) VALUES (?,?,?,?,?)", ctId, accId, lead.name, lead.title, lead.email);
      let oppId: string | null = null;
      if (!b.no_opportunity) {
        oppId = id("o");
        run(db, "INSERT INTO opportunities (id,account_id,name,stage,amount,close_date,owner_id,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?)", oppId, accId, b.opportunity_name || `${lead.company} -`, "qualify", 0, new Date(Date.now() + 60 * 86400_000).toISOString().slice(0, 10), owner, now(), now());
      }
      run(db, "UPDATE leads SET status='converted', converted_account_id=?, converted_opportunity_id=? WHERE id=?", accId, oppId, lead.id);
      audit(db, u.id, "lead.convert", "Lead", String(lead.id), { account: accId, contact: ctId, opportunity: oppId });
      db.exec("COMMIT");
      return c.json({ account_id: accId, contact_id: ctId, opportunity_id: oppId });
    } catch (e) { db.exec("ROLLBACK"); return c.json({ error: String((e as Error).message) }, 500); }
  });

  // 商談の商品 (明細)。金額は明細の合計に合わせる
  const recalc = (oid: string) => run(db, "UPDATE opportunities SET amount=(SELECT coalesce(sum(quantity*unit_price),0) FROM opportunity_lines WHERE opportunity_id=?), updated_at=? WHERE id=?", oid, now(), oid);
  app.get("/products", (c) => c.json(all(db, "SELECT product_code, product_name, max(unit_price) unit_price FROM opportunity_lines GROUP BY product_code ORDER BY product_code")));
  app.post("/sobjects/Opportunity/:id/products", async (c) => {
    const u = userOf(c);
    const oid = c.req.param("id");
    const b = await c.req.json<{ product_code: string; product_name: string; quantity: number; unit_price: number }>();
    if (!b.product_code || !(b.quantity > 0)) return c.json({ error: "商品と数量は必須" }, 400);
    run(db, "INSERT INTO opportunity_lines (id,opportunity_id,product_code,product_name,quantity,unit_price) VALUES (?,?,?,?,?,?)", id("ol"), oid, b.product_code, b.product_name, b.quantity, b.unit_price);
    recalc(oid);
    audit(db, u.id, "opportunity.add_product", "Opportunity", oid, b);
    return c.json({ ok: true });
  });
  app.post("/sobjects/Opportunity/:id/products/:line/delete", (c) => {
    const u = userOf(c);
    run(db, "DELETE FROM opportunity_lines WHERE id=? AND opportunity_id=?", c.req.param("line"), c.req.param("id"));
    recalc(c.req.param("id"));
    audit(db, u.id, "opportunity.remove_product", "Opportunity", c.req.param("id"), { line: c.req.param("line") });
    return c.json({ ok: true });
  });

  // 通知 (ベル): 自分宛ての引き継ぎ・確定待ち・期限切れの ToDo
  app.get("/notifications", (c) => {
    const u = userOf(c);
    const mine = u.role === "ADMIN" ? "1=1" : "to_user = ?";
    const out: { kind: string; text: string; href: string; at: string }[] = [];
    for (const h of all<Row>(db, `SELECT h.id, h.created_at, a.name, (SELECT name FROM users WHERE id=h.from_user) f FROM handoffs h JOIN accounts a ON a.id=h.account_id WHERE status='sent' AND ${mine}`, ...(u.role === "ADMIN" ? [] : [u.id])))
      out.push({ kind: "handoff", text: `${h.f} さんから「${h.name}」の引き継ぎが届いています`, href: "#/handoffs", at: String(h.created_at) });
    if (["FS", "CS", "ADMIN"].includes(u.role)) for (const o of all<Row>(db, "SELECT id, sender, received_at FROM orders WHERE status='unconfirmed' ORDER BY received_at DESC LIMIT 5"))
      out.push({ kind: "order", text: `${o.sender} から注文が届いています。どの商談の結果か確定してください`, href: `#/orders/${o.id}`, at: String(o.received_at) });
    for (const t of all<Row>(db, `SELECT id, subject, due_at FROM tasks WHERE kind='task' AND status='open' AND due_at < ? ${u.role === "ADMIN" ? "" : "AND owner_id = ?"}`, new Date().toISOString().slice(0, 10), ...(u.role === "ADMIN" ? [] : [u.id])))
      out.push({ kind: "task", text: `ToDo「${t.subject}」の期日を過ぎています`, href: `#/r/Task/${t.id}/view`, at: String(t.due_at) });
    for (const x of all<Row>(db, `SELECT id, subject, occurred_at FROM activities WHERE status='draft' ${u.role === "ADMIN" ? "" : "AND owner_id = ?"}`, ...(u.role === "ADMIN" ? [] : [u.id])))
      out.push({ kind: "draft", text: `記録「${x.subject}」の下書きが確定待ちです`, href: `#/drafts/${x.id}`, at: String(x.occurred_at) });
    return c.json(out.sort((a, b) => b.at.localeCompare(a.at)));
  });

  app.get("/events", (c) => c.json(all<Row>(db, "SELECT * FROM tasks WHERE kind='event' AND due_at >= ? ORDER BY due_at LIMIT 10", new Date(Date.now() - 86400_000).toISOString())
    .map((e) => ({ ...e, what_name: nameOf(objectOfId(String(e.what_id)) ?? "Account", e.what_id) }))));
  app.get("/users", (c) => c.json(all(db, "SELECT id, name, role FROM users ORDER BY rowid")));
  return app;
}
