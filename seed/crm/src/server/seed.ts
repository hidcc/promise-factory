// 架空データ。売り手は「北辰機工株式会社」(工作機械部品の製造・販売)。実在の会社名は使わない。
// `pnpm seed` で data/crm.db を作り直す。
import type { DatabaseSync } from "node:sqlite";
import { rmSync } from "node:fs";
import { join } from "node:path";
import { openDb, run, all, ROOT, tx } from "./db.ts";
import { ruleClaims, guessTargets, type Known } from "./draft.ts";
import { scoreCandidates, type OppForMatch, type OrderLine } from "./match.ts";
import { createObjective, breakdownRevenueInto } from "./goals.ts";

const BASE = new Date("2026-10-26T09:00:00+09:00");
const daysAgo = (d: number, h = 0) => new Date(BASE.getTime() - d * 86400_000 + h * 3600_000).toISOString();
const dateIn = (d: number) => new Date(BASE.getTime() + d * 86400_000).toISOString().slice(0, 10);

export const USERS = [
  { id: "u_mk", name: "佐藤 美咲", role: "MK" },
  { id: "u_is1", name: "高橋 健", role: "IS" },
  { id: "u_is2", name: "伊藤 彩", role: "IS" },
  { id: "u_fs1", name: "田中 翔", role: "FS" },
  { id: "u_fs2", name: "渡辺 真一", role: "FS" },
  { id: "u_cs", name: "山本 理恵", role: "CS" },
  { id: "u_admin", name: "管理者", role: "ADMIN" },
] as const;

const PRODUCTS: Record<string, { name: string; price: number }> = {
  "HS-SP200": { name: "スピンドルユニット SP200", price: 480_000 },
  "HS-SP350": { name: "スピンドルユニット SP350", price: 720_000 },
  "LG-35A": { name: "リニアガイド 35A", price: 38_000 },
  "BS-2010": { name: "ボールねじ 2010", price: 52_000 },
  "CP-40": { name: "カップリング 40", price: 9_800 },
  "MK-01": { name: "保守部品キット 01", price: 64_000 },
};

// [id, 社名, 業種, 従業員, 都道府県, 段, 担当, 健全度, 担当者[名前, 役職, 決裁者]]
const ACCOUNTS: [string, string, string, number, string, "MK" | "IS" | "FS" | "CS", string, number | null, [string, string, boolean][]][] = [
  ["a01", "東邦精密工業株式会社", "精密機械", 1850, "愛知県", "CS", "u_cs", 82, [["中村 隆", "生産技術部 部長", true], ["小林 由紀", "購買課", false]]],
  ["a02", "三陽オートパーツ株式会社", "自動車部品", 3200, "静岡県", "FS", "u_fs1", null, [["加藤 誠", "設備技術課 課長", false], ["吉田 浩二", "製造本部 本部長", true]]],
  ["a03", "北陸ロボテック株式会社", "産業ロボット", 640, "富山県", "FS", "u_fs1", null, [["山田 恵", "開発部", false], ["佐々木 剛", "取締役", true]]],
  ["a04", "白峰金型株式会社", "金型", 280, "石川県", "CS", "u_cs", 41, [["松本 大輔", "工場長", true]]],
  ["a05", "中央油圧株式会社", "油圧機器", 1120, "大阪府", "FS", "u_fs2", null, [["井上 学", "調達部 課長", false], ["木村 直樹", "調達部 部長", true]]],
  ["a06", "丸栄機械商事株式会社", "機械商社", 2400, "東京都", "CS", "u_cs", 67, [["林 智子", "営業管理部", false], ["清水 健太", "営業本部長", true]]],
  ["a07", "青葉メディカル機器株式会社", "医療機器", 900, "宮城県", "IS", "u_is1", null, [["山口 香織", "生産管理", false]]],
  ["a08", "西都プラント株式会社", "プラント", 1500, "福岡県", "FS", "u_fs2", null, [["森 拓也", "設備保全課", false], ["池田 誠一", "工務部 部長", true]]],
  ["a09", "朝日食品機械株式会社", "食品機械", 430, "埼玉県", "IS", "u_is2", null, [["橋本 舞", "設計課", false]]],
  ["a10", "新星エレクトロ株式会社", "電子部品", 5600, "神奈川県", "FS", "u_fs1", null, [["石川 亮", "生産技術センター", false], ["前田 修", "センター長", true]]],
  ["a11", "港南電機株式会社", "電機", 760, "神奈川県", "CS", "u_cs", 90, [["藤田 真理", "保全課 課長", true]]],
  ["a12", "大成工作所株式会社", "工作機械", 350, "長野県", "MK", "u_mk", null, [["岡田 光", "技術部", false]]],
];

