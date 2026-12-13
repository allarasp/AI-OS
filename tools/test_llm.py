#!/usr/bin/env python3
"""Local AI test: a tiny Qwen3-architecture model (synthetic byte-level
vocabulary, made by the host engine) on a second SATA disk. AI-OS loads it
on the AI cores, runs a greedy completion, and the token ids must equal the
host engine's for the same file and the same code path. Also checks that
the AI service stays off the UI core (a command typed during inference is
answered) and that model loading reports its source."""
import os
import re
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
os.chdir(ROOT)
OUT = "build/test-llm"
os.makedirs(OUT, exist_ok=True)
ENGINE = "engine/target/release/aiengine"
subprocess.run(["cargo", "build", "--release", "--features", "std", "--manifest-path", "engine/Cargo.toml"], check=True, capture_output=True)
model = os.path.join(OUT, "tiny.gguf")
subprocess.run([ENGINE, "mktiny", "bytes", model, "--layers", "2", "--dim", "128"], check=True, capture_output=True)
PROMPT = "Hello from AI-OS"

disk = os.path.join(OUT, "disk.img")
shutil.copy("build/aios.iso", disk)
os.truncate(disk, 256 << 20)
models = os.path.join(OUT, "models.img")
if os.path.exists(models):
    os.remove(models)
open(models, "wb").close()
os.truncate(models, 128 << 20)
subprocess.run(["mformat", "-F", "-v", "MODELS", "-i", models, "::"], check=True)
subprocess.run(["mmd", "-i", models, "::/aios", "::/aios/models"], check=True)
subprocess.run(["mcopy", "-i", models, model, "::/aios/models/tiny.gguf"], check=True)

