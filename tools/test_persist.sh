#!/bin/bash
# Persistent deploy end to end: the ISO written raw to an emulated SATA SSD
# (as on real machines), pair, write a fresh kernel to the disk with the
# native AHCI + FAT32 code, reboot through the firmware, check the file
# with mtools.
set -u
cd "$(dirname "$0")/.."
OUT=build/test-persist
rm -rf $OUT && mkdir -p $OUT
export AIOS_CONFIG=$OUT/devices.json AIOS_HOST=127.0.0.1 AIOS_PORT=7701
EFI=kernel/target/x86_64-unknown-uefi/release/aios.efi
cp build/aios.iso $OUT/disk.img && truncate -s 256M $OUT/disk.img
AIOS_ALLOW_REBOOT=1 AIOS_NETDEV_EXTRA=",hostfwd=tcp:127.0.0.1:7701-:7700" \
  timeout 500 python3 tools/harness.py --iso sata:$OUT/disk.img --out $OUT/vm --cmd disks --wait 400 > $OUT/harness.out 2>&1 &
VM=$!
stop() { kill $VM 2>/dev/null; pkill -f "file:$OUT/vm/serial.log" 2>/dev/null; }
fail() { echo "FAIL: $*"; stop; exit 1; }
for i in $(seq 120); do grep -q "devd: remote" $OUT/vm/serial.log 2>/dev/null && break; sleep 1; done
python3 - "$OUT/vm/serial.log" <<'PY' || fail "pairing"
import re, subprocess, sys, time
p = subprocess.Popen(["python3", "tools/aios", "pair", "127.0.0.1"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
code = ""
for _ in range(40):
    m = re.findall(r"pairing code (\d{6})", open(sys.argv[1], errors="replace").read())
    if m:
        code = m[-1]
        break
    time.sleep(0.5)
out = p.communicate(code + "\n", timeout=30)[0]
sys.exit(0 if "paired with" in out else 1)
PY
python3 tools/aios run disks | grep -q "AI-OS boot file" || fail "boot file not found"
python3 tools/aios deploy --persist $EFI | tee $OUT/persist.txt | grep -q "from disk" || fail "persist + reboot"
stop
sleep 2
OFF=$(python3 tools/aios run disks 2>/dev/null | true; grep -o "partition at LBA [0-9]*" $OUT/persist.txt | head -1 | awk '{print $4}')
OFF=${OFF:-136}
mcopy -n -i $OUT/disk.img@@$((OFF*512)) ::/EFI/BOOT/BOOTX64.EFI $OUT/back.efi && cmp -s $OUT/back.efi $EFI || fail "file on disk differs"
cat $OUT/persist.txt
echo "persistent deploy test: PASS"