// [id, 取引先, 名前, 段階, 担当, 見積番号, 明細[型番, 数量], 完了予定(日後), 次の一手]
const OPPS: [string, string, string, string, string, string | null, [string, number][], number, string][] = [
  ["o01", "a01", "第 3 工場 主軸更新", "won", "u_fs1", "Q-2026-1012", [["HS-SP200", 6], ["MK-01", 6]], -40, "納品済み"],
  ["o02", "a01", "保守部品 年間契約 2027", "negotiate", "u_fs1", "Q-2026-1039", [["MK-01", 24]], 20, "年間単価の回答待ち"],
  ["o03", "a02", "ライン 7 自動化 リニアガイド一式", "quote", "u_fs1", "Q-2026-1042", [["LG-35A", 40], ["BS-2010", 10]], 14, "11/5 までに見積の再提示"],
  ["o04", "a02", "試作ライン スピンドル", "propose", "u_fs1", "Q-2026-1047", [["HS-SP350", 2]], 45, "試作評価の日程調整"],
  ["o05", "a03", "協働ロボ 減速部 ボールねじ", "negotiate", "u_fs1", "Q-2026-1031", [["BS-2010", 30], ["CP-40", 30]], 10, "取締役の決裁待ち"],
  ["o06", "a04", "金型加工機 主軸オーバーホール", "won", "u_fs2", "Q-2026-1008", [["HS-SP200", 2]], -70, "納品済み"],
  ["o07", "a05", "油圧ユニット 組立治具", "quote", "u_fs2", "Q-2026-1044", [["LG-35A", 16], ["CP-40", 16]], 21, "相見積の結果待ち"],
  ["o08", "a05", "既設設備 更新提案", "qualify", "u_fs2", null, [["HS-SP200", 1]], 90, "現場確認"],
  ["o09", "a06", "代理店在庫 補充 Q4", "won", "u_fs2", "Q-2026-1020", [["LG-35A", 80], ["BS-2010", 40], ["CP-40", 120]], -25, "納品中"],
  ["o10", "a06", "代理店在庫 補充 2027 Q1", "quote", "u_fs2", "Q-2026-1050", [["LG-35A", 60], ["CP-40", 100]], 30, "数量の確定待ち"],
  ["o11", "a08", "保全部品 プラント定修", "negotiate", "u_fs2", "Q-2026-1036", [["MK-01", 10], ["CP-40", 40]], 7, "定修日程に合わせた納期回答"],
  ["o12", "a10", "SMT ライン 搬送軸", "propose", "u_fs1", "Q-2026-1049", [["LG-35A", 120], ["BS-2010", 24]], 60, "センター長向け説明会"],
  ["o13", "a10", "検査装置 スピンドル試作", "qualify", "u_fs1", null, [["HS-SP350", 1]], 75, "仕様のすり合わせ"],
  ["o14", "a11", "保全課 予備品", "won", "u_fs2", "Q-2026-1015", [["MK-01", 8], ["CP-40", 20]], -50, "納品済み"],
  ["o15", "a11", "保全課 予備品 追加", "quote", "u_fs2", "Q-2026-1052", [["MK-01", 4]], 12, "見積送付済み"],
  ["o16", "a03", "AGV 駆動部", "lost", "u_fs1", "Q-2026-1003", [["BS-2010", 12]], -60, "他社に決定 (価格)"],
  ["o17", "a07", "検体搬送装置 リニアガイド", "qualify", "u_is1", null, [["LG-35A", 20]], 80, "IS からの引き継ぎ待ち"],
  ["o18", "a02", "金型交換台車", "lost", "u_fs1", "Q-2026-1005", [["LG-35A", 8]], -90, "案件凍結"],
  ["o19", "a08", "プラント 新設ライン", "qualify", "u_fs2", null, [["HS-SP350", 4]], 120, "引き合いの確度確認"],
  ["o20", "a04", "主軸 予備機", "propose", "u_fs2", "Q-2026-1046", [["HS-SP200", 1]], 40, "健全度が低い。CS と同行"],
];

