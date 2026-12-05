// 目標の分解 (Addness 型: 目的 → ゴール → ToDo) を CRM の実データでやる。
// - 売上の目的は、The Model の実績の転換率で逆算してゴール (段ごとの KPI) に割る。計算式は rationale に残す
// - ToDo は CRM の実レコード (商談・リード・注文・引き継ぎ・下書き) から作る。作り話の ToDo は作らない
// - 進み具合は CRM の値から毎回計算する。リンク先の操作 (注文の確定・引き継ぎの既読など) が済むと ToDo は自動で完了
// - 文章の目的 (例「第 2 工場の更新を取る」) は AI に分解させ、失敗したら段ごとの雛形に落とす
import type { DatabaseSync } from "node:sqlite";
import { all, one, run, id, now, tx, type Row } from "./db.ts";
import { askJson, type Engine } from "./ai.ts";

export type Metric = "won_amount" | "won_count" | "pipeline" | "sql" | "mql" | "leads" | "activities" | "orders_confirmed" | "handoffs_ack" | "cs_healthy";

export const METRIC_LABEL: Record<Metric, string> = {
  won_amount: "受注額", won_count: "受注件数", pipeline: "進行中のパイプライン", sql: "SQL", mql: "MQL", leads: "リード",
  activities: "確定した活動", orders_confirmed: "確定した注文", handoffs_ack: "完了した引き継ぎ", cs_healthy: "健全な取引先 (70 以上)",
};

const STAGE_PROB: Record<string, number> = { qualify: 0.1, propose: 0.25, quote: 0.45, negotiate: 0.7 };
const n = (db: DatabaseSync, sql: string, ...p: unknown[]) => Number(one<{ v: number }>(db, sql, ...p)?.v ?? 0);

/** 期間内の値。owner を渡すとその人の分だけ */
export function metricValue(db: DatabaseSync, m: string, start: string, end: string, owner?: string | null): number {
  const o = owner ? " AND owner_id = ?" : "";
  const p = owner ? [owner] : [];
  switch (m as Metric) {
    case "won_amount": return n(db, `SELECT coalesce(sum(amount),0) v FROM opportunities WHERE stage='won' AND updated_at BETWEEN ? AND ?${o}`, start, end, ...p);
    case "won_count": return n(db, `SELECT count(*) v FROM opportunities WHERE stage='won' AND updated_at BETWEEN ? AND ?${o}`, start, end, ...p);
    case "pipeline": return n(db, `SELECT coalesce(sum(amount),0) v FROM opportunities WHERE stage NOT IN ('won','lost')${o}`, ...p);
    case "sql": return n(db, `SELECT count(*) v FROM leads WHERE status IN ('sql','converted') AND created_at BETWEEN ? AND ?${o}`, start, end, ...p);
    case "mql": return n(db, `SELECT count(*) v FROM leads WHERE status IN ('mql','sql','converted') AND created_at BETWEEN ? AND ?${o}`, start, end, ...p);
    case "leads": return n(db, "SELECT count(*) v FROM leads WHERE created_at BETWEEN ? AND ?", start, end);
    case "activities": return n(db, `SELECT count(*) v FROM activities WHERE status='confirmed' AND occurred_at BETWEEN ? AND ?${o}`, start, end, ...p);
    case "orders_confirmed": return n(db, "SELECT count(*) v FROM orders WHERE status='confirmed' AND confirmed_at BETWEEN ? AND ?", start, end);
    case "handoffs_ack": return n(db, "SELECT count(*) v FROM handoffs WHERE status='acknowledged' AND acknowledged_at BETWEEN ? AND ?", start, end);
    case "cs_healthy": return n(db, "SELECT count(*) v FROM accounts WHERE phase='CS' AND health >= 70");
  }
  return 0;
}

