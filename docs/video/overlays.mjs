import { chromium } from 'playwright'; import fs from 'fs';
const dir = process.argv[2]; const jobs = JSON.parse(fs.readFileSync(dir + '/ov/jobs.json'));
const b = await chromium.launch(); const p = await b.newPage({ viewport: { width: 1920, height: 1080 } });
for (const [name, q] of jobs) { await p.goto(`file://${dir}/overlays.html?${q}`); await p.waitForTimeout(250); await p.evaluate(() => document.fonts.ready); await p.screenshot({ path: `${dir}/ov/${name}.png`, omitBackground: true }); }
await b.close();
