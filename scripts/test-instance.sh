#!/bin/sh
# 公開中のものに触れずに試すための、もう 1 つの本体 (14300 番、業務アプリは 14311〜、DB は pf_test、置き場所は data-test/)
cd "$(dirname "$0")/.."
pid=$(ss -ltnpH "sport = :14300" 2>/dev/null | sed -n 's/.*pid=\([0-9]*\).*/\1/p' | head -1)
[ -n "$pid" ] && kill "$pid" && sleep 2
[ "$1" = stop ] && exit 0
mkdir -p data-test
DBURL=$(grep ^DATABASE_URL server/.env | cut -d= -f2- | sed 's|/promise_factory$|/pf_test|')
DATABASE_URL="$DBURL" PF_PORT=14300 PF_PORT_FIRST=14310 PF_DATA="$PWD/data-test" PF_ACCESS_TEAM= PF_ACCESS_AUD= PF_DEV_USER=dev@localhost PF_ADMINS=dev@localhost PF_SANDBOX=docker PF_DEMO_REPO="${PF_DEMO_REPO:-}" \
  nohup server/target/release/promise-factory > data-test/server.log 2>&1 &
sleep 4
cat data-test/server.log