/** 実績の転換率。データが少なすぎるときは控えめな既定値を使い、そのことを返す */
export function rates(db: DatabaseSync) {
  const won = n(db, "SELECT count(*) v FROM opportunities WHERE stage='won'");
  const lost = n(db, "SELECT count(*) v FROM opportunities WHERE stage='lost'");
  const leads = n(db, "SELECT count(*) v FROM leads");
  const mql = n(db, "SELECT count(*) v FROM leads WHERE status IN ('mql','sql','converted')");
  const sql = n(db, "SELECT count(*) v FROM leads WHERE status IN ('sql','converted')");
  const conv = n(db, "SELECT count(*) v FROM leads WHERE status='converted'");
  const avgWon = n(db, "SELECT coalesce(avg(amount),0) v FROM opportunities WHERE stage='won'");
  const avgAll = n(db, "SELECT coalesce(avg(amount),0) v FROM opportunities WHERE amount > 0");
  const pick = (num: number, den: number, dflt: number) => (den >= 3 ? { v: num / den, measured: true } : { v: dflt, measured: false });
  return {
    win: pick(won, won + lost, 0.3),
    sqlToOpp: pick(conv, sql, 0.6),
    mqlToSql: pick(sql, mql, 0.5),
    leadToMql: pick(mql, leads, 0.3),
    avgDeal: avgWon || avgAll || 1_000_000,
    counts: { won, lost, leads, mql, sql, conv },
  };
}

const yenMan = (v: number) => `${Math.round(v / 10_000).toLocaleString("ja-JP")} 万円`;
const pct = (v: number) => `${Math.round(v * 100)}%`;

interface NewGoal { level: "kpi" | "todo"; title: string; metric?: Metric; target?: number; baseline?: number; phase?: string; owner_id?: string | null; due_date?: string | null; linked_type?: string; linked_id?: string; rationale: string; priority?: number; source?: "breakdown" | "ai"; children?: NewGoal[] }

function insertTree(db: DatabaseSync, parent: Row, nodes: NewGoal[]) {
  for (const g of nodes) {
    const gid = id(g.level === "kpi" ? "g" : "t");
    run(db, `INSERT INTO goals (id,parent_id,level,title,metric,target,baseline,phase,owner_id,period_start,period_end,due_date,linked_type,linked_id,rationale,priority,source,status,created_at)
      VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)`,
      gid, parent.id, g.level, g.title, g.metric ?? null, g.target ?? null, g.baseline ?? 0, g.phase ?? null, g.owner_id ?? null,
      parent.period_start, parent.period_end, g.due_date ?? null, g.linked_type ?? null, g.linked_id ?? null, g.rationale, g.priority ?? 0, g.source ?? "breakdown", "open", now());
    if (g.children?.length) insertTree(db, { ...parent, id: gid }, g.children);
  }
}

