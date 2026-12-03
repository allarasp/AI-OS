#!/bin/bash
# End-to-end test of remote development: pair, run, screenshot, hot deploy
# (twice), crash in a hot-deployed build -> automatic rollback to the disk
# image with the crash message preserved.
set -u
cd "$(dirname "$0")/.."
OUT=build/test-remote
rm -rf $OUT && mkdir -p $OUT
export AIOS_CONFIG=$OUT/devices.json AIOS_HOST=127.0.0.1
PORT=7700
if (echo > /dev/tcp/127.0.0.1/$PORT) 2>/dev/null; then echo "port $PORT busy (another VM running?)"; exit 1; fi
AIOS_ALLOW_REBOOT=1 AIOS_NETDEV_EXTRA=",hostfwd=tcp:127.0.0.1:$PORT-:7700" \
  timeout 400 python3 tools/harness.py --out $OUT/vm --cmd log --wait 300 > $OUT/harness.out 2>&1 &
VM=$!
stop() { kill $VM 2>/dev/null; pkill -f "file:$OUT/vm/serial.log" 2>/dev/null; }
fail() { echo "FAIL: $*"; stop; exit 1; }
for i in $(seq 120); do (echo > /dev/tcp/127.0.0.1/$PORT) 2>/dev/null && grep -q "devd: remote" $OUT/vm/serial.log 2>/dev/null && break; sleep 1; done
# pairing: the code appears on screen (and on the serial console)
python3 - "$OUT/vm/serial.log" <<'PY' || fail "pairing"
import re, subprocess, sys, time
p = subprocess.Popen(["python3", "tools/aios", "pair", "127.0.0.1"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
code = None
for _ in range(40):
    m = re.findall(r"pairing code (\d{6})", open(sys.argv[1], errors="replace").read())
    if m:
        code = m[-1]
        break
    time.sleep(0.5)
out = p.communicate((code or "") + "\n", timeout=30)[0]
print(out.strip().splitlines()[-1])
sys.exit(0 if "paired with" in out else 1)
PY
python3 tools/aios info | grep -q "generation=0" || fail "info"
python3 tools/aios run status | grep -q "uptime" || fail "run status"
python3 tools/aios shot $OUT/shot.png | grep -q "1280x800" || fail "screenshot"
python3 tools/aios deploy | tee $OUT/deploy1.txt | grep -q "generation 1" || fail "deploy 1"
python3 tools/aios deploy | tee $OUT/deploy2.txt | grep -q "generation 2" || fail "deploy 2"
python3 tools/aios run cpus | grep -q "4 of 4 CPUs online" || fail "SMP after hot deploy"
python3 tools/aios run net | grep -q "address   10.0.2.15" || fail "network after hot deploy"
python3 tools/aios run dev crashtest >/dev/null 2>&1
for i in $(seq 60); do python3 tools/aios info 2>/dev/null | grep -q "generation=0" && break; sleep 2; done
python3 tools/aios info | grep -q "generation=0" || fail "rollback to disk image"
python3 tools/aios crash | grep -q "gen 2 at" || fail "crash record"
stop
cat $OUT/deploy1.txt
echo "remote development test: PASS"