// 確定済みの活動。[取引先, 商談, 種類, 件名, 日前, 担当, 本文]
const ACTS: [string, string | null, string, string, number, string, string][] = [
  ["a02", "o03", "meeting", "ライン 7 自動化 打合せ", 12, "u_fs1",
    "三陽オートパーツの加藤課長と打合せ。ライン 7 の段取り替えに毎回 40 分かかっていることが課題。リニアガイド 35A を 40 本、ボールねじ 2010 を 10 本で見積を依頼された。予算は今期 2,000 万円で、吉田本部長の決裁が必要。競合は他社 2 社と相見積。11 月 5 日までに見積を再提示します。"],
  ["a02", "o03", "email", "Re: 見積 Q-2026-1042 について", 6, "u_fs1",
    "加藤様より。見積 Q-2026-1042 を拝見しました。数量は 40 本で確定ですが、納期を 12 月 10 日までに早められないかとのこと。本部長への稟議は来週上げるそうです。"],
  ["a03", "o05", "meeting", "減速部 仕様確認", 9, "u_fs1",
    "北陸ロボテックの山田様、佐々木取締役と面談。協働ロボの減速部にボールねじ 2010 を 30 本、カップリング 40 を 30 個。取締役の承認が最後に残っている。前回 AGV 案件は価格で他社に負けたので、今回は年間契約で単価を下げてほしいとの要望。"],
  ["a05", "o07", "call", "組立治具 電話", 5, "u_fs2",
    "中央油圧の井上課長から電話。組立治具のリニアガイド 16 本とカップリング 16 個は他社と比較中。木村部長が来月の会議で決める。価格だけでなく納期の安定を重視している。"],
  ["a06", "o09", "meeting", "Q4 在庫補充 キックオフ", 28, "u_fs2",
    "丸栄機械商事の清水本部長、林様と。Q4 の代理店在庫として LG-35A 80 本、BS-2010 40 本、CP-40 120 個で受注。納品は 3 回に分ける約束。注文書は毎回 FAX で届く。過去に数量の書き間違いが 2 回あった。"],
  ["a06", "o10", "email", "2027 Q1 補充の件", 3, "u_fs2",
    "林様より。2027 年 Q1 分は LG-35A 60 本、CP-40 100 個を想定。正式な数量は 11 月中に確定し、FAX で注文書を送るとのこと。"],
  ["a08", "o11", "meeting", "定修 部品打合せ", 8, "u_fs2",
    "西都プラントの森様、池田部長と。12 月の定修に保守部品キット 10 式とカップリング 40 個が必要。定修日程に間に合わないと工事全体が遅れるので、納期の回答を最優先にしてほしい。池田部長が決裁。"],
  ["a10", "o12", "meeting", "SMT 搬送軸 初回提案", 15, "u_fs1",
    "新星エレクトロの石川様。SMT ライン 6 本の搬送軸を更新したい。リニアガイド 120 本、ボールねじ 24 本の規模。センター長の前田様向けに説明会を開いてほしい。来期予算での導入を想定。"],
  ["a01", "o02", "meeting", "年間契約 打合せ", 10, "u_fs1",
    "東邦精密工業の中村部長、小林様。2027 年の保守部品キットを 24 式で年間契約にしたい。単価は今年より 5% 下げてほしいとの要望。回答は今月末までにお送りします。"],
  ["a01", "o01", "call", "主軸 稼働確認", 18, "u_cs",
    "中村部長より、第 3 工場の主軸 6 台は順調に稼働中。保全課の負担が減ったとのこと。来年は第 2 工場も検討したい。"],
  ["a04", "o06", "call", "オーバーホール後の不具合", 4, "u_cs",
    "白峰金型の松本工場長から、オーバーホール後の主軸で振動が出ていると連絡。生産が止まって困っている。至急現場を見てほしい。"],
  ["a11", "o14", "email", "予備品の追加", 7, "u_cs",
    "港南電機の藤田課長より。予備品の在庫が想定より早く減っている。保守部品キットを 4 式追加で見積を依頼したい。"],
  ["a07", "o17", "call", "検体搬送 初回ヒアリング", 11, "u_is1",
    "青葉メディカル機器の山口様と電話。検体搬送装置のリニアガイドを 20 本ほど見直したい。現状は他社品で、摺動音が課題。来期の設計変更に合わせて検討。決裁者はまだ不明。"],
  ["a09", null, "call", "展示会フォロー", 6, "u_is2",
    "朝日食品機械の橋本様。展示会でスピンドルを見て関心を持った。食品機械の洗浄対応が課題。予算は未定。資料をお送りします。"],
];