/** 売上の目的を、実績の転換率で逆算して段ごとのゴールと ToDo に割る */
export function breakdownRevenue(db: DatabaseSync, obj: Row): NewGoal[] {
  const start = String(obj.period_start), end = String(obj.period_end);
  const target = Number(obj.target ?? 0);
  const r = rates(db);
  const wonSoFar = metricValue(db, "won_amount", start, end);
  const remaining = Math.max(0, target - wonSoFar);
  const wonNeeded = Math.ceil(remaining / r.avgDeal);
  const pipelineNeeded = remaining / r.win.v;
  const openPipeline = metricValue(db, "pipeline", start, end);
  const weighted = all<{ amount: number; stage: string }>(db, "SELECT amount, stage FROM opportunities WHERE stage NOT IN ('won','lost')").reduce((s, o) => s + o.amount * (STAGE_PROB[o.stage] ?? 0), 0);
  const gap = Math.max(0, pipelineNeeded - openPipeline);
  const newOpps = Math.ceil(gap / r.avgDeal);
  const sqlNeeded = Math.ceil(newOpps / r.sqlToOpp.v);
  const mqlNeeded = Math.ceil(sqlNeeded / r.mqlToSql.v);
  const leadsNeeded = Math.ceil(mqlNeeded / r.leadToMql.v);
  const m = (x: { measured: boolean }) => (x.measured ? "実績" : "既定値 (実績が少ない)");
  const users = all<{ id: string; name: string; role: string }>(db, "SELECT id, name, role FROM users");
  const byRole = (role: string) => users.filter((u) => u.role === role);

  const fsKpi: NewGoal = {
    level: "kpi", phase: "FS", title: `受注をあと ${wonNeeded} 件 (残り ${yenMan(remaining)})`, metric: "won_count",
    target: metricValue(db, "won_count", start, end) + wonNeeded, baseline: metricValue(db, "won_count", start, end),
    rationale: `残り ${yenMan(remaining)} ÷ 平均受注額 ${yenMan(r.avgDeal)} = ${wonNeeded} 件 (平均受注額は受注 ${r.counts.won} 件の平均)`,
    children: [],
  };
  const pipeKpi: NewGoal = {
    level: "kpi", phase: "FS", title: `パイプラインを ${yenMan(pipelineNeeded)} に (いま ${yenMan(openPipeline)})`, metric: "pipeline",
    target: Math.round(pipelineNeeded), baseline: openPipeline,
    rationale: `残り ${yenMan(remaining)} ÷ 受注率 ${pct(r.win.v)} (${m(r.win)}: 受注 ${r.counts.won} / 失注 ${r.counts.lost}) = ${yenMan(pipelineNeeded)}。確度で重み付けした今のパイプラインは ${yenMan(weighted)}`,
    children: [],
  };
  const isKpi: NewGoal = {
    level: "kpi", phase: "IS", title: `SQL を ${sqlNeeded} 件つくる (新規商談 ${newOpps} 件ぶん)`, metric: "sql",
    target: metricValue(db, "sql", start, end) + sqlNeeded, baseline: metricValue(db, "sql", start, end),
    rationale: `足りないパイプライン ${yenMan(gap)} ÷ 平均 ${yenMan(r.avgDeal)} = 新規商談 ${newOpps} 件。÷ SQL→商談 ${pct(r.sqlToOpp.v)} (${m(r.sqlToOpp)}) = ${sqlNeeded} 件`,
    children: [],
  };
  const mkKpi: NewGoal = {
    level: "kpi", phase: "MK", title: `リードを ${leadsNeeded} 件 (MQL ${mqlNeeded} 件)`, metric: "leads",
    target: metricValue(db, "leads", start, end) + leadsNeeded, baseline: metricValue(db, "leads", start, end),
    rationale: `SQL ${sqlNeeded} 件 ÷ MQL→SQL ${pct(r.mqlToSql.v)} (${m(r.mqlToSql)}) = MQL ${mqlNeeded} 件。÷ リード→MQL ${pct(r.leadToMql.v)} (${m(r.leadToMql)}) = ${leadsNeeded} 件`,
    children: [],
  };
  const csCount = n(db, "SELECT count(*) v FROM accounts WHERE phase='CS'");
  const csKpi: NewGoal = {
    level: "kpi", phase: "CS", title: `既存 ${csCount} 社を健全に保つ (健全度 70 以上)`, metric: "cs_healthy", target: csCount, baseline: metricValue(db, "cs_healthy", start, end),
    rationale: "継続と追加受注の土台。健全度が 50 を切った取引先から手を打つ", children: [],
  };

  // ---- ToDo: 実レコードから ----
  const daysTo = (d: unknown) => (d ? Math.round((new Date(String(d)).getTime() - Date.now()) / 86400_000) : 99);
  const urgency = (d: unknown) => { const x = daysTo(d); return x < 0 ? 3 : x <= 7 ? 2 : x <= 21 ? 1 : 0; };

  for (const o of all<Row>(db, "SELECT o.*, a.name account_name FROM opportunities o JOIN accounts a ON a.id=o.account_id WHERE o.stage IN ('quote','negotiate','propose') ORDER BY o.amount DESC")) {
    const ev = Number(o.amount) * (STAGE_PROB[String(o.stage)] ?? 0);
    const late = daysTo(o.close_date) < 0;
    fsKpi.children!.push({
      level: "todo", phase: "FS", owner_id: String(o.owner_id), linked_type: "opportunity", linked_id: String(o.id), due_date: String(o.close_date ?? ""),
      title: late ? `「${o.name}」完了予定を過ぎた。見通しを更新する` : `「${o.name}」${o.next_step ?? "次の一手を決める"}`,
      rationale: `${o.account_name}・${yenMan(Number(o.amount))} × 確度 ${pct(STAGE_PROB[String(o.stage)] ?? 0)} = 期待値 ${yenMan(ev)}${late ? "・完了予定を過ぎている" : ""}`,
      priority: ev / 1_000_000 + urgency(o.close_date) * 2,
    });
  }
  for (const o of all<Row>(db, "SELECT id, sender, received_at FROM orders WHERE status='unconfirmed'")) {
    fsKpi.children!.push({ level: "todo", phase: "FS", owner_id: null, linked_type: "order", linked_id: String(o.id), title: `${o.sender} の注文を確定する`, rationale: "注文が商談の結果として確定するまで受注に数えない", priority: 6 });
  }
  if (gap > 0) {
    for (const u of byRole("FS")) pipeKpi.children!.push({ level: "todo", phase: "FS", owner_id: u.id, title: `新規商談を ${Math.ceil(newOpps / Math.max(1, byRole("FS").length))} 件つくる (IS の SQL を受けて初回訪問)`, rationale: `パイプラインが ${yenMan(gap)} 足りない。FS ${byRole("FS").length} 人で割った数`, priority: 3 });
  }
  for (const o of all<Row>(db, "SELECT o.id, o.name, o.owner_id, a.id account_id FROM opportunities o JOIN accounts a ON a.id=o.account_id WHERE o.stage='won' AND NOT EXISTS (SELECT 1 FROM handoffs h WHERE h.opportunity_id=o.id AND h.to_phase='CS')")) {
    csKpi.children!.push({ level: "todo", phase: "FS", owner_id: String(o.owner_id), linked_type: "opportunity_handoff", linked_id: String(o.id), title: `「${o.name}」を CS へ引き継ぐ`, rationale: "受注の約束が CS に届かないと継続で落ちる", priority: 4 });
  }
  for (const l of all<Row>(db, "SELECT * FROM leads WHERE status IN ('mql','sql') ORDER BY score DESC")) {
    isKpi.children!.push({
      level: "todo", phase: "IS", owner_id: l.owner_id ? String(l.owner_id) : byRole("IS")[0]?.id, linked_type: "lead", linked_id: String(l.id),
      title: l.status === "sql" ? `「${l.company}」を商談化して FS へ渡す` : `「${l.company}」に電話し、SQL にできるか見極める`,
      rationale: `点数 ${l.score}・経路 ${l.source}${l.campaign ? ` (${l.campaign})` : ""}`, priority: Number(l.score) / 20 + (l.status === "sql" ? 2 : 0),
    });
  }
  const best = one<{ campaign: string; c: number }>(db, "SELECT campaign, count(*) c FROM leads WHERE status IN ('sql','converted') AND campaign IS NOT NULL AND campaign != '—' GROUP BY campaign ORDER BY c DESC LIMIT 1");
  for (const l of all<Row>(db, "SELECT * FROM leads WHERE status='new' AND owner_id IS NULL")) {
    mkKpi.children!.push({ level: "todo", phase: "MK", owner_id: byRole("MK")[0]?.id, linked_type: "lead", linked_id: String(l.id), title: `「${l.company}」を IS に渡す`, rationale: `未割当のリード (${l.source})`, priority: 2 });
  }
  if (leadsNeeded > 0) mkKpi.children!.push({ level: "todo", phase: "MK", owner_id: byRole("MK")[0]?.id, title: best ? `「${best.campaign}」を再実施してリードを増やす` : "リード獲得の施策を 1 つ追加する", rationale: best ? `SQL・商談化まで進んだリードが一番多い施策 (${best.c} 件)` : "反応の良い施策の実績がまだ無い", priority: 2.5 });
  for (const a of all<Row>(db, "SELECT * FROM accounts WHERE phase='CS' AND health < 70 ORDER BY health")) {
    csKpi.children!.push({ level: "todo", phase: "CS", owner_id: String(a.owner_id), linked_type: "account", linked_id: String(a.id), title: `「${a.name}」健全度 ${a.health}。現場を確認して手を打つ`, rationale: "健全度が低い順", priority: (70 - Number(a.health)) / 5 });
  }
  for (const h of all<Row>(db, "SELECT h.id, h.to_user, a.name FROM handoffs h JOIN accounts a ON a.id=h.account_id WHERE h.status='sent'")) {
    csKpi.children!.push({ level: "todo", phase: "CS", owner_id: String(h.to_user), linked_type: "handoff", linked_id: String(h.id), title: `「${h.name}」の引き継ぎを読む`, rationale: "読むまで引き継ぎは完了しない", priority: 5 });
  }
  for (const x of all<Row>(db, "SELECT x.id, x.subject, x.owner_id FROM activities x WHERE status='draft'")) {
    const ph = one<{ role: string }>(db, "SELECT role FROM users WHERE id=?", x.owner_id)?.role ?? "FS";
    const kpi = ph === "IS" ? isKpi : ph === "MK" ? mkKpi : ph === "CS" ? csKpi : fsKpi;
    kpi.children!.push({ level: "todo", phase: ph, owner_id: String(x.owner_id), linked_type: "activity", linked_id: String(x.id), title: `記録「${x.subject}」を確定する`, rationale: "確定しないと記録にならず、引き継ぎの材料にもならない", priority: 3.5 });
  }
  return [fsKpi, pipeKpi, isKpi, mkKpi, csKpi];
}

