// 夜の処理。POST /api/daily で日付が 1 進んだ直後に 1 回呼ばれる。today は進めた後の「何日目か」。
// 今は何もしない。止まっている商談のフォローなど、毎日自動で見直したいことはここに足す。
import type { DatabaseSync } from "node:sqlite";

export function dailyJob(db: DatabaseSync, today: number): void {
  void db;
  void today;
}