// 未確定 (AI の下書き待ち) の元の文。[種類, 件名, 日前, 担当, 本文]
const DRAFTS: [string, string, number, string, string][] = [
  ["email", "Fwd: 試作評価の日程", 1, "u_fs1",
    "三陽オートパーツの加藤です。試作ラインのスピンドル SP350 2 台の評価を 11 月第 3 週で行いたいです。評価結果を見て吉田本部長が判断します。日程案をいただけますか。"],
  ["meeting", "白峰金型 現場確認メモ", 0, "u_cs",
    "白峰金型 松本工場長立ち会い。主軸の振動はベアリングの組付け不良の可能性。代替機を 1 台、今週中に貸し出す約束をした。工場長は他社への切り替えも口にしていた。"],
  ["call", "中央油圧 木村部長から", 0, "u_fs2",
    "中央油圧の木村部長から電話。組立治具の件、他社より 8% 高いので値引きできないか。来月の会議で決めるので今月中に回答がほしい。"],
  ["note", "大成工作所 名刺交換", 2, "u_mk",
    "大成工作所の岡田様と展示会で名刺交換。主軸の更新を 2027 年に検討。技術資料を希望。"],
];

// 届いた注文書。[id, 経路, 送り主, 見積番号, 注文番号, 明細[型番, 数量, 単価], 納期(日後), 日前, 本文]
const ORDERS: [string, "fax" | "email", string, string | null, string, [string, number, number][], number, number, string][] = [
  ["r01", "fax", "三陽オートパーツ株式会社", "Q-2026-1042", "SAP-88213", [["LG-35A", 40, 38000], ["BS-2010", 10, 52000]], 45, 0,
    "注 文 書\n北辰機工株式会社 御中\n三陽オートパーツ株式会社 設備技術課\n注文番号: SAP-88213\n見積番号: Q-2026-1042\nLG-35A リニアガイド 35A 40 本 38,000 円\nBS-2010 ボールねじ 2010 10 本 52,000 円\n納期: 2026-12-10\n担当 加藤"],
  ["r02", "fax", "丸栄機械商事株式会社", "Q-2026-1050", "ME-2611-07", [["LG-35A", 60, 38000], ["CP-40", 120, 9800]], 60, 0,
    "注文書\n北辰機工(株) 御中\n丸栄機械商事株式会社 営業管理部 林\n注文No. ME-2611-07　見積No. Q-2026-1050\nLG-35A リニアガイド 35A 60 本 38,000 円\nCP-40 カップリング 40 120 個 9,800 円 (手書きで 100→120 に訂正)\n納期 2027-01-20"],
  ["r03", "email", "西都プラント株式会社", "Q-2026-1036", "SP-3321", [["MK-01", 10, 60000], ["CP-40", 40, 9800]], 30, 1,
    "件名: 定修部品の注文\n西都プラント株式会社 工務部 森です。見積 Q-2026-1036 にて注文します。\n注文番号 SP-3321\nMK-01 保守部品キット 01 10 式 60,000 円\nCP-40 カップリング 40 40 個 9,800 円\n納期 2026-12-01 厳守でお願いします。"],
  ["r04", "fax", "新星エレクトロ株式会社", null, "SE-P-4410", [["LG-35A", 24, 38000]], 40, 2,
    "発注書\n北辰機工株式会社 様\n新星エレクトロ株式会社 生産技術センター\n発注番号 SE-P-4410\nLG-35A リニアガイド 35A 24 本 38,000 円\n納期 2026-12-20\n※試作用"],
  ["r05", "fax", "東和精機株式会社", null, "TW-0091", [["CP-40", 10, 9800]], 20, 1,
    "注文書\n東和精機株式会社\n注文番号 TW-0091\nCP-40 カップリング 40 10 個 9,800 円\n納期 2026-11-20"],
  ["r06", "email", "港南電機株式会社", "Q-2026-1052", "KN-551", [["MK-01", 4, 64000]], 14, 0,
    "港南電機 保全課 藤田です。お見積 Q-2026-1052 の通り注文いたします。\n注文番号: KN-551\nMK-01 保守部品キット 01 4 式 64,000 円\n納期 2026-11-15"],
];

