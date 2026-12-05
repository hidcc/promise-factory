// 入力ゼロの活動記録と、引き継ぎ文脈の下書き。
// ルール: 取引先・商談の候補はコードで決める。AI は要点の言い換えだけ。
// AI が返した引用は、元の文に本当にあるものだけ残す (無い引用は捨てる = 作り話を記録にしない)。
import { askJson, type Engine } from "./ai.ts";

export interface Claim { label: string; claim: string; quote: string }
export interface ActivityDraft {
  account_id: string | null;
  opportunity_id: string | null;
  account_reasons: string[];
  summary: string;
  claims: Claim[];
  engine: Engine;
}

/** 記録に残す価値のある話題。見つけた文をそのまま出典にする */
const SIGNALS: { label: string; re: RegExp }[] = [
  { label: "課題", re: /課題|困って|負担|手間|止まって|遅れ/ },
  { label: "予算", re: /予算|万円|費用|コスト|稟議/ },
  { label: "決裁", re: /決裁|部長|役員|社長|承認|稟議/ },
  { label: "時期", re: /来月|今期|来期|月末|\d+月|納期|までに/ },
  { label: "競合", re: /競合|他社|比較|相見積/ },
  { label: "約束", re: /約束|お送りします|送付|提出します|ご提示|対応します/ },
  { label: "数量", re: /\d+\s*(台|個|本|セット|式)/ },
];

export function splitSentences(text: string): string[] {
  return text.split(/(?<=[。！？!?\n])/).map((s) => s.trim()).filter((s) => s.length >= 6);
}

export function ruleClaims(text: string, max = 6): Claim[] {
  const out: Claim[] = [];
  const seen = new Set<string>();
  for (const s of splitSentences(text)) {
    for (const sig of SIGNALS) {
      if (sig.re.test(s) && !seen.has(s)) {
        out.push({ label: sig.label, claim: s.replace(/^[-・\s]+/, ""), quote: s });
        seen.add(s);
        break;
      }
    }
    if (out.length >= max) break;
  }
  return out;
}

export interface Known { accounts: { id: string; name: string; contacts: string[] }[]; opps: { id: string; account_id: string; name: string; quote_no: string | null; codes: string[] }[] }

export function guessTargets(text: string, known: Known) {
  const strip = (s: string) => s.replace(/株式会社|\(株\)|（株）/g, "").trim();
  let best: { id: string; score: number; reasons: string[] } | null = null;
  for (const a of known.accounts) {
    let score = 0;
    const reasons: string[] = [];
    if (text.includes(strip(a.name))) { score += 3; reasons.push(`本文に「${strip(a.name)}」`); }
    for (const c of a.contacts) {
      const family = c.split(/\s|　/)[0];
      if (family.length >= 2 && text.includes(family)) { score += 1; reasons.push(`担当者「${c}」`); break; }
    }
    if (score > 0 && (!best || score > best.score)) best = { id: a.id, score, reasons };
  }
  let opp: string | null = null;
  if (best) {
    const cand = known.opps.filter((o) => o.account_id === best!.id);
    // 手がかりに点を付けて一番高い商談を選ぶ: 見積番号 > 型番 (HS-SP350 は「SP350」とだけ書かれることがある) > 商談名の語
    const score = (o: Known["opps"][number]) =>
      (o.quote_no && text.includes(o.quote_no) ? 10 : 0) +
      o.codes.reduce((s, c) => s + (text.includes(c) ? 4 : text.includes(c.split("-").pop()!) ? 3 : 0), 0) +
      o.name.split(/\s+/).filter((w) => w.length >= 3 && text.includes(w)).length;
    const ranked = cand.map((o) => ({ o, s: score(o) })).filter((x) => x.s > 0).sort((a, b) => b.s - a.s);
    const hit = ranked[0]?.o;
    opp = hit?.id ?? (cand.length === 1 ? cand[0].id : null);
    if (hit) best.reasons.push(`商談「${hit.name}」の見積番号・型番・名前が本文にある`);
  }
  return { account_id: best?.id ?? null, opportunity_id: opp, reasons: best?.reasons ?? ["取引先が本文から特定できない"] };
}

/** AI の引用が元の文にあるかを確かめ、無いものは捨てる */
export function keepGrounded(claims: Claim[], source: string): Claim[] {
  return claims.filter((c) => c.quote && source.includes(c.quote.trim()));
}

export async function draftActivity(text: string, known: Known): Promise<ActivityDraft> {
  const t = guessTargets(text, known);
  const rule = ruleClaims(text);
  const summaryRule = rule.slice(0, 3).map((c) => c.claim).join(" ") || splitSentences(text).slice(0, 2).join(" ");
  const ai = await askJson<{ summary: string; claims: Claim[] }>(
    `次の営業記録の元の文から、CRM に残す要点を作ってください。\n` +
    `- summary: 2 文以内の要約\n- claims: [{label (課題/予算/決裁/時期/競合/約束/数量/その他), claim (言い換え 1 文), quote (元の文からそのまま抜き出した部分)}] を最大 6 件\n` +
    `- quote は必ず元の文に一字一句そのまま存在する部分にする\n\n元の文:\n${text}`,
  );
  if (ai) {
    const grounded = keepGrounded(ai.data.claims ?? [], text);
    if (grounded.length) return { ...t, account_reasons: t.reasons, summary: ai.data.summary, claims: grounded, engine: ai.engine };
  }
  return { ...t, account_reasons: t.reasons, summary: summaryRule, claims: rule, engine: "scripted" };
}

export interface HandoffDraft { brief: string; open_questions: string[]; citations: (Claim & { activity_id: string })[]; engine: Engine }

/** 段が変わるときの申し送り。確定済みの活動の出典だけを材料にする */
export async function draftHandoff(
  account: { name: string },
  fromPhase: string, toPhase: string,
  activities: { id: string; subject: string; occurred_at: string; claims: Claim[] }[],
): Promise<HandoffDraft> {
  const pool = activities.flatMap((a) => a.claims.map((c) => ({ ...c, activity_id: a.id })));
  const order = ["課題", "決裁", "予算", "時期", "競合", "約束", "数量"];
  const picked: typeof pool = [];
  for (const label of order) {
    const hits = pool.filter((c) => c.label === label).slice(-2);
    picked.push(...hits);
  }
  const missing = order.slice(0, 5).filter((l) => !pool.some((c) => c.label === l)).map((l) => `${l}がまだ記録に無い`);
  const ruleBrief = [
    `${account.name} の ${fromPhase}→${toPhase} 申し送り。`,
    ...order.map((l) => {
      const hs = picked.filter((c) => c.label === l);
      return hs.length ? `【${l}】${hs.map((h) => h.claim).join(" / ")}` : null;
    }).filter(Boolean),
  ].join("\n");

  const ai = await askJson<{ brief: string; open_questions: string[] }>(
    `営業の申し送りを作ります (${fromPhase} から ${toPhase} へ)。取引先は ${account.name}。\n` +
    `次の「確定済みの記録」だけを根拠にし、書かれていないことは書かないでください。\n` +
    `- brief: 受け取る人が最初に知るべきことを 5 行以内\n- open_questions: まだ確認できていないことを 3 件以内\n\n` +
    picked.map((c) => `[${c.label}] ${c.quote}`).join("\n"),
  );
  if (ai?.data.brief) return { brief: ai.data.brief, open_questions: ai.data.open_questions ?? missing, citations: picked, engine: ai.engine };
  return { brief: ruleBrief, open_questions: missing, citations: picked, engine: "scripted" };
}
