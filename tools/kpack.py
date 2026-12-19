#!/usr/bin/env python3
"""Knowledge packages: check, build and measure (docs/KNOWLEDGE_PACKAGES.md).

  tools/kpack.py check DIR|ZIP          the same checks as the machine's import
  tools/kpack.py build DIR              check, then write build/kpacks/<id>-<version>.zip
  tools/kpack.py search DIR|ZIP "q"     the passages and the recipe a question gets
  tools/kpack.py recipes DIR|ZIP        which recipe each exam question gets
  tools/kpack.py exam DIR|ZIP [--label L] [--split dev|final] [--only KIND,...]
        ask the machine every exam question (tools/aios ask, a fresh
        conversation each) and grade the answers with the same grader as
        the machine; writes build/kpacks/exam-<label>.jsonl

The checks, search and grading are the engine's (`kpack` binary, built on
first use), so a package that passes here is accepted by the machine.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
ENGINE = os.path.join(ROOT, "engine")
KPACK = os.path.join(ENGINE, "target", "release", "kpack")
OUT = os.path.join(ROOT, "build", "kpacks")
AIOS = [sys.executable, os.path.join(ROOT, "tools", "aios")]


def kpack_bin():
    if not os.path.exists(KPACK) or any(os.path.getmtime(os.path.join(ENGINE, "src", f)) > os.path.getmtime(KPACK) for f in ("kpack.rs", "bin/kpack.rs", "json.rs")):
        subprocess.run(["cargo", "build", "--release", "--features", "std", "--bin", "kpack", "-q"], cwd=ENGINE, check=True)
    return KPACK


def as_dir(path):
    """A package folder for a folder or a ZIP (unpacked into a fresh temp dir)."""
    if os.path.isdir(path):
        return path, None
    tmp = tempfile.mkdtemp(prefix="kpack-")
    with zipfile.ZipFile(path) as z:
        for n in z.namelist():
            if n.startswith("/") or ".." in n.split("/"):
                sys.exit(f"{path}: unsafe path in the ZIP: {n}")
        z.extractall(tmp)
    return tmp, tmp


def run(args):
    return subprocess.run([kpack_bin()] + args).returncode


def build(d):
    if run(["check", d]) != 0:
        sys.exit("not built: fix the errors above")
    m = json.load(open(os.path.join(d, "manifest.json"), encoding="utf-8"))
    os.makedirs(OUT, exist_ok=True)
    out = os.path.join(OUT, f"{m['id']}-{m['version']}.zip")
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for base, dirs, files in os.walk(d):
            dirs[:] = sorted(x for x in dirs if not x.startswith(".") and x not in ("sources", "tools", "build"))
            for f in sorted(files):
                if f.startswith("."):
                    continue
                p = os.path.join(base, f)
                z.write(p, os.path.relpath(p, d).replace(os.sep, "/"))
    print(out, os.path.getsize(out), "bytes")
    return out


def aios(*args, timeout=120):
    r = subprocess.run(AIOS + list(args), capture_output=True, text=True, timeout=timeout)
    return r.stdout


def answer_of(out):
    body = []
    for l in out.splitlines():
        s = l.strip()
        if l.startswith("[»]") or s.startswith("[ai]") or s.startswith("[warn]") or s.startswith("[error]"):
            continue
        if "tokens at" in s or "answered by the" in s or "without the language model" in s or s.startswith("used ") or "instant (no model)" in s:
            continue
        body.append(s)
    return "\n".join(body).strip()


def exam(d, label, split, only):
    cases = [json.loads(l) for l in open(os.path.join(d, "exam.jsonl"), encoding="utf-8") if l.strip()]
    if split:
        cases = [c for c in cases if c.get("split", "final") == split]
    if only:
        cases = [c for c in cases if c.get("kind") in only]
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, f"exam-{label}.jsonl")
    saved = {"ai_practice": "on", "ai_skill_learn": "on"}
    for k in saved:
        aios("run", f"set {k}=off")
    rows = []
    try:
        for c in cases:
            aios("run", "llm reset")
            q = c["q"] + ("\n(Lõpeta reaga „Vastus: <lõplik vastus>”.)" if c.get("lang") == "et" else '\n(End with a line "Answer: <final answer>".)')
            t0 = time.time()
            ans = answer_of(aios("ask", q, timeout=900))
            rows.append({"case": c, "answer": ans, "wall_s": round(time.time() - t0, 1)})
            print(f"{c.get('kind',''):<10} {round(time.time() - t0):>4}s  {c['q'][:70]}", flush=True)
    finally:
        for k, v in saved.items():
            aios("run", f"set {k}={v}")
    g = subprocess.run([kpack_bin(), "grade"], input="".join(json.dumps({"case": r["case"], "answer": r["answer"]}, ensure_ascii=False) + "\n" for r in rows), capture_output=True, text=True, check=True).stdout.split()
    with open(path, "w", encoding="utf-8") as f:
        for r, ok in zip(rows, g):
            r["ok"] = ok == "1"
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    report(path)


def report(path):
    rows = [json.loads(l) for l in open(path, encoding="utf-8")]
    kinds = {}
    for r in rows:
        k = r["case"].get("kind", "")
        a = kinds.setdefault(k, [0, 0])
        a[0] += r["ok"]
        a[1] += 1
    for k, (ok, n) in sorted(kinds.items()):
        print(f"  {k:<10} {ok:>3}/{n}")
    for s in ("dev", "final"):
        sel = [r for r in rows if r["case"].get("split", "final") == s]
        if sel:
            print(f"  {s:<10} {sum(r['ok'] for r in sel):>3}/{len(sel)}")
    print(f"  {'all':<10} {sum(r['ok'] for r in rows):>3}/{len(rows)}   {sum(r['wall_s'] for r in rows) / max(len(rows), 1):.0f} s per question   {path}")


def main():
    a = sys.argv[1:]
    if not a:
        sys.exit(__doc__)
    cmd = a[0]
    if cmd == "report":
        return report(a[1])
    d, tmp = as_dir(a[1])
    try:
        if cmd == "check":
            sys.exit(run(["check", d]))
        elif cmd == "build":
            build(d)
        elif cmd == "search":
            run(["search", d, a[2]])
        elif cmd == "recipes":
            run(["recipes", d])
        elif cmd == "exam":
            opt = lambda k: a[a.index(k) + 1] if k in a else None
            exam(d, opt("--label") or "run", opt("--split"), (opt("--only") or "").split(",") if opt("--only") else None)
        else:
            sys.exit(__doc__)
    finally:
        if tmp:
            shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