const LEADS: [string, string, string, string, string, string, number, string, string | null, number][] = [
  // [id, 会社, 名前, 役職, 経路, 施策, 点数, 状態, 担当, 日前]
  ["l01", "大成工作所株式会社", "岡田 光", "技術部", "展示会", "JIMTOF 2026", 62, "mql", "u_is2", 2],
  ["l02", "朝日食品機械株式会社", "橋本 舞", "設計課", "展示会", "JIMTOF 2026", 70, "sql", "u_is2", 6],
  ["l03", "青葉メディカル機器株式会社", "山口 香織", "生産管理", "Web 資料", "リニアガイド選定ガイド", 78, "converted", "u_is1", 30],
  ["l04", "東和精機株式会社", "野口 勇", "購買", "Web 問い合わせ", "—", 35, "working", "u_is1", 4],
  ["l05", "富岳バルブ株式会社", "村上 進", "設計", "セミナー", "主軸寿命セミナー", 55, "mql", "u_is1", 9],
  ["l06", "瑞穂ロジテック株式会社", "長谷川 綾", "設備", "Web 資料", "リニアガイド選定ガイド", 20, "new", null, 1],
  ["l07", "桜川ケミカル株式会社", "近藤 亮介", "保全", "紹介", "東邦精密工業 中村部長", 81, "sql", "u_is2", 5],
  ["l08", "北斗精工株式会社", "石井 結衣", "技術", "展示会", "JIMTOF 2026", 15, "disqualified", "u_is2", 12],
  ["l09", "常盤オートメーション株式会社", "坂本 大樹", "開発", "セミナー", "主軸寿命セミナー", 48, "working", "u_is1", 7],
  ["l10", "八幡製缶株式会社", "遠藤 早紀", "生産技術", "Web 資料", "保守部品カタログ", 30, "new", null, 0],
  ["l11", "三陽オートパーツ株式会社", "加藤 誠", "設備技術課 課長", "展示会", "JIMTOF 2025", 90, "converted", "u_is1", 120],
  ["l12", "新星エレクトロ株式会社", "石川 亮", "生産技術センター", "Web 資料", "リニアガイド選定ガイド", 85, "converted", "u_is2", 60],
];

const CASES: [string, string, string, string, string, number][] = [
  ["c01", "a04", "オーバーホール後の主軸振動", "high", "working", 4],
  ["c02", "a06", "注文書の数量訂正の確認", "medium", "new", 0],
  ["c03", "a11", "予備品の消耗が早い", "low", "working", 7],
  ["c04", "a01", "第 2 工場の更新相談", "low", "new", 18],
];

