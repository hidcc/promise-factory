// 経費申請システム (みなと商事・架空)。データはメモリ上だけに持つ。
import { Hono } from 'hono';
import { serve } from '@hono/node-server';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import * as rules from './src/rules.js';

const here = dirname(fileURLToPath(import.meta.url));
const app = new Hono();

let nextId = 1;
const expenses = [];

function view(e) {
  const approvals = rules.requiredApprovals(e.amount);
  return { ...e, needsManagerApproval: approvals.includes('上長'), approvals };
}

function add(input) {
  const e = { id: nextId++, status: '申請中', applicant: input.applicant, title: input.title, amount: input.amount, hasReceipt: true };
  expenses.push(e);
  return e;
}

// 架空の初期データ
add({ applicant: '佐藤 葵', title: '取引先との会食', amount: 18000 });
add({ applicant: '田中 陸', title: '展示会の出展備品', amount: 64000 });
add({ applicant: '鈴木 結衣', title: '出張の新幹線代', amount: 29800 });

const body = async (c) => { try { return await c.req.json(); } catch { return {}; } };
const find = (c) => expenses.find((e) => e.id === Number(c.req.param('id')));

app.get('/api/expenses', (c) => c.json(expenses.map(view)));
app.get('/api/rules', (c) => c.json(rules.describeRules()));

app.post('/api/expenses', async (c) => {
  const b = await body(c);
  const input = { applicant: b.applicant, title: b.title, amount: Number(b.amount), hasReceipt: b.hasReceipt };
  const error = rules.checkNewExpense(input);
  if (error) return c.json({ error }, 400);
  return c.json(view(add(input)), 201);
});

app.put('/api/expenses/:id', async (c) => {
  const e = find(c);
  if (!e) return c.json({ error: '申請が見つかりません' }, 404);
  const error = rules.checkEdit(e);
  if (error) return c.json({ error }, 409);
  const b = await body(c);
  if (b.title) e.title = b.title;
  if (b.amount !== undefined) e.amount = Number(b.amount);
  return c.json(view(e));
});

app.post('/api/expenses/:id/approve', async (c) => {
  const e = find(c);
  if (!e) return c.json({ error: '申請が見つかりません' }, 404);
  const b = await body(c);
  const error = rules.checkApprove(e, b.approver);
  if (error) return c.json({ error }, 403);
  e.status = '承認済み';
  e.approvedBy = b.approver;
  return c.json(view(e));
});

app.post('/api/expenses/:id/reject', async (c) => {
  const e = find(c);
  if (!e) return c.json({ error: '申請が見つかりません' }, 404);
  const b = await body(c);
  const error = rules.checkReject(e, b.approver, b.reason);
  if (error) return c.json({ error }, 400);
  e.status = '却下';
  e.rejectReason = b.reason;
  return c.json(view(e));
});

app.get('/', (c) => c.html(readFileSync(join(here, 'public/index.html'), 'utf8')));

const port = Number(process.env.PORT || 4101);
serve({ fetch: app.fetch, port, hostname: '127.0.0.1' }, () => console.log(`expense app on ${port}`));
