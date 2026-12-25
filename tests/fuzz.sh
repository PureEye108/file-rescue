#!/bin/bash
# fuzz.sh <seconds> <seed>: damage practice drives at random, memory limited to 3 GB
cd "$(dirname "$0")/.." && cargo build --profile fuzz --example fuzz -p rescue_core 2>&1 | grep -E "^(error|warning)|-->"
ulimit -v 3500000
./target/fuzz/examples/fuzz $1 $2 /home/claude/work/small_*.img > /tmp/fuzz$2.log 2>&1; rc=$?
grep -E "panicked|PANIC|tried|memory|overflow|index out" /tmp/fuzz$2.log | sed -E 's/state [0-9]+/state N/; s/\([0-9]+\)/(T)/; s/(len is|index is) [0-9]+/\1 N/g; s/[0-9]{4,}/#/g' | sort | uniq -c | sort -rn | head -${3:-25}; echo "exit $rc"
