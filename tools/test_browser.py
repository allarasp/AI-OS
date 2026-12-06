#!/usr/bin/env python3
"""Browser test (needs internet through QEMU's user network): open the
Browser from the dock, load pages over HTTPS with the Mozilla roots,
follow a search, check the log for parsed pages."""
import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-browser"
vm = Vm("build/aios.iso", OUT, 2048, 4, "e1000e", ["-device", "qemu-xhci,id=xh", "-device", "usb-mouse,bus=xh.0"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
W, H = 1280, 800
n, tile, gap = 11, 48, 12
x0 = (W - (n * tile + (n - 1) * gap + 28)) // 2 + 14
tx, ty = x0 + 1 * (tile + gap) + 24, H - 64 + 8 + 24
dx, dy = tx - W // 2, ty - H // 2
vm.hmp(f"mouse_move {dx // 2} {dy // 2}")
time.sleep(0.2)
vm.hmp("mouse_button 1")
vm.hmp("mouse_button 0")
time.sleep(1)


def visit(addr, wait=15):
    vm.hmp("sendkey ctrl-l")
    vm.type(addr + "\n")
    t0 = time.time()
    while time.time() - t0 < wait:
        if re.search(r"browser: .* HTTP", vm.log()[-4000:]) and vm.log().count("browser:") > visit.n:
            break
        time.sleep(0.5)
    visit.n = vm.log().count("browser:")


visit.n = 0
visit("example.com")
visit("en.wikipedia.org/wiki/Tallinn")
t0 = time.time()
while time.time() - t0 < 60 and "images done" not in vm.log():
    time.sleep(1)
visit("rust programming language")
print("shot:", vm.shot("01-last"))
# a real login over POST with a session cookie (pure HTML site)
visit("the-internet.herokuapp.com/login")
vm.hmp("sendkey tab")
vm.type("tomsmith")
vm.hmp("sendkey tab")
vm.type("SuperSecretPassword!\n")
t0 = time.time()
while time.time() - t0 < 20 and "herokuapp.com/secure HTTP 200" not in vm.log():
    time.sleep(0.5)
print("shot:", vm.shot("02-login"))
log = vm.log()
vm.quit()
loads = re.findall(r"browser: (\S+) HTTP (\d+) (\d+) KB \d+ ms, (\d+) blocks, (\d+) links", log)
for l in loads:
    print(" ", l)
problems = []
if len(loads) < 3:
    problems.append(f"only {len(loads)} pages loaded")
for (u, st, kb, blocks, links) in loads:
    if "herokuapp" in u:
        continue
    want = 1 if "example.com" in u else 20
    if int(blocks) < want:
        problems.append(f"{u} parsed into only {blocks} blocks")
if "duckduckgo" not in log:
    problems.append("search did not go to DuckDuckGo")
for name in ("cookies", "password vault"):
    if f"browser: {name} self-test ok" not in log:
        problems.append(f"{name} self-test did not pass")
for name in ("image",):
    if f"browser: {name} self-test ok" not in log:
        problems.append(f"{name} self-test did not pass")
shown = [int(n) for n in re.findall(r"images done: (\d+) shown", log)]
print("images shown per page:", shown)
if not shown or max(shown) < 10:
    problems.append("Wikipedia's images did not load")
if "herokuapp.com/secure HTTP 200" not in log:
    problems.append("login form (POST + cookie) did not reach the secure page")
print("problems:", problems)
print("browser test:", "PASS" if ok and not problems else "FAIL")
