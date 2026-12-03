#!/usr/bin/env python3
"""Context menus, clipboard and file operations: copy/paste, rename,
delete in Files (keyboard + right-click), copy/paste in Notes, the
desktop and power menus, Settings. Verified on disk with mtools."""
import os
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-menus"
os.makedirs(OUT, exist_ok=True)
disk = os.path.join(OUT, "disk.img")
shutil.copy("build/aios.iso", disk)
os.truncate(disk, 256 << 20)
vm = Vm("sata:" + disk, OUT, 2048, 4, "e1000e", ["-device", "qemu-xhci,id=xh", "-device", "usb-mouse,bus=xh.0"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
W, H = 1280, 800
pos = [W // 2, H // 2]


def move(x, y):
    dx, dy = x - pos[0], y - pos[1]
    while dx or dy:
        sx, sy = max(-100, min(100, dx)), max(-100, min(100, dy))
        if abs(sx) > 12 or abs(sy) > 12:
            sx, sy = sx // 2, sy // 2
            vm.hmp(f"mouse_move {sx} {sy}")
            dx, dy = dx - 2 * sx, dy - 2 * sy
        else:
            sx, sy = max(-6, min(6, sx)), max(-6, min(6, sy))
            vm.hmp(f"mouse_move {sx} {sy}")
            dx, dy = dx - sx, dy - sy
    pos[0], pos[1] = x, y


def click(x, y, b=1):
    move(x, y)
    vm.hmp(f"mouse_button {b}")
    vm.hmp("mouse_button 0")
    time.sleep(0.3)


def keys(*ks):
    for k in ks:
        vm.hmp(f"sendkey {k}")


problems = []
# files to work with, made from the console
vm.type("mkdir /work\n")
vm.type("write /work/a.txt alpha\n")
time.sleep(0.5)
# desktop right-click menu (on the wallpaper below the windows' bottom edge)
click(W // 2, H - 66, 2)  # QEMU: 1 left, 2 right, 4 middle
time.sleep(0.4)
print("shot:", vm.shot("01-desktop-menu"))
keys("esc")
time.sleep(0.2)
# power menu
click(W - 26, 20)
time.sleep(0.4)
print("shot:", vm.shot("02-power-menu"))
keys("esc")
# Files via the dock (index 1 of 9)
n, tile, gap = 10, 48, 12
x0 = (W - (n * tile + (n - 1) * gap + 28)) // 2 + 14
click(x0 + 2 * (tile + gap) + 24, H - 64 + 8 + 24)
time.sleep(0.8)
# navigate: root listing has aios, EFI, work... select "work": type to move is not supported, use End/Up
keys("end")  # last entry (files sort after folders; work is a folder: aios, EFI, work)
time.sleep(0.2)
keys("ret")  # open /work
time.sleep(0.5)
keys("ctrl-c", "ctrl-v")  # copy a.txt, paste -> "a (copy).txt"
time.sleep(0.8)
keys("home", "f2")
for _ in range(30):
    keys("backspace")
vm.type("renamed.txt\n")
time.sleep(0.8)
print("shot:", vm.shot("03-files"))
# right-click in the list -> menu shot
click(W // 2 - 200, 40 + 24 + 30 + 96 + 10, 2)
time.sleep(0.4)
print("shot:", vm.shot("04-files-menu"))
keys("esc")
# delete the selected (renamed.txt was at home=first? select first and delete it)
keys("end", "delete")
time.sleep(0.2)
vm.type("y\n")
time.sleep(0.8)
print("shot:", vm.shot("05-deleted"))
# Notes: type, select all, copy, paste at the end, save
click(x0 + 3 * (tile + gap) + 24, H - 64 + 8 + 24)
time.sleep(0.8)
vm.type("hello")
keys("ctrl-a", "ctrl-c", "end", "ctrl-v", "ctrl-s")
time.sleep(0.3)
for _ in range(20):
    keys("backspace")
vm.type("/work/clip.txt\n")
time.sleep(0.8)
# Settings via dock (index 8)
click(x0 + 9 * (tile + gap) + 24, H - 64 + 8 + 24)
time.sleep(0.8)
print("shot:", vm.shot("06-settings"))
vm.quit()
time.sleep(1)
r = subprocess.run(["mdir", "-b", "-i", f"{disk}@@{136 * 512}", "::/work"], capture_output=True, text=True)
names = sorted(os.path.basename(l.strip()) for l in r.stdout.splitlines() if l.strip())
print("in /work:", names)
if names != ["a.txt", "clip.txt"]:
    problems.append(f"expected a.txt and clip.txt in /work, got {names}")
clip = os.path.join(OUT, "clip.txt")
subprocess.run(["mcopy", "-n", "-i", f"{disk}@@{136 * 512}", "::/work/clip.txt", clip], capture_output=True)
got = open(clip).read() if os.path.exists(clip) else ""
if got != "hellohello":
    problems.append(f"clipboard note: {got!r}")
r = subprocess.run(["/tmp/claude-1000/-home-allar-AI-OS/93806aeb-5602-45ad-9c24-cc01c9bab7d9/scratchpad/dosfs/x/usr/sbin/fsck.fat", "-n", f"{disk}"], capture_output=True, text=True)
print("problems:", problems)
print("menus test:", "PASS" if ok and not problems else "FAIL")
