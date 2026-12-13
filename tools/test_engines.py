#!/usr/bin/env python3
"""Juhan engines: their tables are current, every engine passes its tests
in Node (tools/engines_check.mjs) and in the kernel's own QuickJS (the
'engines' command in QEMU). The chat path with a model is measured on the
real machine by tools/juhan_bench.py."""
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
os.chdir(ROOT)
fails = []
r = subprocess.run([sys.executable, "tools/mk_aios_tables.py", "--check"], capture_output=True, text=True)
if r.returncode:
    fails.append("aios table stale")
r = subprocess.run(["node", "tools/engines_check.mjs"], capture_output=True, text=True)
if r.returncode:
    fails.append("node: " + r.stdout.strip().splitlines()[-1])
ids = re.findall(r'^\s+\("(\w+)", include_str!\("../data/juhans/engines/', open("engine/src/jengine.rs").read(), re.M)
vm = Vm("build/aios.iso", "build/test-engines", 2048, 4, "e1000e", [])
vm.wait_for("AIOS-READY", 180)
vm.type("engines\n")
deadline = time.time() + 400
while time.time() < deadline and len(re.findall(r"engines: \w+ \d+/\d+ tests pass", vm.log())) < len(ids):
    time.sleep(2)
got = dict((m[0], (int(m[1]), int(m[2]))) for m in re.findall(r"engines: (\w+) (\d+)/(\d+) tests pass", vm.log()))
for i in ids:
    if i not in got or got[i][0] != got[i][1]:
        fails.append(f"kernel {i}: {got.get(i)}")
vm.shot("engines")
if "AI-OS CRASH" in vm.log():
    fails.append("crash")
vm.quit()
print(f"engines test ({len(ids)} engines):", "PASS" if not fails else "FAIL " + ", ".join(fails))
