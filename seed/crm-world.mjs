// 架空の世界。業務アプリ (営業 CRM) の API だけを使って、日を進めながら商談を作り、担当者と顧客を動かす。
// この架空の世界の前提:
// - 見積を受け取った顧客は、毎日 25% の確率で結論を出す。最後に連絡をもらってから 3 日以内なら 42%、4 日以上放っておかれると 15% の確率で発注する。金額や担当者では変わらない。
// - 担当者は忙しく、連絡が途絶えた見積に自分で気づいて連絡するのは 1 日 5% だけ。「あなたの番」にフォローの依頼 (follow_up_due) が出ていれば、その日に 90% が連絡する。
// - 不成立のまま 14 日以上たった商談 (休眠商談) に、担当者が自分から再アプローチするのは 1 日 1% だけ。「あなたの番」に再アプローチの依頼 (reapproach_due) が出ていれば、その日に 90% が連絡する。
// - 再アプローチを受けた顧客が再検討に応じる確率は、不成立の理由で決まる: 予算不足 (改名後は「予算・時期未定」) 30%、返事を待つ間に他社に決定 12%、それ以外 2%。応じたら再商談 (見積の段階) が生まれる。
// 使い方: node crm-world.mjs <アプリの URL> <日数> [dump]
const [base, daysArg, dump] = process.argv.slice(2);
const days = Number(daysArg || 30);
const call = async (method, path, user, body) => {
  const res = await fetch(base + path, { method, headers: { 'content-type': 'application/json', 'x-user': user }, body: body ? JSON.stringify(body) : undefined });
  return { status: res.status, body: await res.json().catch(() => null) };
};
let seed = 20261205;
const rnd = () => { seed = (seed * 1664525 + 1013904223) % 4294967296; return seed / 4294967296; };
const pick = (list) => list[Math.floor(rnd() * list.length)];
const TITLES = ['治具の追加製作', '検査装置の更新', '部品の定期供給', '試作品の加工', '主軸ユニットの更新', '搬送ラインの改造', 'リニアガイド一式', '保守部品の年間契約'];
const OWNERS = ['u_fs1', 'u_fs2'];
const accounts = (await call('GET', '/api/accounts', 'u_admin')).body.map((a) => a.id);

// 設定で「予算不足」の名前が変えられていたら、新しい名前で記録する (現場は設定の選択肢から選ぶため)
const BUDGET = (await call('GET', '/api/config', 'u_admin')).body.lostReasons.includes('予算不足') ? '予算不足' : '予算・時期未定';
const start = (await call('GET', '/api/today', 'u_admin')).body.today;
seed += start;
for (let i = 0; i < days; i++) {
  const { today } = (await call('POST', '/api/daily', 'u_admin')).body;
  const opps = (await call('GET', '/api/opportunities', 'u_admin')).body.filter((o) => o.id.startsWith('o_'));
  for (const o of opps.filter((x) => x.stage === 'quote')) {
    // 担当者のフォロー
    const gap = today - o.last_contact_day;
    if (o.follow_up_due ? rnd() < 0.9 : gap >= 4 && rnd() < 0.05) { await call('POST', `/api/opportunities/${o.id}/contact`, o.owner_id); o.last_contact_day = today; }
    // 顧客の結論
    if (rnd() >= 0.25) continue;
    const warm = today - o.last_contact_day <= 3;
    if (rnd() < (warm ? 0.42 : 0.15)) await call('POST', `/api/opportunities/${o.id}/stage`, o.owner_id, { stage: 'won' });
    else await call('POST', `/api/opportunities/${o.id}/stage`, o.owner_id, { stage: 'lost', lost_reason: warm ? pick(['他社に決定', '価格', '仕様が合わない', BUDGET]) : pick(['返事を待つ間に他社に決定', '返事を待つ間に他社に決定', BUDGET]) });
  }
  // 休眠商談への再アプローチ
  for (const o of opps.filter((x) => x.stage === 'lost' && x.closed_day !== null && today - x.closed_day >= 14 && x.reapproach_count === 0)) {
    if (!(o.reapproach_due ? rnd() < 0.9 : rnd() < 0.01)) continue;
    await call('POST', `/api/opportunities/${o.id}/reapproach`, o.owner_id);
    const p = ['予算不足', '予算・時期未定'].includes(o.lost_reason) ? 0.3 : o.lost_reason === '返事を待つ間に他社に決定' ? 0.12 : 0.02;
    if (rnd() < p) await call('POST', `/api/opportunities/${o.id}/revive`, o.owner_id);
  }
  // 前日までの見極めの商談に見積を出す
  for (const o of opps.filter((x) => x.stage === 'qualify')) await call('POST', `/api/opportunities/${o.id}/stage`, o.owner_id, { stage: 'quote' });
  // 新しい商談
  for (let k = 0; k < 2 + (rnd() < 0.4 ? 1 : 0); k++) {
    await call('POST', '/api/sf/sobjects/Opportunity', pick(OWNERS), { Name: pick(TITLES), AccountId: pick(accounts), StageName: 'qualify', CloseDate: '2027-03-31', Amount: (Math.floor(rnd() * 46) + 5) * 100000 });
  }
}
const end = (await call('GET', '/api/today', 'u_admin')).body.today;
if (dump) console.log(JSON.stringify((await call('GET', '/api/history-dump', 'u_admin')).body));
else console.log(JSON.stringify({ from: start, to: end }));
