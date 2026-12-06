#!/usr/bin/env python3
"""Sound test: boot with an emulated Intel HD Audio controller and codec
whose output QEMU records into a WAV file, run 'sound test', and check that
the recording holds the chime's four notes (C5 E5 G5 C6) in order."""
import os
import struct
import sys
import time
import wave

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-sound"
os.makedirs(OUT, exist_ok=True)
wav = os.path.abspath(os.path.join(OUT, "out.wav"))
if os.path.exists(wav):
    os.remove(wav)
vm = Vm("build/aios.iso", OUT, 2048, 4, None, ["-audiodev", f"wav,id=snd0,path={wav}", "-device", "intel-hda", "-device", "hda-output,audiodev=snd0"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
vm.type("sound\n")
time.sleep(1)
vm.type("sound test\n")
time.sleep(5)
print("shot:", vm.shot("01-sound"))
log = vm.log()
vm.quit()

problems = []
if "hda: codec" not in log:
    problems.append("no codec found")
if "self-test FAILED" in log:
    problems.append("hda self-test failed")
notes = []
try:
    w = wave.open(wav)
    rate, ch, sw, n = w.getframerate(), w.getnchannels(), w.getsampwidth(), w.getnframes()
    raw = w.readframes(n)
    print(f"recording: {n / rate:.2f} s, {rate} Hz, {ch} ch, {8 * sw} bit")
    if sw != 2:
        problems.append(f"unexpected sample width {sw}")
    else:
        left = struct.unpack(f"<{n * ch}h", raw)[::ch]
        win = rate // 20  # 50 ms windows
        for i in range(0, len(left) - win, win):
            seg = left[i:i + win]
            rms = (sum(x * x for x in seg) / win) ** 0.5
            if rms < 1000:
                continue
            zc = sum(1 for a, b in zip(seg, seg[1:]) if (a < 0) != (b < 0))
            f = zc * rate / (2 * win)
            name = min((abs(f - t), nm) for t, nm in ((523, "C5"), (659, "E5"), (784, "G5"), (1046, "C6")))
            if name[0] < 40 and (not notes or notes[-1] != name[1]):
                notes.append(name[1])
except (OSError, EOFError, wave.Error) as e:
    problems.append(f"no recording: {e}")
print("notes heard:", notes)
if notes != ["C5", "E5", "G5", "C6"]:
    problems.append("the chime's notes are missing or out of order")
print("problems:", problems)
print("sound test:", "PASS" if ok and not problems else "FAIL")
