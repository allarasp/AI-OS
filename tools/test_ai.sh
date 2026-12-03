#!/bin/sh
# End-to-end test of the AI agent loop against tools/mock_claude.py.
# Builds a separate ISO with a test config; the release ISO is untouched.
set -e
cd "$(dirname "$0")/.."
OUT=build/test-ai
mkdir -p $OUT
make esp >/dev/null
cp build/esp.img $OUT/esp.img
printf 'anthropic_key=sk-ant-test-000000000000000000000000\nai_endpoint=http://10.0.2.2:8765\n' > $OUT/config
mcopy -o -i $OUT/esp.img $OUT/config ::/aios/config
python3 tools/mock_claude.py --port 8765 --report $OUT/mock-report.json &
MOCK=$!
trap 'kill $MOCK 2>/dev/null' EXIT
sleep 1
python3 tools/harness.py --iso sata:$OUT/esp.img --out $OUT --cmd "ai make the timer use less power" --wait 25 | grep -E "boot:|shot:|CRASH"
python3 - <<'PY'
import json, sys
r = json.load(open("build/test-ai/mock-report.json"))
print("rounds:", r["rounds"], "problems:", r["problems"])
sys.exit(1 if r["problems"] or r["rounds"] != 5 else 0)
PY
mcopy -n -i $OUT/esp.img ::/notes/power.txt $OUT/power.txt && grep -q "100 Hz" $OUT/power.txt || { echo "file not on disk"; exit 1; }
echo "AI loop test: PASS"
