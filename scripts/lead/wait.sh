#!/bin/bash
# Wait until each Run leaves pending/running, then print run=status.
# usage: scripts/lead/wait.sh <run_id>...  (re-reads the token each poll; stops after 3 h)
S="$HOME/Library/Application Support/polyclave"; left="$*"; end=$((SECONDS+10800))
while [ -n "$left" ] && [ $SECONDS -lt $end ]; do n=""
  for r in $left; do T=$(cat "$S/local-auth.token")
    st=$(curl -s -m 10 -H "authorization: Bearer $T" http://127.0.0.1:4310/api/runs/$r | python3 -c 'import sys,json;print(json.load(sys.stdin)["run"]["status"])' 2>/dev/null)
    case "$st" in pending|running|"") n="$n $r";; *) echo "$r=$st";; esac; done
  left=$(echo $n); [ -n "$left" ] && sleep 30; done; true
