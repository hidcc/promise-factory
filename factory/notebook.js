// Enterprise Notebook の読み書き。正本は promises.json。Markdown は毎回そこから作り直す。
import { existsSync, readFileSync, writeFileSync, appendFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { describeCase } from './runner.js';

export function notebookAt(dir) {
  const file = (name) => join(dir, name);
  mkdirSync(join(dir, 'evidence'), { recursive: true });

  const exists = () => existsSync(file('promises.json'));
  const read = () => (exists() ? JSON.parse(readFileSync(file('promises.json'), 'utf8')) : null);

  function write(nb) {
    writeFileSync(file('promises.json'), JSON.stringify(nb, null, 2));
    const policies = { 約束ごと: Object.fromEntries(nb.promises.map((p) => [p.id, p.policy])), 承認段階の追加: nb.general?.addApprovalStage || '要確認', 根拠: nb.general?.quote || '' };
    writeFileSync(file('policies.json'), JSON.stringify(policies, null, 2));
    writeFileSync(file('promises.md'), toMarkdown(nb));
  }

  const now = () => new Date().toLocaleString('ja-JP', { timeZone: 'Asia/Tokyo' });
  const appendDecision = (text) => appendFileSync(file('decisions.md'), `\n## ${now()}\n\n${text}\n`);
  const appendChange = (text) => appendFileSync(file('changes.md'), `\n## ${now()}\n\n${text}\n`);
  function saveEvidence(name, data) {
    writeFileSync(join(dir, 'evidence', `${name}.json`), JSON.stringify(data, null, 2));
    return `notebook/evidence/${name}.json`;
  }
  function start(title) {
    writeFileSync(file('decisions.md'), `# 判断と承認の記録\n\n${title}\n`);
    writeFileSync(file('changes.md'), `# 改修の記録\n\n${title}\n`);
  }
  const readText = (name) => (existsSync(file(name)) ? readFileSync(file(name), 'utf8') : '');
  return { exists, read, write, appendDecision, appendChange, saveEvidence, start, readText };
}

function toMarkdown(nb) {
  const lines = [`# ${nb.app} の約束 (Promise)`, '', `第 ${nb.version} 版 / もとの文書: ${nb.docSource}`, '', 'このファイルは promises.json から自動で作っています。直すときは Promise Factory から行ってください。', ''];
  for (const p of nb.promises) {
    lines.push(`## ${p.id} ${p.title} (第 ${p.version} 版・${p.status})`, '', p.statement, '');
    if (p.source?.quote) lines.push(`根拠の一文: 「${p.source.quote}」`, '');
    lines.push(`変えられる人: ${p.policy?.change || '要確認'}${p.policy?.range ? ` (${p.policy.range.min.toLocaleString('ja-JP')}〜${p.policy.range.max.toLocaleString('ja-JP')} の範囲)` : ''}`, '', '確認例:', '');
    for (const k of p.cases) {
      const d = describeCase(k);
      lines.push(`- ${d.label}`);
      for (const l of d.lines) lines.push(`  - ${l}`);
    }
    lines.push('');
  }
  return lines.join('\n');
}