/** 文章の目的を AI で分解する。リンク先は既存のレコードだけ。失敗したら雛形 */
export async function breakdownText(db: DatabaseSync, obj: Row): Promise<{ nodes: NewGoal[]; engine: Engine }> {
  const accounts = all<{ id: string; name: string }>(db, "SELECT id, name FROM accounts");
  const opps = all<{ id: string; name: string; account_id: string }>(db, "SELECT id, name, account_id FROM opportunities WHERE stage NOT IN ('won','lost')");
  const ai = await askJson<{ goals: { title: string; phase: string; todos: { title: string; linked_id?: string }[] }[] }>(
    `営業組織の目的を、The Model の段 (MK/IS/FS/CS) ごとのゴールと、具体的な ToDo に分解してください。\n目的: ${obj.title}\n期間: ${obj.period_start}〜${obj.period_end}\n` +
    `- goals: [{title (ゴール 1 文), phase (MK/IS/FS/CS), todos: [{title (今週できる行動 1 文), linked_id (関係する取引先か商談の id。無ければ省く)}]}] をゴール 2〜4 件、ToDo は各 2〜4 件\n` +
    `- 使える取引先: ${accounts.map((a) => `${a.id}=${a.name}`).join(", ")}\n- 使える商談: ${opps.map((o) => `${o.id}=${o.name}`).join(", ")}`,
  );
  const ids = new Map<string, string>([...accounts.map((a) => [a.id, "account"] as [string, string]), ...opps.map((o) => [o.id, "opportunity"] as [string, string])]);
  if (ai?.data.goals?.length) {
    return {
      engine: ai.engine,
      nodes: ai.data.goals.slice(0, 4).map((g) => ({
        level: "kpi", phase: ["MK", "IS", "FS", "CS"].includes(g.phase) ? g.phase : "FS", title: g.title, rationale: "AI が目的から分解", source: "ai",
        children: (g.todos ?? []).slice(0, 4).map((t) => ({
          level: "todo", title: t.title, phase: g.phase, rationale: "AI の提案。中身を確かめてから進める", source: "ai", priority: 2,
          ...(t.linked_id && ids.has(t.linked_id) ? { linked_type: ids.get(t.linked_id), linked_id: t.linked_id } : {}),
        })),
      })),
    };
  }
  const tmpl: [string, string, string[]][] = [
    ["FS", "関係する商談を前に進める", ["関係する商談を洗い出し、次の一手と期日を決める", "決裁者と決裁の時期を確かめる"]],
    ["IS", "新しい接点をつくる", ["関係しそうな取引先に電話し、課題を聞く"]],
    ["CS", "既存の取引先から広げる", ["健全度の高い取引先に追加の相談がないか聞く"]],
  ];
  return { engine: "scripted", nodes: tmpl.map(([phase, title, todos]) => ({ level: "kpi", phase, title, rationale: "雛形 (AI を使っていない)。目的に合わせて直す", children: todos.map((t) => ({ level: "todo", phase, title: t, rationale: "雛形", priority: 1 })) })) };
}

