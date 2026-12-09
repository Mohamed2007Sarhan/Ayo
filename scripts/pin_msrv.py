#!/usr/bin/env python3
"""Dev helper: iteratively downgrade crates whose manifests need a newer Cargo than
the sandbox's 1.75 (edition2024 / MSRV). Not needed on a modern Rust toolchain."""
import json, re, subprocess, sys, urllib.request
MAX = (1, 75)
def idx(name):
    n = name.lower()
    p = f"{n[:1]}/{n}" if len(n)==1 else (f"{n[:2]}/{n}" if len(n)==2 else (f"3/{n[0]}/{n}" if len(n)==3 else f"{n[:2]}/{n[2:4]}/{n}"))
    return [json.loads(l) for l in urllib.request.urlopen(f"https://index.crates.io/{p}", timeout=20).read().decode().splitlines()]
def ver(s): return tuple(int(x) for x in re.findall(r"\d+", s.split("-")[0])[:3])
def ok_rv(rv):
    if not rv: return True
    return tuple(int(x) for x in rv.split(".")[:2]) <= MAX
for _ in range(60):
    out = subprocess.run(["cargo","check","--all-targets"],capture_output=True,text=True).stderr
    m = re.search(r"failed to download `([\w\-]+) v([\d.]+[^`]*)`", out) or \
        re.search(r"package `([\w\-]+) v([\d.]+)` cannot be built", out) or \
        re.search(r"registry/src/[^/]+/([\w\-]+?)-(\d+\.\d+\.\d+[^/]*)/Cargo\.toml", out)
    if not m:
        if "error" in out.lower(): print(out[-600:]); sys.exit(1)
        print("resolved OK"); sys.exit(0)
    name, cur = m.group(1), m.group(2)
    c = ver(cur)
    cands = [v for v in idx(name) if not v["yanked"] and ver(v["vers"]) < c and ok_rv(v.get("rust_version"))
             and "-" not in v["vers"] and (ver(v["vers"])[0] == c[0] if c[0] else ver(v["vers"])[:2] == c[:2])]
    if not cands: print("no candidate for", name, cur); sys.exit(1)
    best = max(cands, key=lambda v: ver(v["vers"]))["vers"]
    r = subprocess.run(["cargo","update","-p",f"{name}@{cur}","--precise",best],capture_output=True,text=True)
    print(f"{name} {cur} -> {best}", "" if r.returncode==0 else r.stderr[-200:])
