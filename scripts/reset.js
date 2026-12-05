// デモを最初からやり直す。アプリを最初の版に戻し、約束と作業中の記録を消す。
import { cpSync, rmSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
for (const d of ['app', 'notebook', 'workspaces', 'releases']) rmSync(join(root, d), { recursive: true, force: true });
cpSync(join(root, 'seed', 'app'), join(root, 'app'), { recursive: true });
for (const d of ['notebook/evidence', 'workspaces', 'releases']) mkdirSync(join(root, d), { recursive: true });
console.log('最初の状態に戻しました。動かしている Promise Factory は起動し直してください。');
