#!/usr/bin/env python3
"""Headless QEMU test harness for AI-OS.

Boots the ISO under OVMF, waits for the kernel's AIOS-READY marker on the
serial port, types commands with the monitor's `sendkey`, and saves PNG
screenshots. Exits non-zero if the kernel crashes or never becomes ready.

  tools/harness.py --iso build/aios.iso --out build/test \
      --cmd status --cmd hw --shot final
"""
import argparse
import os
import shutil
import socket
import struct
import subprocess
import sys
import time
import zlib

OVMF = os.path.expanduser("~/.local/aios-tools/root/usr/share/OVMF")

KEYMAP = {
    " ": "spc", "\n": "ret", "-": "minus", "=": "equal", ".": "dot", ",": "comma",
    "/": "slash", ";": "semicolon", "'": "apostrophe", "[": "bracket_left",
    "]": "bracket_right", "\\": "backslash", "`": "grave_accent", "\t": "tab",
}
SHIFTED = {
    "_": "minus", "+": "equal", ":": "semicolon", '"': "apostrophe", "?": "slash",
    "<": "comma", ">": "dot", "!": "1", "@": "2", "#": "3", "$": "4", "%": "5",
    "^": "6", "&": "7", "*": "8", "(": "9", ")": "0", "{": "bracket_left",
    "}": "bracket_right", "|": "backslash", "~": "grave_accent",
}


def ppm_to_png(src, dst):
    with open(src, "rb") as f:
        data = f.read()
    # parse header: P6\n<w> <h>\n<max>\n
    parts = []
    i = 0
    while len(parts) < 4:
        while data[i:i + 1].isspace():
            i += 1
        if data[i:i + 1] == b"#":
            while data[i:i + 1] != b"\n":
                i += 1
            continue
        j = i
        while not data[j:j + 1].isspace():
            j += 1
        parts.append(data[i:j])
        i = j
    i += 1
    w, h = int(parts[1]), int(parts[2])
    px = data[i:i + w * h * 3]
    raw = b"".join(b"\x00" + px[y * w * 3:(y + 1) * w * 3] for y in range(h))

    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
    with open(dst, "wb") as f:
        f.write(png)


class Vm:
    def __init__(self, iso, out, mem, smp, nic, extra, keep_vars=False):
        self.out = out
        os.makedirs(out, exist_ok=True)
        self.serial = os.path.join(out, "serial.log")
        self.sock = os.path.join(out, "mon.sock")
        vars_fd = os.path.join(out, "vars.fd")
        if not (keep_vars and os.path.exists(vars_fd)):
            shutil.copy(os.path.join(OVMF, "OVMF_VARS_4M.fd"), vars_fd)
        for p in (self.serial, self.sock):
            if os.path.exists(p):
                os.remove(p)
        cmd = [
            "qemu-system-x86_64", "-machine", os.environ.get("AIOS_MACHINE", "q35"), "-cpu", "max", "-m", str(mem), "-smp", str(smp),
            "-drive", f"if=pflash,format=raw,readonly=on,file={OVMF}/OVMF_CODE_4M.fd",
            "-drive", f"if=pflash,format=raw,file={vars_fd}",
            *([] if iso is None else ["-drive", f"format=raw,file={iso[5:]},if=none,id=aiosdisk", "-device", "ide-hd,drive=aiosdisk,bus=ide.0,bootindex=0"] if iso.startswith("sata:") else ["-drive", f"format=raw,file={iso},if=virtio"] if iso.endswith(".img") else ["-cdrom", iso]), "-serial", f"file:{self.serial}", "-display", "none",
            "-vga", "std", "-monitor", f"unix:{self.sock},server,nowait", *([] if os.environ.get("AIOS_ALLOW_REBOOT") else ["-no-reboot"]),
        ]
        if nic:
            cmd += ["-netdev", "user,id=n0" + os.environ.get("AIOS_NETDEV_EXTRA", ""), "-device", f"{nic},netdev=n0"]
        cmd += extra
        self.proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        for _ in range(100):
            if os.path.exists(self.sock):
                break
            time.sleep(0.1)
        for _ in range(100):
            if self.proc.poll() is not None:
                sys.exit("qemu exited: " + self.proc.stdout.read().decode(errors="replace"))
            try:
                self.mon = socket.socket(socket.AF_UNIX)
                self.mon.connect(self.sock)
                break
            except OSError:
                time.sleep(0.1)
        self.mon.settimeout(2)
        self._drain()

    def _drain(self):
        time.sleep(0.05)
        self.mon.settimeout(0.15)
        try:
            while self.mon.recv(65536):
                pass
        except socket.timeout:
            pass
        finally:
            self.mon.settimeout(2)

    def hmp(self, line):
        self.mon.sendall((line + "\n").encode())
        self._drain()

    def log(self):
        try:
            with open(self.serial, "rb") as f:
                return f.read().decode("utf-8", "replace")
        except FileNotFoundError:
            return ""

    def wait_for(self, marker, timeout):
        t0 = time.time()
        while time.time() - t0 < timeout:
            s = self.log()
            if "AI-OS CRASH" in s:
                return "crash"
            if marker in s:
                return "ok"
            if self.proc.poll() is not None:
                return "exited"
            time.sleep(0.5)
        return "timeout"

    def type(self, text):
        for ch in text:
            if ch.isalpha() and ch.isupper():
                key = "shift-" + ch.lower()
            elif ch.isalnum():
                key = ch
            elif ch in KEYMAP:
                key = KEYMAP[ch]
            elif ch in SHIFTED:
                key = "shift-" + SHIFTED[ch]
            else:
                continue
            self.hmp(f"sendkey {key}")

    def shot(self, name):
        ppm = os.path.join(self.out, name + ".ppm")
        self.hmp(f"screendump {ppm}")
        time.sleep(0.5)
        png = os.path.join(self.out, name + ".png")
        ppm_to_png(ppm, png)
        os.remove(ppm)
        return png

    def quit(self):
        try:
            self.hmp("quit")
        except OSError:
            pass
        try:
            self.proc.wait(5)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--iso", default="build/aios.iso")
    ap.add_argument("--out", default="build/test")
    ap.add_argument("--mem", default=2048, type=int)
    ap.add_argument("--smp", default=4, type=int)
    ap.add_argument("--nic", default="e1000e")
    ap.add_argument("--timeout", default=180, type=int)
    ap.add_argument("--cmd", action="append", default=[], help="command to type (screenshot after each)")
    ap.add_argument("--wait", default=3.0, type=float, help="seconds to wait after each command")
    ap.add_argument("--qemu", action="append", default=[], help="extra qemu args")
    a = ap.parse_args()

    vm = Vm(a.iso, a.out, a.mem, a.smp, a.nic, a.qemu)
    t0 = time.time()
    r = vm.wait_for("AIOS-READY", a.timeout)
    print(f"boot: {r} after {time.time() - t0:.1f}s")
    rc = 0
    if r != "ok":
        rc = 1
    else:
        time.sleep(2)
        print("shot:", vm.shot("00-boot"))
        for i, c in enumerate(a.cmd, 1):
            vm.type(c + "\n")
            time.sleep(a.wait)
            if "AI-OS CRASH" in vm.log():
                rc = 1
                print("CRASH after command:", c)
            safe = "".join(ch if ch.isalnum() else "_" for ch in c)[:24]
            print("shot:", vm.shot(f"{i:02d}-{safe}"))
            if rc:
                break
    vm.quit()
    print("---- serial log (tail) ----")
    print("\n".join(vm.log().splitlines()[-40:]))
    sys.exit(rc)


if __name__ == "__main__":
    main()