const countNodes = (ns: NewGoal[]): number => ns.reduce((s, x) => s + 1 + countNodes(x.children ?? []), 0);

/** 分解をやり直す。自動で作ったゴールと ToDo は作り直し、手で足したもの (source=manual) は残す */
function replaceChildren(db: DatabaseSync, obj: Row, nodes: NewGoal[]) {
  tx(db, () => {
    run(db, "DELETE FROM goals WHERE parent_id=? AND source!='manual'", obj.id);
    insertTree(db, obj, nodes);
  });
  return countNodes(nodes);
}

export function breakdownRevenueInto(db: DatabaseSync, objectiveId: string) {
  const obj = one<Row>(db, "SELECT * FROM goals WHERE id=? AND level='objective'", objectiveId);
  if (!obj) throw new Error("目的が無い");
  return replaceChildren(db, obj, breakdownRevenue(db, obj));
}

export async function breakdown(db: DatabaseSync, objectiveId: string): Promise<{ created: number; engine: Engine }> {
  const obj = one<Row>(db, "SELECT * FROM goals WHERE id=? AND level='objective'", objectiveId);
  if (!obj) throw new Error("目的が無い");
  if (obj.metric === "won_amount" && Number(obj.target) > 0) return { created: replaceChildren(db, obj, breakdownRevenue(db, obj)), engine: "scripted" };
  const res = await breakdownText(db, obj);
  return { created: replaceChildren(db, obj, res.nodes), engine: res.engine };
}

