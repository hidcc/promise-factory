#!/bin/sh
# Rust 版の Promise Factory を止めて起動し直す (4200 番と、プロジェクトのアプリ 4211〜)
cd "$(dirname "$0")/.."
pid=$(ss -ltnpH "sport = :4200" 2>/dev/null | sed -n 's/.*pid=\([0-9]*\).*/\1/p' | head -1)
[ -n "$pid" ] && kill "$pid" && sleep 2
# 前の起動で残った業務アプリがあれば止める (デモは 4211〜4213)
for p in 4211 4212 4213; do
  old=$(ss -ltnpH "sport = :$p" 2>/dev/null | sed -n 's/.*pid=\([0-9]*\).*/\1/p' | head -1)
  [ -n "$old" ] && kill "$old"
done
mkdir -p data
nohup server/target/debug/promise-factory > data/server.log 2>&1 &
sleep 3
cat data/server.log
