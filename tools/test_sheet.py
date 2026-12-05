#!/usr/bin/env python3
"""Sheets test: enter numbers and formulas, save as CSV on an emulated SATA
disk, verify the file with mtools (screenshot shows computed values)."""
import os
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-sheet"
os.makedirs(OUT, exist_ok=True)
disk = os.path.join(OUT, "disk.img")
shutil.copy("build/aios.iso", disk)
os.truncate(disk, 256 << 20)
vm = Vm("sata:" + disk, OUT, 2048, 4, "e1000e", ["-device", "qemu-xhci,id=xh", "-device", "usb-mouse,bus=xh.0"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
W, H = 1280, 800
n, tile, gap = 11, 48, 12
x0 = (W - (n * tile + (n - 1) * gap + 28)) // 2 + 14
# move to the Sheets tile and click
tx, ty = x0 + 4 * (tile + gap) + 24, H - 64 + 8 + 24
dx, dy = tx - W // 2, ty - H // 2
while dx or dy:
    sx, sy = max(-100, min(100, dx)) // 2, max(-100, min(100, dy)) // 2
    if sx == 0 and sy == 0:
        sx, sy = dx, dy
        vm.hmp(f"mouse_move {sx} {sy}")
        break
    vm.hmp(f"mouse_move {sx} {sy}")
    dx, dy = dx - 2 * sx, dy - 2 * sy
vm.hmp("mouse_button 1")
vm.hmp("mouse_button 0")
time.sleep(0.8)
for line in ["Rent\t900\n", "Food\t420\n", "Power\t75.5\n", "Total\t=SUM(B1:B3)\n", "Share\t=B4/3\n", "Check\t=IF(B4>1000,\"over\",\"ok\")\n"]:
    # Tab moves right; Enter commits and moves down; then go back to column A
    vm.type(line)
    vm.hmp("sendkey left")
time.sleep(0.5)
vm.hmp("sendkey ctrl-s")
time.sleep(0.3)
for _ in range(12):
    vm.hmp("sendkey backspace")
vm.type("/budget.csv\n")
time.sleep(1.0)
print("shot:", vm.shot("01-sheet"))
vm.quit()
time.sleep(1)
out = os.path.join(OUT, "budget.csv")
r = subprocess.run(["mcopy", "-n", "-i", f"{disk}@@{136 * 512}", "::/budget.csv", out], capture_output=True, text=True)
csv = open(out).read() if r.returncode == 0 else ""
print(repr(csv))
want = 'Rent,900\nFood,420\nPower,75.5\nTotal,=SUM(B1:B3)\nShare,=B4/3\nCheck,"=IF(B4>1000,""over"",""ok"")"\n'
print("sheet test:", "PASS" if ok and csv == want else "FAIL")