/** リンク先の操作が済んでいれば true (ToDo の自動完了) */
export function linkedDone(db: DatabaseSync, t: Row): boolean {
  switch (t.linked_type) {
    case "order": return one<{ status: string }>(db, "SELECT status FROM orders WHERE id=?", t.linked_id)?.status !== "unconfirmed";
    case "handoff": return one<{ status: string }>(db, "SELECT status FROM handoffs WHERE id=?", t.linked_id)?.status === "acknowledged";
    case "activity": return one<{ status: string }>(db, "SELECT status FROM activities WHERE id=?", t.linked_id)?.status !== "draft";
    case "opportunity_handoff": return !!one(db, "SELECT 1 FROM handoffs WHERE opportunity_id=? AND to_phase='CS'", t.linked_id);
    case "lead": {
      const s = one<{ status: string }>(db, "SELECT status FROM leads WHERE id=?", t.linked_id)?.status;
      return t.title && String(t.title).includes("商談化") ? s === "converted" : s === "sql" || s === "converted" || s === "disqualified";
    }
    case "opportunity": {
      const o = one<{ stage: string; updated_at: string }>(db, "SELECT stage, updated_at FROM opportunities WHERE id=?", t.linked_id);
      return !!o && (["won", "lost"].includes(o.stage) || o.updated_at > String(t.created_at));
    }
  }
  return false;
}

