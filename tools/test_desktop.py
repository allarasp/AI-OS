#!/usr/bin/env python3
"""Desktop test: boot with a USB mouse, open apps from the dock, click the
calculator, drag a window; screenshots in build/test-desktop/."""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-desktop"
vm = Vm("build/aios.iso", OUT, 2048, 4, "e1000e", ["-device", "qemu-xhci,id=xh", "-device", "usb-mouse,bus=xh.0", "-device", "usb-kbd,bus=xh.0"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(2)
problems = []
if "USB mouse" not in vm.log():
    problems.append("no USB mouse detected")


def move_to(x, y, cur=[640, 400]):
    # QEMU relative motion; AI-OS doubles steps larger than 6
    dx, dy = x - cur[0], y - cur[1]
    while dx or dy:
        sx = max(-100, min(100, dx))
        sy = max(-100, min(100, dy))
        if abs(sx) > 12 or abs(sy) > 12:
            sx, sy = sx // 2, sy // 2
            vm.hmp(f"mouse_move {sx} {sy}")
            dx -= 2 * sx
            dy -= 2 * sy
        else:
            sx, sy = max(-6, min(6, sx)), max(-6, min(6, sy))
            vm.hmp(f"mouse_move {sx} {sy}")
            dx -= sx
            dy -= sy
    cur[0], cur[1] = x, y
    time.sleep(0.3)


def click(x, y):
    move_to(x, y)
    vm.hmp("mouse_button 1")
    time.sleep(0.15)
    vm.hmp("mouse_button 0")
    time.sleep(0.4)


print("shot:", vm.shot("00-desktop"))
# dock: 3 tiles of 48 px, 12 px apart, centred at the bottom (1280x800)
W, H = 1280, 800
n, tile, gap = 10, 48, 12
total = n * tile + (n - 1) * gap + 28
x0 = (W - total) // 2 + 14
ty = H - 64 + 8 + 24
click(x0 + 6 * (tile + gap) + 24, ty)  # calculator
print("shot:", vm.shot("01-calc-open"))
for k in "12+30*2=":
    vm.type(k)
time.sleep(0.5)
print("shot:", vm.shot("02-calc-typed"))
# drag the calculator by its title bar
cx, cy = W // 2 - 160 + 100, 40 + 40 + 15
move_to(cx, cy)
vm.hmp("mouse_button 1")
time.sleep(0.2)
move_to(cx + 300, cy + 60)
vm.hmp("mouse_button 0")
time.sleep(0.5)
print("shot:", vm.shot("03-dragged"))
log = vm.log()
if "AI-OS CRASH" in log:
    problems.append("crash")
vm.quit()
print("problems:", problems)
print("desktop test:", "PASS" if ok and not problems else "FAIL")
