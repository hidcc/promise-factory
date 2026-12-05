// 夜の処理。POST /api/daily で日付が 1 進んだ直後に 1 回呼ばれる。today は進めた後の「何日目か」。
// 今は何もしない。止まっている見積のフォローや、休眠商談の見直しなど、毎日自動で見直したいことはここに足す。
import type { DatabaseSync } from "node:sqlite";

export function dailyJob(db: DatabaseSync, today: number): void {
  void db;
  void today;
}
