#!/bin/bash
# Every test, one after the other
cd "$(dirname "$0")/.." && cargo build --release -q && cargo build --release -q --target x86_64-pc-windows-gnu
{ cargo test --release -p rescue_core 2>&1 | grep -E "^test .*(ok|FAILED)$" | sed 's/^/unit: /'
python3 tests/t_carve.py | tail -2; python3 tests/t_fs.py | sed -n '/^SUMMARY/,$p'; python3 tests/t_lost.py | grep -E "^(PASS|FAIL).*:|partitions"; python3 tests/t_scale.py; python3 tests/t_linux.py; python3 tests/t_win.py | grep "=>"; tests/fuzz.sh 240 ${1:-11}; } > /tmp/all.log 2>&1; echo finished >> /tmp/all.log
