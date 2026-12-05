#!/bin/sh
# Promise Factory を止めて起動し直す (4100〜4103 番を使っているものを止める)
cd "$(dirname "$0")/.."
for p in 4100 4101 4102 4103; do
  pid=$(ss -ltnpH "sport = :$p" 2>/dev/null | sed -n 's/.*pid=\([0-9]*\).*/\1/p' | head -1)
  [ -n "$pid" ] && kill "$pid"
done
sleep 1
nohup node factory/server.js > workspaces/server.log 2>&1 &
sleep 2
cat workspaces/server.log
