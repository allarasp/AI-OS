#!/usr/bin/env python3
"""End-to-end installer test in QEMU.

1. boot the ISO with a blank 2 GB disk, erase-install onto it
2. boot from the disk alone: AI-OS must come up
3. boot the ISO again and use the non-destructive "add alongside" mode
"""
import os
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-install"
DISK = os.path.join(OUT, "ssd.img")


def step(vm, marker, keys, timeout=60):
    r = vm.wait_for(marker, timeout)
    if r != "ok":
        print(f"FAIL waiting for {marker!r}: {r}")
        print("\n".join(vm.log().splitlines()[-15:]))
        vm.quit()
        sys.exit(1)
    time.sleep(0.5)
    if keys:
        vm.type(keys)
    print(f"ok: {marker!r}")


os.makedirs(OUT, exist_ok=True)
if os.path.exists(DISK):
    os.remove(DISK)
subprocess.run(["truncate", "-s", "2G", DISK], check=True)
disk = ["-drive", f"format=raw,file={DISK},if=none,id=ssd", "-device", "nvme,drive=ssd,serial=aios"]

# 1: erase-install
vm = Vm("build/aios.iso", OUT, 2048, 2, "e1000e", disk)
step(vm, "press I to install", "i")
step(vm, "Choose a disk number", "1")
step(vm, "Choice", "e")
step(vm, "Type ERASE", "ERASE\n")
step(vm, "AI-OS is installed", " ", timeout=120)
time.sleep(3)
vm.quit()

# 2: boot from the SSD only
vm = Vm(None, OUT, 2048, 2, "e1000e", disk, keep_vars=True)
r = vm.wait_for("AIOS-READY", 120)
print("boot from SSD:", r)
if r == "ok":
    time.sleep(2)
    print("shot:", vm.shot("installed-boot"))
log = vm.log()
vm.quit()
if r != "ok":
    print("\n".join(log.splitlines()[-20:]))
    sys.exit(1)

# 3: add-alongside mode on the now-existing ESP. Fresh NVRAM, because the
# installed entry (correctly) boots the SSD ahead of the DVD.
vm = Vm("build/aios.iso", OUT, 2048, 2, "e1000e", disk)
step(vm, "press I to install", "i")
step(vm, "has an EFI system partition", "1")
step(vm, "Choice", "a")
step(vm, "AI-OS is installed", " ", timeout=120)
time.sleep(3)
vm.quit()

# 4: the entry added in step 3 must boot
vm = Vm(None, OUT, 2048, 2, "e1000e", disk, keep_vars=True)
r = vm.wait_for("AIOS-READY", 120)
vm.quit()
print("boot via added entry:", r)
if r != "ok":
    sys.exit(1)
print("installer test: PASS")
