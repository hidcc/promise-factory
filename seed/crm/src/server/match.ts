// 注文の確定: 届いた注文を、どの商談の結果かを候補で出す。照合はコードで行い、AI には任せない。
// 点数の内訳 (reasons) をそのまま画面に出すので、人がなぜその候補かを確かめられる。

export interface OrderLine { product_code: string; product_name: string; quantity: number; unit_price: number }
export interface OppForMatch {
  id: string; name: string; stage: string; amount: number; quote_no: string | null;
  account_id: string; account_name: string; lines: OrderLine[];
}
export interface Candidate { opportunity_id: string; score: number; reasons: string[] }
export interface Diff { field: "quantity" | "unit_price" | "product_code"; product_code: string; order_value: string; opportunity_value: string }

/** 社名の表記ゆれ (株式会社・(株)・空白) を落として比べる */
export function normalizeCompany(s: string): string {
  return s.replace(/株式会社|\(株\)|（株）|有限会社|\s|　/g, "").trim();
}

export function scoreCandidates(order: { sender: string; quote_no: string | null; lines: OrderLine[] }, opps: OppForMatch[]): Candidate[] {
  const sender = normalizeCompany(order.sender);
  const codes = new Set(order.lines.map((l) => l.product_code));
  const out: Candidate[] = [];
  for (const o of opps) {
    if (o.stage === "lost") continue;
    let score = 0;
    const reasons: string[] = [];
    if (order.quote_no && o.quote_no === order.quote_no) { score += 60; reasons.push(`見積番号 ${o.quote_no} が一致`); }
    const acct = normalizeCompany(o.account_name);
    if (acct === sender) { score += 25; reasons.push("取引先名が一致"); }
    else if (acct.includes(sender) || sender.includes(acct)) { score += 15; reasons.push("取引先名が部分一致"); }
    const oppCodes = new Set(o.lines.map((l) => l.product_code));
    const shared = [...codes].filter((c) => oppCodes.has(c));
    if (shared.length) { score += Math.min(15, shared.length * 8); reasons.push(`型番 ${shared.join("・")} が商談にある`); }
    if (o.stage === "won") { score -= 10; reasons.push("この商談は既に受注済み"); }
    if (score >= 20) out.push({ opportunity_id: o.id, score: Math.min(100, score), reasons });
  }
  return out.sort((a, b) => b.score - a.score).slice(0, 3);
}

/** 商談の明細と注文の明細を突き合わせ、ずれを返す。ずれは消さずに残す */
export function diffLines(orderLines: OrderLine[], oppLines: OrderLine[]): Diff[] {
  const diffs: Diff[] = [];
  const byCode = new Map(oppLines.map((l) => [l.product_code, l]));
  for (const l of orderLines) {
    const o = byCode.get(l.product_code);
    if (!o) { diffs.push({ field: "product_code", product_code: l.product_code, order_value: `${l.product_code} ${l.product_name}`, opportunity_value: "商談に無い型番" }); continue; }
    if (o.quantity !== l.quantity) diffs.push({ field: "quantity", product_code: l.product_code, order_value: String(l.quantity), opportunity_value: String(o.quantity) });
    if (o.unit_price !== l.unit_price) diffs.push({ field: "unit_price", product_code: l.product_code, order_value: String(l.unit_price), opportunity_value: String(o.unit_price) });
  }
  return diffs;
}

/** 貼り付けた注文書の文から、見積番号・注文番号・社名・明細を読み取る (AI を使わない最低限の読み取り) */
export function parseOrderText(text: string): { sender: string; quote_no: string | null; order_no: string | null; due_date: string | null; lines: OrderLine[] } {
  const pick = (re: RegExp) => text.match(re)?.[1]?.trim() ?? null;
  const quote_no = pick(/見積(?:番号|No\.?|NO\.?)\s*[:：]?\s*([A-Z]-?\d{4}-\d{3,5})/i);
  const order_no = pick(/注文(?:番号|No\.?|NO\.?)\s*[:：]?\s*([A-Z0-9-]+)/i);
  const due_date = pick(/納期\s*[:：]?\s*(\d{4}[-/年]\d{1,2}[-/月]\d{1,2}日?)/);
  const sender = pick(/^(?:発注者|注文者|会社名|貴社名)?\s*[:：]?\s*(.+?(?:株式会社|\(株\))|株式会社.+?)\s*$/m) ?? "";
  const lines: OrderLine[] = [];
  for (const m of text.matchAll(/([A-Z]{2}-[A-Z0-9]{2,6})\s+(.+?)\s+(\d+)\s*(?:個|台|本|式|セット)?\s+([\d,]+)\s*円?/g)) {
    lines.push({ product_code: m[1], product_name: m[2].trim(), quantity: Number(m[3]), unit_price: Number(m[4].replace(/,/g, "")) });
  }
  return { sender, quote_no, order_no, due_date, lines };
}