export function seed(db: DatabaseSync) {
  tx(db, () => {
    for (const u of USERS) run(db, "INSERT INTO users (id,name,role,email) VALUES (?,?,?,?)", u.id, u.name, u.role, `${u.id}@hokushin.example`);
    let ci = 0;
    for (const [id, name, ind, emp, pref, phase, owner, health, contacts] of ACCOUNTS) {
      run(db, "INSERT INTO accounts (id,name,industry,employees,prefecture,owner_id,phase,health,created_at) VALUES (?,?,?,?,?,?,?,?,?)",
        id, name, ind, emp, pref, owner, phase, health, daysAgo(200 - ci * 10));
      for (const [cn, title, dm] of contacts) {
        run(db, "INSERT INTO contacts (id,account_id,name,title,email,phone,is_decision_maker) VALUES (?,?,?,?,?,?,?)",
          `ct${String(++ci).padStart(2, "0")}`, id, cn, title, `contact${ci}@${id}.example`, `0${50 + ci}-000-${String(1000 + ci)}`, dm ? 1 : 0);
      }
    }
    for (const [id, acc, name, stage, owner, q, lines, close, next] of OPPS) {
      const amount = lines.reduce((s, [c, qty]) => s + PRODUCTS[c].price * qty, 0);
      run(db, "INSERT INTO opportunities (id,account_id,name,stage,amount,close_date,owner_id,quote_no,next_step,lost_reason,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
        id, acc, name, stage, amount, dateIn(close), owner, q, next, stage === "lost" ? next : null, daysAgo(90), daysAgo(Math.max(0, -close > 0 ? -close : 3)));
      lines.forEach(([c, qty], i) => run(db, "INSERT INTO opportunity_lines (id,opportunity_id,product_code,product_name,quantity,unit_price) VALUES (?,?,?,?,?,?)",
        `${id}_l${i}`, id, c, PRODUCTS[c].name, qty, PRODUCTS[c].price));
    }
    ACTS.forEach(([acc, opp, kind, subject, ago, owner, text], i) => {
      const aid = `act${String(i + 1).padStart(2, "0")}`;
      const claims = ruleClaims(text);
      run(db, "INSERT INTO activities (id,kind,subject,occurred_at,account_id,opportunity_id,owner_id,source_text,summary,draft_engine,status,confirmed_by,confirmed_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
        aid, kind, subject, daysAgo(ago), acc, opp, owner, text, claims.slice(0, 2).map((c) => c.claim).join(" "), "scripted", "confirmed", owner, daysAgo(ago, 1));
      claims.forEach((c, j) => run(db, "INSERT INTO citations (id,owner_type,owner_id,activity_id,quote,claim) VALUES (?,?,?,?,?,?)",
        `${aid}_c${j}`, "activity", aid, aid, c.quote, `[${c.label}] ${c.claim}`));
    });
    const known = knownTargets(db);
    DRAFTS.forEach(([kind, subject, ago, owner, text], i) => {
      const t = guessTargets(text, known);
      const claims = ruleClaims(text);
      run(db, "INSERT INTO activities (id,kind,subject,occurred_at,account_id,opportunity_id,owner_id,source_text,draft_json,draft_engine,status) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
        `dr${i + 1}`, kind, subject, daysAgo(ago, -2), t.account_id, t.opportunity_id, owner, text,
        JSON.stringify({ account_reasons: t.reasons, summary: claims.slice(0, 2).map((c) => c.claim).join(" "), claims }), "scripted", "draft");
    });
    for (const [id, co, name, title, src, camp, score, status, owner, ago] of LEADS) {
      const conv = status === "converted" ? ACCOUNTS.find((a) => a[1] === co)?.[0] ?? null : null;
      run(db, "INSERT INTO leads (id,company,name,title,email,source,campaign,score,status,owner_id,converted_account_id,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
        id, co, name, title, `${id}@lead.example`, src, camp, score, status, owner, conv, daysAgo(ago));
    }
    const opps = oppsForMatch(db);
    for (const [id, ch, sender, q, ono, lines, due, ago, raw] of ORDERS) {
      const ol: OrderLine[] = lines.map(([c, qty, price]) => ({ product_code: c, product_name: PRODUCTS[c].name, quantity: qty, unit_price: price }));
      const cands = scoreCandidates({ sender, quote_no: q, lines: ol }, opps);
      run(db, "INSERT INTO orders (id,received_at,channel,sender,raw_text,quote_no,order_no,lines_json,due_date,status,candidates_json) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
        id, daysAgo(ago, -1), ch, sender, raw, q, ono, JSON.stringify(ol), dateIn(due), cands.length ? "unconfirmed" : "unmatched", JSON.stringify(cands));
    }
    // 引き継ぎ: IS→FS は済み、FS→CS は 1 件が未読
    run(db, "INSERT INTO handoffs (id,account_id,opportunity_id,from_phase,to_phase,from_user,to_user,brief,open_questions,engine,status,created_at,acknowledged_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
      "h01", "a06", "o09", "FS", "CS", "u_fs2", "u_cs",
      "丸栄機械商事の Q4 在庫補充を受注。\n【約束】納品は 3 回に分ける。\n【注意】注文書は毎回 FAX。過去に数量の書き間違いが 2 回あった。",
      JSON.stringify(["2027 Q1 の数量確定日"]), "scripted", "sent", daysAgo(20), null);
    run(db, "INSERT INTO handoffs (id,account_id,opportunity_id,from_phase,to_phase,from_user,to_user,brief,open_questions,engine,status,created_at,acknowledged_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
      "h02", "a02", "o03", "IS", "FS", "u_is1", "u_fs1",
      "三陽オートパーツ 加藤課長。展示会 JIMTOF 2025 から。\n【課題】段取り替えに毎回 40 分。\n【決裁】吉田本部長。",
      JSON.stringify(["予算規模"]), "scripted", "acknowledged", daysAgo(60), daysAgo(59));
    for (const [id, acc, subj, pr, st, ago] of CASES) run(db, "INSERT INTO cases (id,account_id,subject,priority,status,owner_id,created_at) VALUES (?,?,?,?,?,?,?)", id, acc, subj, pr, st, "u_cs", daysAgo(ago));
    run(db, "INSERT INTO audit_log (at,user_id,action,detail) VALUES (?,?,?,?)", new Date().toISOString(), "u_admin", "seed", JSON.stringify({ base: BASE.toISOString() }));
  });
  // ToDo と行動予定 (Salesforce の Task / Event)
  const TASKS: [string, string, string, number, string, string, string][] = [
    ["task", "三陽オートパーツ 見積の再提示", "o03", 10, "high", "u_fs1", "LG-35A 40 本・BS-2010 10 本。納期 12/10 前倒しの可否を添える"],
    ["task", "北陸ロボテック 年間契約の単価案", "o05", 4, "high", "u_fs1", "取締役の決裁前に年間単価を提示"],
    ["task", "西都プラント 定修の納期回答", "o11", 2, "high", "u_fs2", "定修日程に合わせて回答"],
    ["task", "中央油圧 値引きの回答", "o07", 5, "normal", "u_fs2", "他社より 8% 高い件"],
    ["task", "白峰金型 代替機の手配", "a04", 1, "high", "u_cs", "今週中に貸し出す約束"],
    ["task", "朝日食品機械 資料送付", "a09", 3, "normal", "u_is2", "洗浄対応の資料"],
    ["event", "新星エレクトロ センター長向け説明会", "o12", 9, "normal", "u_fs1", "SMT ライン 搬送軸の提案"],
    ["event", "東邦精密工業 第 2 工場 現地調査", "a01", 14, "normal", "u_cs", "来年の更新検討"],
  ];
  TASKS.forEach(([kind, subj, what, inDays, pr, owner, desc], i) => run(db, "INSERT INTO tasks (id,kind,subject,due_at,status,priority,what_type,what_id,owner_id,description,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
    `tk${String(i + 1).padStart(2, "0")}`, kind, subj, kind === "event" ? new Date(BASE.getTime() + inDays * 86400_000 + 5 * 3600_000).toISOString() : dateIn(inDays), "open", pr, what.startsWith("o") ? "Opportunity" : "Account", what, owner, desc, daysAgo(3)));

  // 目的を 1 つ立てて、実績の転換率で分解しておく
  const obj = createObjective(db, { title: "2026 年度下期 受注 5,000 万円", metric: "won_amount", target: 50_000_000, period_start: "2026-10-01T00:00:00+09:00", period_end: "2027-03-31T23:59:59+09:00", owner_id: "u_admin" });
  breakdownRevenueInto(db, obj);
}