export function goalTree(db: DatabaseSync, owner?: string | null) {
  const rows = all<Row>(db, "SELECT g.*, (SELECT name FROM users WHERE id=g.owner_id) owner_name FROM goals g ORDER BY CASE level WHEN 'objective' THEN 0 WHEN 'kpi' THEN 1 ELSE 2 END, priority DESC, created_at");
  const byParent = new Map<string, Row[]>();
  for (const r of rows) { const k = String(r.parent_id ?? ""); byParent.set(k, [...(byParent.get(k) ?? []), r]); }
  const build = (g: Row): Row => {
    const kids = (byParent.get(String(g.id)) ?? []).map(build);
    const auto = g.level === "todo" && g.status === "open" && linkedDone(db, g);
    const done = g.status === "done" || auto;
    let current: number | null = null, progress: number;
    if (g.metric) {
      current = metricValue(db, String(g.metric), String(g.period_start), String(g.period_end));
      const tgt = Number(g.target ?? 0), base = Number(g.baseline ?? 0);
      progress = g.metric === "pipeline" || g.level === "objective" ? (tgt ? current / tgt : 0) : tgt > base ? (current - base) / (tgt - base) : current >= tgt ? 1 : 0;
    } else {
      const todos = kids.filter((k) => k.level === "todo");
      progress = g.level === "todo" ? (done ? 1 : 0) : todos.length ? todos.filter((k) => k.done).length / todos.length : 0;
    }
    const visible = owner ? kids.filter((k) => k.level !== "todo" || !k.owner_id || k.owner_id === owner) : kids;
    return { ...g, done, auto_done: auto, current, progress: Math.max(0, Math.min(1, progress)), children: visible };
  };
  return (byParent.get("") ?? []).map(build);
}

/** 今日の 3 つ (Daily Focus): 未完了の ToDo を優先度と期日で並べる */
export function focus(db: DatabaseSync, owner: string, role: string, k = 3) {
  const todos = all<Row>(db, `SELECT t.*, (SELECT title FROM goals WHERE id=t.parent_id) goal_title FROM goals t WHERE level='todo' AND status='open' ${role === "ADMIN" ? "" : "AND (owner_id = ? OR (owner_id IS NULL AND phase = ?))"}`, ...(role === "ADMIN" ? [] : [owner, role]));
  const score = (t: Row) => Number(t.priority) + (t.due_date ? Math.max(0, 3 - Math.max(0, (new Date(String(t.due_date)).getTime() - Date.now()) / (7 * 86400_000))) : 0);
  // 同じ種類 (注文の確定ばかり等) で埋めない。種類ごとに 1 件まで
  const seen = new Set<string>();
  const picked: Row[] = [];
  for (const t of todos.filter((t) => !linkedDone(db, t)).sort((a, b) => score(b) - score(a))) {
    const kind = String(t.linked_type ?? "free");
    if (seen.has(kind)) continue;
    seen.add(kind);
    picked.push(t);
    if (picked.length >= k) break;
  }
  return picked.map((t) => ({ ...t, why: `${t.goal_title} のため。${t.rationale}` }));
}

export function createObjective(db: DatabaseSync, b: { title: string; metric?: string; target?: number; period_start: string; period_end: string; owner_id?: string }) {
  const gid = id("obj");
  run(db, "INSERT INTO goals (id,level,title,metric,target,owner_id,period_start,period_end,rationale,source,status,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
    gid, "objective", b.title, b.metric ?? null, b.target ?? null, b.owner_id ?? null, b.period_start, b.period_end, "目的", "manual", "open", now());
  return gid;
}