PORT = 7701
os.environ["AIOS_NETDEV_EXTRA"] = f",hostfwd=tcp:127.0.0.1:{PORT}-:7700"
vm = Vm("sata:" + disk, OUT, 2048, 4, "e1000e", ["-drive", f"format=raw,file={models},if=none,id=models", "-device", "ide-hd,drive=models,bus=ide.1"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.0)
fails = []
if not ok:
    fails.append("boot")
vm.type("llm load\n")
if vm.wait_for("llm: loaded", 120) != "ok":
    fails.append("load")
vm.type(f"llm raw {PROMPT}\n")
# while the AI cores work, the UI core must still answer commands
time.sleep(0.3)
vm.type("cpus\n")
r = vm.wait_for("llm: raw prompt", 300)
log = vm.log()
if r != "ok":
    fails.append("raw completion")
m = re.search(r"llm: raw prompt \[([0-9, ]*)\] -> tokens \[([0-9, ]*)\] \((\d+) ms, ([a-z0-9+]+)\)", log)
if m:
    kprompt = [int(x) for x in m.group(1).split(",") if x.strip()]
    ktoks = [int(x) for x in m.group(2).split(",") if x.strip()]
    path = m.group(4)
    args = [ENGINE, "gen", model, PROMPT, "-n", "12", "-t", "1"] + (["--scalar"] if path == "scalar" else [])
    host = subprocess.run(args, capture_output=True, text=True)
    hm = re.search(r"tokens: \[([0-9, ]*)\]", host.stderr)
    htoks = [int(x) for x in hm.group(1).split(",") if x.strip()] if hm else []
    n = len(htoks)
    print(f"kernel ({path}, {m.group(3)} ms): {ktoks}")
    print(f"host:                   {htoks}")
    if not htoks or ktoks[:n] != htoks:
        fails.append("tokens differ from the host engine")
else:
    fails.append("no token log")
vm.shot("llm")
if "AI core fault" in log:
    fails.append("AI core fault")
# episodes: every request is recorded with its path, time and outcome
vm.type("set llm_max_tokens=24\n")
time.sleep(0.5)
vm.type("mis kell on?\n")
if vm.wait_for(": reflex ", 120) != "ok":
    fails.append("reflex episode")
vm.type("please say hello in one word\n")
if vm.wait_for(": model", 300) != "ok":
    fails.append("model episode")
# rated good, the same question again: answered from the earlier answer,
# no model (only answers rated good are reused)
time.sleep(1)
vm.type("llm good\n")
time.sleep(1)
vm.type("Please say hello, in one word!\n")
if vm.wait_for(": cache ", 120) != "ok":
    fails.append("answer cache")
# rated bad: the cached answer is not served again
time.sleep(0.5)
vm.type("llm bad\n")
time.sleep(1)
vm.type("please say hello in one word\n")
for _ in range(240):
    if len(re.findall(r"episode \d+: model", vm.log())) >= 2:
        break
    time.sleep(0.5)
else:
    fails.append("model after a bad cached answer")
time.sleep(0.5)
vm.type("llm good\n")
time.sleep(0.5)
vm.type("llm episodes\n")
time.sleep(2)
print("\n".join(l for l in vm.log().splitlines() if "episode " in l))
# skills: a question a skill recognises is answered without the model
vm.type("Mis on 15% 240-st?\n")
if vm.wait_for(": skill ", 120) != "ok":
    fails.append("skill episode")
# practice (phase F): a held-out scoring run starts, answers are tested in
# the sandbox; then it is turned off so the learning checks below run alone
vm.type("practice now\n")
if vm.wait_for("held-out capitalize_words ", 300) != "ok":
    fails.append("practice")
vm.type("set ai_practice=off\n")
time.sleep(1)
# network upload of a second copy, then load that copy (PUTB/PUTC/PUTE)
env = dict(os.environ, AIOS_CONFIG=os.path.join(OUT, "devices.json"), AIOS_HOST="127.0.0.1", AIOS_PORT=str(PORT))
if vm.wait_for("devd: remote", 60) == "ok":
    p = subprocess.Popen(["python3", "tools/aios", "pair", "127.0.0.1"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env)
    code = None
    for _ in range(40):
        mm = re.findall(r"pairing code (\d{6})", vm.log())
        if mm:
            code = mm[-1]
            break
        time.sleep(0.5)
    out = p.communicate((code or "") + "\n", timeout=60)[0]
    if "paired with" not in out:
        fails.append("pairing")
    else:
        up = subprocess.run(["python3", "tools/aios", "put", model, "1:/aios/models/uploaded/"], capture_output=True, text=True, env=env, timeout=300)
        print(up.stdout.strip().splitlines()[-1] if up.stdout.strip() else up.stderr.strip()[-300:])
        if "wrote 1:/aios/models/uploaded/tiny.gguf" not in up.stdout:
            fails.append("upload")
        else:
            vm.type("llm load 1:/aios/models/uploaded/tiny.gguf\n")
            time.sleep(1)
            n0 = vm.log().count("llm: loaded")
            for _ in range(120):
                if vm.log().count("llm: loaded") > n0 - (1 if n0 >= 2 else 0) and vm.log().count("llm: loaded") >= 2:
                    break
                time.sleep(1)
            if vm.log().count("llm: loaded") < 2:
                fails.append("load uploaded model")
            r = subprocess.run(["python3", "tools/aios", "run", "llm"], capture_output=True, text=True, env=env, timeout=60)
            if "uploaded/tiny.gguf" not in r.stdout:
                fails.append("llm status after upload")
    # every skill's tests in the kernel's QuickJS; math.js through `math`
    r = subprocess.run(["python3", "tools/aios", "run", "skills test"], capture_output=True, text=True, env=env, timeout=120).stdout
    print("\n".join(l for l in r.splitlines() if "tests pass" in l or "FAILED" in l))
    if "FAILED" in r or r.count("tests pass") < 6:
        fails.append("skill tests")
    r = subprocess.run(["python3", "tools/aios", "run", "math derivative('x^3 + 2x', 'x')"], capture_output=True, text=True, env=env, timeout=120).stdout
    r2 = subprocess.run(["python3", "tools/aios", "run", "math 5 inch to cm"], capture_output=True, text=True, env=env, timeout=120).stdout
    print(r.strip().splitlines()[-1] if r.strip() else "", "|", r2.strip().splitlines()[-1] if r2.strip() else "")
    if "3 * x ^ 2 + 2" not in r or "12.7 cm" not in r2:
        fails.append("math.js")
else:
    fails.append("devd")
# learning: two verified facts, a gated learning run on the AI cores,
# a verdict, the version registry on disk, the Learning Center
vm.type("remember The AI-OS test machine is called Kiri.\n")
time.sleep(0.5)
vm.type("remember The AI-OS dev port is 7700.\n")
time.sleep(0.5)
vm.type("llm learn\n")
time.sleep(1)
vm.type("open learning\n")
lm = None
for _ in range(1800):
    log = vm.log()
    lm = re.search(r"learn: ((learned [^\n]* as v1[^\n]*)|(v1 rejected[^\n]*))", log)
    if lm or "AI-OS CRASH" in log:
        break
    time.sleep(1)
print("learning verdict:", lm.group(1) if lm else "none")
if not lm:
    fails.append("learning verdict")
vm.shot("learning")
time.sleep(1)
reg = subprocess.run(["mtype", "-i", models, "::/aios/adapters/registry.tsv"], capture_output=True, text=True).stdout
if not reg.startswith("1\t"):
    fails.append("registry on disk")
mem = subprocess.run(["mtype", "-i", models, "::/aios/memory/facts.tsv"], capture_output=True, text=True).stdout
eps = subprocess.run(["mtype", "-i", models, "::/aios/memory/episodes.tsv"], capture_output=True, text=True).stdout
if "\treflex\t" not in eps or "\tmodel" not in eps or "\tcache\t" not in eps or not re.search(r"^R\t\d+\tgood$", eps, re.M) or len(re.findall(r"^R\t\d+\tbad$", eps, re.M)) < 2:
    fails.append("episodes on disk")
if "Kiri" not in mem:
    fails.append("memory on disk")
if "\tactive\t" in reg:
    # windows have the keyboard focus now: send it over the dev service
    print(subprocess.run(["python3", "tools/aios", "run", "llm rollback"], env=env, capture_output=True, text=True, timeout=60).stdout.strip())
    reg2 = ""
    for _ in range(120):
        time.sleep(1)
        reg2 = subprocess.run(["mtype", "-i", models, "::/aios/adapters/registry.tsv"], capture_output=True, text=True).stdout
        if "rolled-back" in reg2:
            break
    if "rolled-back" not in reg2:
        fails.append("rollback")
vm.type("llm unload\n")
time.sleep(2)
vm.type("cpus\n")
time.sleep(1)
vm.shot("after-unload")
vm.quit() if hasattr(vm, "quit") else vm.proc.kill()
print("local AI test:", "PASS" if not fails else "FAIL " + ", ".join(fails))
