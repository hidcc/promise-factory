// SQLite (Node 22 組み込み) への接続と、小さな問い合わせ補助。
import { DatabaseSync } from "node:sqlite";
import { readFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { randomUUID } from "node:crypto";

const here = dirname(fileURLToPath(import.meta.url));
export const ROOT = join(here, "..", "..");

export type Row = Record<string, unknown>;

export function openDb(path = process.env.CRM_DB ?? ":memory:"): DatabaseSync {
  if (path !== ":memory:") mkdirSync(dirname(path), { recursive: true });
  const db = new DatabaseSync(path);
  db.exec(path === ":memory:" ? "PRAGMA foreign_keys = ON;" : "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;");
  db.exec(readFileSync(join(here, "schema.sql"), "utf8"));
  return db;
}

export const id = (prefix: string) => `${prefix}_${randomUUID().slice(0, 8)}`;
/** 今日が何日目か。POST /api/daily で 1 進む。時刻もそれに合わせてずらす */
let dayOffset = 0;
export const today = (db: DatabaseSync) => Number((db.prepare("SELECT day FROM clock WHERE id=1").get() as { day: number }).day);
export function advanceDay(db: DatabaseSync): number {
  db.exec("UPDATE clock SET day = day + 1 WHERE id=1");
  dayOffset += 1;
  return today(db);
}
export const now = () => new Date(Date.now() + dayOffset * 86400_000).toISOString();

export function all<T = Row>(db: DatabaseSync, sql: string, ...params: unknown[]): T[] {
  return db.prepare(sql).all(...(params as never[])) as T[];
}
export function one<T = Row>(db: DatabaseSync, sql: string, ...params: unknown[]): T | undefined {
  return db.prepare(sql).get(...(params as never[])) as T | undefined;
}
export function run(db: DatabaseSync, sql: string, ...params: unknown[]) {
  return db.prepare(sql).run(...(params as never[]));
}

export function audit(db: DatabaseSync, userId: string | null, action: string, targetType?: string, targetId?: string, detail?: unknown) {
  run(db, "INSERT INTO audit_log (at, user_id, action, target_type, target_id, detail) VALUES (?, ?, ?, ?, ?, ?)",
    now(), userId, action, targetType ?? null, targetId ?? null, detail === undefined ? null : JSON.stringify(detail));
}

/** 複数の書き込みを 1 つのトランザクションにまとめる */
export function tx<T>(db: DatabaseSync, fn: () => T): T {
  db.exec("BEGIN");
  try {
    const r = fn();
    db.exec("COMMIT");
    return r;
  } catch (e) {
    db.exec("ROLLBACK");
    throw e;
  }
}