export function knownTargets(db: DatabaseSync): Known {
  const accounts = all<{ id: string; name: string }>(db, "SELECT id, name FROM accounts").map((a) => ({
    ...a, contacts: all<{ name: string }>(db, "SELECT name FROM contacts WHERE account_id=?", a.id).map((c) => c.name),
  }));
  const opps = all<{ id: string; account_id: string; name: string; quote_no: string | null }>(db, "SELECT id, account_id, name, quote_no FROM opportunities WHERE stage NOT IN ('lost')").map((o) => ({
    ...o, codes: all<{ product_code: string }>(db, "SELECT product_code FROM opportunity_lines WHERE opportunity_id=?", o.id).map((l) => l.product_code),
  }));
  return { accounts, opps };
}

export function oppsForMatch(db: DatabaseSync): OppForMatch[] {
  return all<Omit<OppForMatch, "lines">>(db,
    "SELECT o.id, o.name, o.stage, o.amount, o.quote_no, o.account_id, a.name account_name FROM opportunities o JOIN accounts a ON a.id=o.account_id").map((o) => ({
    ...o, lines: all<OrderLine>(db, "SELECT product_code, product_name, quantity, unit_price FROM opportunity_lines WHERE opportunity_id=?", o.id),
  }));
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const path = process.env.CRM_DB ?? join(ROOT, "data", "crm.db");
  if (process.argv.includes("--reset")) for (const s of ["", "-wal", "-shm"]) rmSync(path + s, { force: true });
  const db = openDb(path);
  seed(db);
  console.log(`seeded ${path}`);
}
