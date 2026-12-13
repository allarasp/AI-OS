#!/usr/bin/env python3
"""End-to-end benchmark of the Juhans on the real machine.

Every case of engine/data/juhans/bench/<id>.jsonl (and holdout.jsonl, whose
cases name their set) is asked through the full
chat path (`tools/aios ask`, a fresh conversation each), graded by its
`must` groups, and joined with the request's episode (tier, Juhan, tools,
time, package energy). Idle work (practice, skill learning) is turned off
for the run and restored afterwards.

  tools/juhan_bench.py [--only math,net] [--label NAME]

Writes build/juhan-bench/<label>.jsonl (one line per case) and prints a
table per Juhan: correct, answered without the model, seconds and Wh per
request, Wh per correct answer.
"""
import json
import os
import re
import subprocess
import sys
import time

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
BENCH = os.path.join(ROOT, "engine", "data", "juhans", "bench")
OUT = os.path.join(ROOT, "build", "juhan-bench")
AIOS = [sys.executable, os.path.join(ROOT, "tools", "aios")]


def aios(*args, timeout=120):
    r = subprocess.run(AIOS + list(args), capture_output=True, text=True, timeout=timeout)
    return r.stdout


def norm(t):
    t = t.lower().replace(" ", " ").replace(" ", " ").replace(" ", " ")
    # thousands separators between digits: "1 024" / "1,024" -> "1024"
    t = re.sub(r"(?<=\d)[ ,](?=\d{3}\b)", "", t)
    return t


def grade(case, answer):
    a = norm(answer)
    return all(any(norm(x) in a for x in g) for g in case["must"])


def answer_of(out):
    lines = [l for l in out.splitlines() if not l.startswith("[»]")]
    body = []
    for l in lines:
        s = l.strip()
        if s.startswith("[ai]") or s.startswith("[warn]") or s.startswith("[error]"):
            continue
        # the footer: tools, tokens, the skill that answered
        if re.search(r"tokens at|answered by the skill|without the language model|^used ", s):
            continue
        body.append(s)
    return "\n".join(body).strip()


def episodes():
    path = os.path.join(OUT, "episodes.tsv")
    aios("get", "/aios/memory/episodes.tsv", path, timeout=300)
    eps = []
    for l in open(path, encoding="utf-8", errors="replace"):
        f = l.rstrip("\n").split("\t")
        if f[0] == "E" and len(f) >= 15:
            eps.append({"tier": f[3], "juhan": f[4], "tools": f[6], "tok_in": int(f[8] or 0), "tok_out": int(f[9] or 0), "ms": int(f[10] or 0), "mj": None if f[11] == "-" else int(f[11]), "outcome": f[12], "q": f[13]})
    return eps


def main():
    a = sys.argv[1:]
    only = a[a.index("--only") + 1].split(",") if "--only" in a else None
    label = a[a.index("--label") + 1] if "--label" in a else time.strftime("%Y%m%d-%H%M")
    os.makedirs(OUT, exist_ok=True)
    info = aios("info")
    build = re.search(r"build=(\S+)", info).group(1)
    # idle work off for the run (both are on by default; turned on after)
    saved = {"ai_practice": "on", "ai_skill_learn": "on"}
    for k in saved:
        aios("run", f"set {k}=off")
    results = []
    try:
        for f in sorted(os.listdir(BENCH)):
            j = f[:-6]
            if only and j not in only:
                continue
            for line in open(os.path.join(BENCH, f), encoding="utf-8"):
                case = json.loads(line)
                # holdout.jsonl: questions written after the engines, kept
                # out of their development; its "off" cases are outside
                # every engine and must reach the model
                set_ = f"holdout-{case['set']}" if j == "holdout" else j
                aios("run", "llm reset")
                t0 = time.time()
                out = aios("ask", case["q"], timeout=700)
                ans = answer_of(out)
                ok = grade(case, ans)
                r = {"set": set_, "q": case["q"], "ok": ok, "off": not case["must"], "wall_s": round(time.time() - t0, 1), "answer": ans[:600]}
                results.append(r)
                print(f"{set_:8} {'ok' if ok else '--'} {r['wall_s']:6.1f}s  {case['q'][:70]}", flush=True)
    finally:
        for k, v in saved.items():
            aios("run", f"set {k}={v}")
    # join with the episodes (the newest one for each question)
    eps = episodes()
    for r in results:
        e = next((e for e in reversed(eps) if e["q"].strip() == r["q"].strip()[:300].strip()), None)
        if e:
            r.update({k: e[k] for k in ("tier", "juhan", "tools", "tok_in", "tok_out", "ms", "mj")})
        if r.get("off"):
            r["ok"] = r.get("tier") != "engine"
    path = os.path.join(OUT, f"{label}.jsonl")
    with open(path, "w", encoding="utf-8") as fo:
        fo.write(json.dumps({"build": build, "label": label}) + "\n")
        for r in results:
            fo.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(f"\nbuild {build}, {path}")
    print(f"{'set':13} {'correct':>8} {'no model':>9} {'s/req':>7} {'Wh/req':>8} {'Wh/correct':>11}")
    tot = []
    for j in sorted(set(r["set"] for r in results)) + ["all"]:
        rs = [r for r in results if j == "all" or r["set"] == j]
        n = len(rs)
        ok = sum(r["ok"] for r in rs)
        nomodel = sum(1 for r in rs if r.get("tier") in ("skill", "reflex", "cache", "engine"))
        s = sum(r.get("ms", 0) for r in rs) / 1000 / max(n, 1)
        wh = sum((r.get("mj") or 0) for r in rs) / 3.6e6
        print(f"{j:13} {ok:>3}/{n:<4} {nomodel:>6}/{n:<3} {s:7.1f} {wh / max(n, 1):8.4f} {wh / max(ok, 1):11.4f}")


if __name__ == "__main__":
    main()
