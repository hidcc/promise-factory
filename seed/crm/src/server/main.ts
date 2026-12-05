// サーバー: /api と、build 済みの画面 (dist/) を配る。port は CRM_PORT (既定 8960)。
import { Hono } from "hono";
import { serve } from "@hono/node-server";
import { serveStatic } from "@hono/node-server/serve-static";
import { existsSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { openDb, all, ROOT } from "./db.ts";
import { seed } from "./seed.ts";
import { api } from "./api.ts";
import { records } from "./records.ts";
import { growth } from "./growth.ts";
import { loadHistory } from "./history.ts";

const db = openDb();
if (!all(db, "SELECT 1 FROM users LIMIT 1").length) { seed(db); loadHistory(db); }

const app = new Hono();
app.route("/api", growth(db));
app.route("/api", api(db));
app.route("/api/sf", records(db));

const dist = join(ROOT, "dist");
const page = (name: string) => (existsSync(join(dist, name)) ? readFileSync(join(dist, name), "utf8") : null);
// 入口は営業画面。The Model 画面は /standard。どちらも相対パスで動く (別の窓口の下に置かれても壊れない)
app.get("/", (c) => { const h = page("lightning.html"); return h ? c.html(h) : c.text("画面が build されていません", 503); });
app.get("/standard", (c) => { const h = page("index.html"); return h ? c.html(h) : c.text("画面が build されていません", 503); });
app.use("/*", serveStatic({ root: relative(process.cwd(), dist) || "." }));

const port = Number(process.env.PORT ?? process.env.CRM_PORT ?? 8960);
serve({ fetch: app.fetch, port, hostname: "127.0.0.1" }, () => console.log(`sales-crm http://127.0.0.1:${port}`));
