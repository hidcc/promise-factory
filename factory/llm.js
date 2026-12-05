// AI の呼び出し口。今は手元の claude -p を使う。別のモデルに替えるときはこのファイルだけ直す。
import { spawn } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const MODEL = process.env.PF_MODEL || 'sonnet';
const EMPTY = join(tmpdir(), 'promise-factory-empty');
mkdirSync(EMPTY, { recursive: true });

// tools: '' なら道具なし (文章と JSON を返すだけ)。cwd を渡すとその中だけで作業する
export function ask({ system, prompt, cwd = EMPTY, tools = '', timeoutMs = 300000 }) {
  return new Promise((resolve, reject) => {
    const args = ['-p', '--model', MODEL, '--system-prompt', system, '--setting-sources', 'project',
      '--strict-mcp-config', '--disable-slash-commands', '--output-format', 'json'];
    if (tools) args.push('--permission-mode', 'acceptEdits');
    args.push('--tools', tools);
    const env = { ...process.env };
    delete env.CLAUDECODE; delete env.CLAUDE_CODE_ENTRYPOINT;
    const child = spawn('claude', args, { cwd, env });
    let out = ''; let err = '';
    const timer = setTimeout(() => { child.kill('SIGKILL'); reject(new Error('AI の応答が時間内に返りませんでした')); }, timeoutMs);
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.on('error', (e) => { clearTimeout(timer); reject(e); });
    child.on('close', () => {
      clearTimeout(timer);
      try {
        const j = JSON.parse(out);
        if (j.is_error) return reject(new Error(`AI がエラーを返しました: ${String(j.result).slice(0, 300)}`));
        resolve({ text: String(j.result ?? ''), model: MODEL, seconds: Math.round((j.duration_ms || 0) / 1000) });
      } catch {
        reject(new Error(`AI の出力を読めませんでした: ${(err || out).slice(0, 300)}`));
      }
    });
    child.stdin.end(prompt);
  });
}

// JSON を返させる。前後に余計な文が付いても最初の { から最後の } までを読む。読めなければ 1 回だけやり直す
export async function askJson(opts) {
  let lastError;
  for (let i = 0; i < 2; i++) {
    const r = await ask(opts);
    const s = r.text.indexOf('{'); const e = r.text.lastIndexOf('}');
    if (s >= 0 && e > s) {
      try { return { json: JSON.parse(r.text.slice(s, e + 1)), model: r.model, seconds: r.seconds }; } catch (x) { lastError = x; }
    } else lastError = new Error('JSON が見つかりません');
  }
  throw new Error(`AI の返した JSON を読めませんでした (${lastError.message})`);
}
