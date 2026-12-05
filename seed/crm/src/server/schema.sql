-- 営業 CRM v0 のデータモデル。項目名は Salesforce の標準オブジェクトに寄せる (取り込み・書き出しで対応が取れるように)。
-- 段 (phase) は The Model の 4 段: MK / IS / FS / CS。

CREATE TABLE IF NOT EXISTS users (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  role TEXT NOT NULL CHECK (role IN ('MK','IS','FS','CS','ADMIN')),
  email TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS accounts (            -- Account
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  industry TEXT,
  employees INTEGER,
  prefecture TEXT,
  owner_id TEXT REFERENCES users(id),
  phase TEXT NOT NULL DEFAULT 'MK' CHECK (phase IN ('MK','IS','FS','CS')),
  health INTEGER,                                  -- CS の健全度 0-100 (CS 段のみ)
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS contacts (            -- Contact
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  name TEXT NOT NULL,
  title TEXT,
  email TEXT,
  phone TEXT,
  is_decision_maker INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS leads (               -- Lead
  id TEXT PRIMARY KEY,
  company TEXT NOT NULL,
  name TEXT NOT NULL,
  title TEXT,
  email TEXT,
  source TEXT NOT NULL,                            -- 展示会 / Web 資料 / セミナー / 紹介 …
  campaign TEXT,
  score INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'new' CHECK (status IN ('new','working','mql','sql','converted','disqualified')),
  owner_id TEXT REFERENCES users(id),
  converted_account_id TEXT REFERENCES accounts(id),
  converted_opportunity_id TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS opportunities (       -- Opportunity
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  name TEXT NOT NULL,
  stage TEXT NOT NULL CHECK (stage IN ('qualify','propose','quote','negotiate','won','lost')),
  amount INTEGER NOT NULL DEFAULT 0,               -- 円
  close_date TEXT,
  owner_id TEXT REFERENCES users(id),
  quote_no TEXT,                                   -- 見積番号 (注文の確定で照合に使う)
  next_step TEXT,
  lost_reason TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  -- 日付は「何日目か」の整数でも持つ (数字の集計とフォローの判定に使う)。下のトリガーが入れる
  created_day INTEGER,
  quoted_day INTEGER,                              -- 見積 (quote) の段階に入った日
  closed_day INTEGER,                              -- 成立・不成立になった日
  last_contact_day INTEGER,                        -- こちらから顧客に最後に連絡した日 (見積を出した日、フォローの連絡をした日)
  follow_up_due INTEGER NOT NULL DEFAULT 0,        -- 1 なら担当者の「あなたの番」にフォローの依頼が出る
  follow_up_count INTEGER NOT NULL DEFAULT 0,      -- 見積の後に担当者がフォローの連絡をした回数
  reapproach_due INTEGER NOT NULL DEFAULT 0,       -- 1 なら担当者の「あなたの番」に、休眠商談への再アプローチの依頼が出る
  reapproach_count INTEGER NOT NULL DEFAULT 0,     -- 不成立になった後に、担当者が再アプローチの連絡をした回数
  revived_from TEXT                                -- 休眠商談から生まれた再商談なら、元の商談の id
);

-- 不成立の理由の選択肢。営業企画部が設定画面から名前を変えることがある
CREATE TABLE IF NOT EXISTS lost_reasons (value TEXT PRIMARY KEY, position INTEGER NOT NULL);
INSERT OR IGNORE INTO lost_reasons (value, position) VALUES ('価格', 1), ('他社に決定', 2), ('返事を待つ間に他社に決定', 3), ('予算不足', 4), ('仕様が合わない', 5);

-- 今日が何日目か。1 行だけ
CREATE TABLE IF NOT EXISTS clock (id INTEGER PRIMARY KEY CHECK (id = 1), day INTEGER NOT NULL);
INSERT OR IGNORE INTO clock (id, day) VALUES (1, 60);

CREATE TRIGGER IF NOT EXISTS opp_created AFTER INSERT ON opportunities WHEN NEW.created_day IS NULL BEGIN
  UPDATE opportunities SET created_day = (SELECT day FROM clock),
    quoted_day = CASE WHEN NEW.stage = 'quote' THEN (SELECT day FROM clock) END,
    last_contact_day = CASE WHEN NEW.stage = 'quote' THEN (SELECT day FROM clock) END WHERE id = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS opp_quoted AFTER UPDATE OF stage ON opportunities WHEN NEW.stage = 'quote' AND OLD.stage != 'quote' BEGIN
  UPDATE opportunities SET quoted_day = (SELECT day FROM clock), last_contact_day = (SELECT day FROM clock), follow_up_due = 0 WHERE id = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS opp_closed AFTER UPDATE OF stage ON opportunities WHEN NEW.stage IN ('won','lost') AND OLD.stage NOT IN ('won','lost') BEGIN
  UPDATE opportunities SET closed_day = (SELECT day FROM clock), follow_up_due = 0, reapproach_due = 0 WHERE id = NEW.id;
END;

CREATE TABLE IF NOT EXISTS opportunity_lines (   -- OpportunityLineItem
  id TEXT PRIMARY KEY,
  opportunity_id TEXT NOT NULL REFERENCES opportunities(id),
  product_code TEXT NOT NULL,                      -- 型番
  product_name TEXT NOT NULL,
  quantity INTEGER NOT NULL,
  unit_price INTEGER NOT NULL
);

-- 活動。source_text が元の文、AI の下書きは draft_*、人が確定すると confirmed_by/at が入る。
CREATE TABLE IF NOT EXISTS activities (          -- Task / Event / EmailMessage をまとめたもの
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('email','meeting','call','note','fax')),
  subject TEXT NOT NULL,
  occurred_at TEXT NOT NULL,
  account_id TEXT REFERENCES accounts(id),
  opportunity_id TEXT REFERENCES opportunities(id),
  lead_id TEXT REFERENCES leads(id),
  owner_id TEXT REFERENCES users(id),
  source_text TEXT NOT NULL,
  summary TEXT,                                    -- 確定した要点
  draft_json TEXT,                                 -- AI の下書き (候補・要点・出典の範囲)
  draft_engine TEXT,                               -- どのエンジンで作ったか (scripted / codex / grok / http)
  status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','confirmed','discarded')),
  confirmed_by TEXT REFERENCES users(id),
  confirmed_at TEXT
);

-- 出典。確定した記録 (活動・引き継ぎ・注文) が元の文のどこを根拠にしたか
CREATE TABLE IF NOT EXISTS citations (
  id TEXT PRIMARY KEY,
  owner_type TEXT NOT NULL CHECK (owner_type IN ('activity','handoff','order')),
  owner_id TEXT NOT NULL,
  activity_id TEXT REFERENCES activities(id),      -- 根拠の元の活動
  quote TEXT NOT NULL,                             -- 引用した文
  claim TEXT NOT NULL                              -- その引用から言っていること
);

-- 引き継ぎ (IS→FS、FS→CS)。受け取る側が「読んだ」を押すまで完了しない
CREATE TABLE IF NOT EXISTS handoffs (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  opportunity_id TEXT REFERENCES opportunities(id),
  from_phase TEXT NOT NULL,
  to_phase TEXT NOT NULL,
  from_user TEXT REFERENCES users(id),
  to_user TEXT REFERENCES users(id),
  brief TEXT NOT NULL,                             -- 申し送り本文
  open_questions TEXT,                             -- 未確認のこと
  engine TEXT,
  status TEXT NOT NULL DEFAULT 'sent' CHECK (status IN ('sent','acknowledged')),
  created_at TEXT NOT NULL,
  acknowledged_at TEXT
);

-- 届いた注文。確定すると商談が受注になる。ずれは order_diffs に残す
CREATE TABLE IF NOT EXISTS orders (
  id TEXT PRIMARY KEY,
  received_at TEXT NOT NULL,
  channel TEXT NOT NULL CHECK (channel IN ('fax','email','paste')),
  sender TEXT NOT NULL,                            -- 注文書に書かれた社名
  raw_text TEXT NOT NULL,                          -- 読み取った全文
  quote_no TEXT,
  order_no TEXT,
  lines_json TEXT NOT NULL,                        -- [{product_code, product_name, quantity, unit_price}]
  due_date TEXT,
  status TEXT NOT NULL DEFAULT 'unconfirmed' CHECK (status IN ('unconfirmed','confirmed','unmatched')),
  candidates_json TEXT,                            -- 候補の商談 [{opportunity_id, score, reasons[]}]
  opportunity_id TEXT REFERENCES opportunities(id),
  confirmed_by TEXT REFERENCES users(id),
  confirmed_at TEXT
);

CREATE TABLE IF NOT EXISTS order_diffs (
  id TEXT PRIMARY KEY,
  order_id TEXT NOT NULL REFERENCES orders(id),
  field TEXT NOT NULL,                             -- quantity / unit_price / product_code / due_date
  product_code TEXT,
  order_value TEXT,
  opportunity_value TEXT,
  resolved INTEGER NOT NULL DEFAULT 0,
  note TEXT
);

CREATE TABLE IF NOT EXISTS cases (               -- Case (CS)
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  subject TEXT NOT NULL,
  priority TEXT NOT NULL CHECK (priority IN ('high','medium','low')),
  status TEXT NOT NULL CHECK (status IN ('new','working','closed')),
  owner_id TEXT REFERENCES users(id),
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  at TEXT NOT NULL,
  user_id TEXT,
  action TEXT NOT NULL,
  target_type TEXT,
  target_id TEXT,
  detail TEXT
);

-- 目標の分解 (Addness 型: 目的 → ゴール → ToDo)。進み具合は CRM の実データから計算する。
-- level: objective (目的) / kpi (段ごとのゴール) / todo (行動)
CREATE TABLE IF NOT EXISTS goals (
  id TEXT PRIMARY KEY,
  parent_id TEXT REFERENCES goals(id) ON DELETE CASCADE,
  level TEXT NOT NULL CHECK (level IN ('objective','kpi','todo')),
  title TEXT NOT NULL,
  metric TEXT,                                     -- won_amount / won_count / opps_open / sql / mql / leads / activities / handoffs_ack / orders_confirmed / cs_healthy
  target REAL,
  baseline REAL NOT NULL DEFAULT 0,                -- 分解した時点の値 (そこからの伸びを見る)
  phase TEXT,                                      -- MK / IS / FS / CS
  owner_id TEXT REFERENCES users(id),
  period_start TEXT,
  period_end TEXT,
  due_date TEXT,
  linked_type TEXT,                                -- opportunity / account / lead / order / handoff / activity
  linked_id TEXT,
  rationale TEXT,                                  -- この数字・この行動になった理由 (計算式)
  priority REAL NOT NULL DEFAULT 0,
  source TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual','breakdown','ai')),
  status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','done')),
  done_at TEXT,
  created_at TEXT NOT NULL
);

-- ToDo と行動予定 (Salesforce の Task / Event)。活動 (activities) は「記録」、こちらは「これからやること」
CREATE TABLE IF NOT EXISTS tasks (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('task','event')),
  subject TEXT NOT NULL,
  due_at TEXT,                                     -- task は期日、event は開始
  end_at TEXT,
  status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','completed')),
  priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('high','normal','low')),
  what_type TEXT, what_id TEXT,                    -- 関連先 (Account / Opportunity / Case / Lead)
  who_id TEXT,                                     -- 担当者 (Contact)
  owner_id TEXT REFERENCES users(id),
  description TEXT,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS follows (user_id TEXT NOT NULL, record_id TEXT NOT NULL, PRIMARY KEY (user_id, record_id));
