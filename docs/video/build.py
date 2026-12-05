#!/usr/bin/env python3
"""実際に押して進めた通し (raw/*.webm) を、暖色の背景・浮いた窓・丸い字幕で 60 秒にまとめる"""
import json, subprocess, glob, os, urllib.parse, datetime
os.chdir(os.path.dirname(os.path.abspath(__file__)))
ML = json.load(open('marks.json')); M = {m['name']: m for m in ML}; T = lambda n: M[n]['t']
S = json.load(open('final-state.json')); raw = sorted(glob.glob('raw/*.webm'), key=os.path.getsize)[-1]
K = 1; VW, VH = 1440, 810  # 撮った動画は 1920x1080 の枠の左上 1440x810 に写っている
def zoom(name, z=1.45):  # 押した所のまわりに寄る
    m = M[name]; w, h = VW / z, VH / z; x = min(max(m['x'] - w / 2, 0), VW - w); y = min(max(m['y'] - h / 2, 0), VH - h); return (x, y, w, h)
def graph(name):  # 係の図に寄る
    m = M[name]; cx = m['x'] + m['width'] / 2; w = min(VW, m['width'] + 50); h = w * 9 / 16; x = min(max(cx - w / 2, 0), VW - w); y = min(max(m['y'] - 24, 0), VH - h); return (x, y, w, h)
FULL = (0, 0, 1440, 810)
ts = lambda r: datetime.datetime.strptime(r['at'], '%Y/%m/%d %H:%M:%S').timestamp()
runs = {r['role']: r for r in S['runs']}
t0 = ts(runs['strategist']) + 0.8 - T('propose-done')
a1 = ts(runs['architect']) - t0; s1 = max(ts(runs[r]) - t0 for r in ('data', 'api', 'ui') if r in runs)
b0, b1 = T('build-start'), T('build-done')
# (名前, 開始, 終わり, 出す秒数, 切り出す範囲, 字幕, 早送りか)
segs = [
 ('a1', T('start'), T('click-ingest') + 1.0, 2.5, zoom('click-ingest', 1.3), "An engineer's handover doc. One click to read it.", 0),
 ('a2', T('graph1') + 0.5, T('ingest-done'), 3.5, graph('graph1'), 'Every rule becomes a promise, with tests.', 1),
 ('a3', T('review') - 3.5, T('click-accept') + 1.2, 3.5, FULL, 'Each promise is checked against the live app.', 0),
 ('b1', T('nav-growth') + 0.6, T('click-propose') + 0.8, 2.2, FULL, 'Next: the business numbers.', 0),
 ('b2', T('click-propose') + 0.8, T('propose-done'), 1.3, FULL, 'Next: the business numbers.', 1),
 ('b3', T('propose-done'), T('click-adopt') + 1.2, 5.0, FULL, 'AI proposes what to build next, ranked by revenue.', 0),
 ('c1', b0, a1 + 1, 5.0, graph('graph2'), 'One click. The Architect splits the work.', 1),
 ('c2', a1 + 1, s1 + 1, 8.0, graph('graph2'), 'Three AI engineers code in parallel, each locked to its own files.', 1),
 ('c3', s1 + 1, b1 + 1.2, 8.0, graph('graph2'), 'Review. Safety gate. Promise tests. No AI decides pass or fail.', 1),
 ('d1', T('change-shown') - 2.4, T('change-scrolled'), 4.0, FULL, 'Every promise still holds.', 0),
 ('d2', T('click-confirm') - 1.6, T('click-confirm') + 1.2, 2.5, zoom('click-confirm', 1.5), 'A human approves.', 0),
 ('d3', T('confirmed') - 2.6, T('confirmed'), 2.5, FULL, 'Shipped, with the evidence on record.', 0),
 ('e1', T('click-advance') - 1.6, T('click-advance') + 1.0, 2.5, zoom('click-advance', 1.4), 'Thirty days later.', 0),
 ('e2', T('click-advance') + 1.0, T('advance-done'), 1.5, FULL, 'Thirty days later.', 1),
 ('e3', T('outcome') - 4.4, T('outcome'), 4.5, FULL, 'The result is measured on real data, not claimed.', 0),
 ('e4', T('end') - 4.0, T('end'), 3.5, FULL, 'An FDE that stays. Promise Factory.', 0),
]
os.makedirs('ov', exist_ok=True); os.makedirs('seg', exist_ok=True); jobs = []; plan = []
for name, a, b, out, crop, cap, ff in segs:
    if not ff: a = max(a, b - out * 1.3)
    a = max(a, 0); x = (b - a) / out
    jobs.append((name, 'c=' + urllib.parse.quote(cap) + (f'&x={max(2, round(x))}' if ff and x >= 1.6 else ''))); plan.append((name, a, b, out, crop))
    print(name, f'{a:.1f}-{b:.1f}', f'x{x:.1f}', cap)
open('ov/jobs.json', 'w').write(json.dumps(jobs))
subprocess.run(['node', '/home/hiden/dev/ai-partner-desktop/_ov.mjs', os.getcwd()], check=True)
FF = ['ffmpeg', '-y', '-loglevel', 'error']; enc = ['-c:v', 'libx264', '-preset', 'veryfast', '-crf', '17', '-pix_fmt', 'yuv420p', '-r', '30', '-an']; parts = []
for i, (name, a, b, out, (cx, cy, cw, ch)) in enumerate(plan):
    f = f'seg/{i:02d}-{name}.mp4'
    vf = (f"[0:v]trim=start={a:.3f}:end={b:.3f},setpts={(out/(b-a)):.6f}*(PTS-STARTPTS),fps=30,crop={int(cw)//2*2}:{int(ch)//2*2}:{int(cx)}:{int(cy)},scale=1680:945:flags=lanczos[v];"
          f"color=c=white:s=1920x1080:r=30[bg];[bg][v]overlay=120:74[t];[t][1:v]overlay=0:0,trim=duration={out}[o]")
    subprocess.run(FF + ['-i', raw, '-i', f'ov/{name}.png', '-filter_complex', vf, '-map', '[o]'] + enc + [f], check=True); parts.append(f)
open('seg/list.txt', 'w').write(''.join(f"file '{os.path.abspath(p)}'\n" for p in parts))
subprocess.run(FF + ['-f', 'concat', '-safe', '0', '-i', 'seg/list.txt', '-i', '../music-gemini.mp3', '-filter_complex', '[1:a]volume=0.10,afade=t=in:d=1,afade=t=out:st=58.5:d=1.5[a]', '-map', '0:v', '-map', '[a]', '-c:v', 'copy', '-c:a', 'aac', '-b:a', '160k', '-t', '60', 'promise-factory-demo-v5.mp4'], check=True)
print(os.path.getsize('promise-factory-demo-v5.mp4'))
