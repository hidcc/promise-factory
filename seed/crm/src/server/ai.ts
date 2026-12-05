// AI への接続。エンジンは data/llm.json で切り替える (呼ぶたびに読み直す)。
//   scripted : 呼ばない。各機能が持つ決まった手順 (ルール) の結果をそのまま使う
//   codex    : `codex exec` を子プロセスで呼ぶ
//   grok     : `grok -p` (Grok Build CLI) を子プロセスで呼ぶ
//   http     : OpenAI 互換の chat/completions (Azure OpenAI も可) = 顧客テナント内の AI に差し替える口
// どのエンジンでも失敗したら null を返し、呼び出し側がルールの結果に落とす。画面にはどちらで出したかを必ず出す。
import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { spawn } from "node:child_process";
import { ROOT } from "./db.ts";

export type Engine = "scripted" | "codex" | "grok" | "http";

export interface AiConfig {
  engine: Engine;
  codex?: { model?: string; timeout_s?: number };
  grok?: { model?: string; timeout_s?: number };
  http?: { base_url: string; api_key?: string; model: string; timeout_s?: number; azure?: boolean };
}

const CONFIG_PATH = join(ROOT, "data", "llm.json");

export function loadConfig(): AiConfig {
  // テストや AI を止めたいときは CRM_AI_ENGINE=scripted で data/llm.json より優先する
  if (process.env.CRM_AI_ENGINE === "scripted") return { engine: "scripted" };
  if (!existsSync(CONFIG_PATH)) return { engine: "scripted" };
  try {
    return { engine: "scripted", ...JSON.parse(readFileSync(CONFIG_PATH, "utf8")) };
  } catch {
    return { engine: "scripted" };
  }
}

/** 画面の下帯に出す「AI の処理場所」 */
export function whereAiRuns(cfg = loadConfig()): string {
  switch (cfg.engine) {
    case "scripted": return "AI は呼んでいません (ルールで下書き)";
    case "codex": return "Codex (OpenAI) で下書き";
    case "grok": return "Grok (xAI) で下書き";
    case "http": return cfg.http?.azure ? "顧客テナントの Azure OpenAI で下書き" : cfg.http?.base_url?.includes("127.0.0.1:8977") ? "Grok (この PC の中継から xAI) で下書き" : `OpenAI 互換 (${cfg.http?.base_url ?? "?"}) で下書き`;
  }
}

function runCli(cmd: string, args: string[], timeoutS: number): Promise<string | null> {
  return new Promise((resolve) => {
    const child = spawn(cmd, args, { cwd: join(ROOT, "data"), stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    const timer = setTimeout(() => { child.kill("SIGKILL"); resolve(null); }, timeoutS * 1000);
    child.stdout.on("data", (b) => (out += b));
    child.on("error", () => { clearTimeout(timer); resolve(null); });
    child.on("close", (code) => { clearTimeout(timer); resolve(code === 0 ? out : null); });
  });
}

async function callHttp(h: NonNullable<AiConfig["http"]>, prompt: string): Promise<string | null> {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), (h.timeout_s ?? 60) * 1000);
  try {
    const headers: Record<string, string> = { "content-type": "application/json" };
    if (h.api_key) headers[h.azure ? "api-key" : "authorization"] = h.azure ? h.api_key : `Bearer ${h.api_key}`;
    const res = await fetch(`${h.base_url.replace(/\/$/, "")}/chat/completions`, {
      method: "POST", headers, signal: ctrl.signal,
      body: JSON.stringify({ model: h.model, messages: [{ role: "user", content: prompt }], temperature: 0.2 }),
    });
    if (!res.ok) return null;
    const j = (await res.json()) as { choices?: { message?: { content?: string } }[] };
    return j.choices?.[0]?.message?.content ?? null;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

/** 文字列の中から最初の JSON オブジェクトを取り出す (前後の説明文は捨てる) */
export function extractJson<T>(text: string): T | null {
  const start = text.indexOf("{");
  const end = text.lastIndexOf("}");
  if (start < 0 || end <= start) return null;
  try {
    return JSON.parse(text.slice(start, end + 1)) as T;
  } catch {
    return null;
  }
}

/** プロンプトを投げて JSON を受け取る。scripted か失敗なら null */
export async function askJson<T>(prompt: string, cfg = loadConfig()): Promise<{ data: T; engine: Engine } | null> {
  const p = `${prompt}\n\n出力は JSON オブジェクト 1 つだけ。説明文やコードブロックは付けない。`;
  let text: string | null = null;
  switch (cfg.engine) {
    case "scripted":
      return null;
    case "codex":
      text = await runCli("codex", ["exec", "--skip-git-repo-check", "-m", cfg.codex?.model ?? "gpt-6-astra", p], cfg.codex?.timeout_s ?? 90);
      break;
    case "grok":
      text = await runCli("grok", ["-p", p, ...(cfg.grok?.model ? ["-m", cfg.grok.model] : []), "--disable-web-search"], cfg.grok?.timeout_s ?? 120);
      break;
    case "http":
      if (cfg.http) text = await callHttp(cfg.http, p);
      break;
  }
  const data = text ? extractJson<T>(text) : null;
  return data ? { data, engine: cfg.engine } : null;
}
