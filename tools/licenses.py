#!/usr/bin/env python3
"""THIRD_PARTY_LICENSES.md の「Rust のライブラリ」の章を作り直す。

使い方: python3 tools/licenses.py          （Cargo.lock を変えたときに動かす。ビルドもダウンロードもしない）
        python3 tools/licenses.py --check  （書き換えずに、いまの Cargo.lock と合っているかだけ確かめる）

- 対象は、アドオンに入る描画プログラム（bin/hanga）が macOS (Apple Silicon) で使う crate。ビルドのときだけ動く crate
  （手続きマクロとその部品）は、配る物に入らないので載せない
- いくつかのライセンスから選べる crate は、MIT → BSD-3-Clause の順に選ぶ
- 著作権表示とライセンス文は ~/.cargo/registry にある各 crate のファイルから、標準ライブラリの分は rustc に付いている
  COPYRIGHT-library.html から写す。同じ文はまとめ、著作権表示だけを crate ごとに並べる
- 目印（MARK）より前は手で書く所で、そのまま残す
"""
import glob
import html
import json
import os
import re
import subprocess
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
OUT = os.path.join(ROOT, "THIRD_PARTY_LICENSES.md")
MARK = "<!-- ここから下は tools/licenses.py が作る。手で直さない -->"
TARGET = "aarch64-apple-darwin"
# 標準ライブラリが使う crate のうち、macOS の実行ファイルに入りうるもの
STD_DEPS = ("cfg-if", "gimli", "hashbrown", "libc", "memchr", "rustc-demangle")
# 標準ライブラリが使うが、rustc に付いている一覧には載っていないもの（crates.io にある同じ crate の表記から）
STD_EXTRA = "addr2line（Copyright (c) 2016-2018 The gimli Developers）・object（Copyright (c) 2015 The Gimli Developers）"


def run(*cmd):
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def crates():
    """配る物に入る crate の一覧（cargo metadata の package）"""
    m = json.loads(run("cargo", "metadata", "--format-version", "1", "--offline", "--locked", "--filter-platform", TARGET))
    pkg = {p["id"]: p for p in m["packages"]}
    node = {n["id"]: n for n in m["resolve"]["nodes"]}
    stack = [i for i in m["workspace_members"] if pkg[i]["name"] == "hanga"]
    seen = set()
    while stack:
        i = stack.pop()
        if i in seen or any("proc-macro" in t["kind"] for t in pkg[i]["targets"]):
            continue
        seen.add(i)
        stack += [d["pkg"] for d in node[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    own = set(m["workspace_members"])
    return sorted((pkg[i] for i in seen - own), key=lambda p: (p["name"], p["version"]))


def choose(spdx):
    """選べるときは 1 つに決める。AND のものはそのまま"""
    ids = [s.strip(" ()") for s in re.split(r"\bOR\b|/", spdx)]
    for want in ("MIT", "BSD-3-Clause"):
        if want in ids:
            return want
    return spdx


def license_files(p, lic):
    d = os.path.dirname(p["manifest_path"])
    files = sorted(f for f in glob.glob(d + "/*") if os.path.isfile(f) and re.search("LICEN[SC]E|COPYING|NOTICE", os.path.basename(f).upper()))
    if lic == "MIT":
        mit = [f for f in files if "MIT" in os.path.basename(f).upper()]
        files = mit or files
    elif lic == "BSD-3-Clause":
        files = [f for f in files if "APACHE" not in os.path.basename(f).upper()]
    return [open(f, encoding="utf-8").read() for f in files]


def split(text):
    """ライセンス文を、著作権表示の行と残りの本文に分ける"""
    notice, body = [], []
    for line in text.replace("\r\n", "\n").split("\n"):
        s = line.strip()
        if re.match(r"(Copyright\b|\(C\) |©)", s) and "notice" not in s:
            notice.append(s)
        else:
            body.append(line.rstrip())
    b = "\n".join(body).strip("\n")
    b = re.sub(r"^\s*#*\s*(The )?(MIT License|BSD 3-Clause License)( \(MIT\))?\s*\n", "", b).strip("\n")
    return notice, re.sub(r"\n{3,}", "\n\n", b)


def std_deps():
    doc = os.path.join(run("rustc", "--print", "sysroot").strip(), "share/doc/rust/COPYRIGHT-library.html")
    t = open(doc, encoding="utf-8").read()
    out = []
    for part in t.split("<h3>")[1:]:
        m = re.match(r"\W*([\w-]+?)-(\d[\w.+-]*)</h3>", part)
        if not m or m[1] not in STD_DEPS:
            continue
        spdx = html.unescape(re.search(r"<b>License:</b>\s*(.*?)</p>", part, re.S)[1]).strip()
        authors = html.unescape(re.search(r"<b>Authors:</b>\s*(.*?)</p>", part, re.S)[1]).strip()
        texts = {html.unescape(n): html.unescape(x) for n, x in re.findall(r"<summary><code>(.*?)</code></summary>\s*<pre>(.*?)</pre>", part, re.S)}
        mit = [x for n, x in texts.items() if "MIT" in n.upper()]
        out.append((m[1], m[2], spdx, choose(spdx), authors, mit or list(texts.values())))
    return out


def people(authors):
    """authors の欄からメールアドレスを除いた名前"""
    return re.sub(r"\s*<[^>]*>", "", authors).strip()


def author(p):
    """著作権者の名前がライセンス文にないときに書くもの（作者の欄。空なら置いてある場所）"""
    return ", ".join(p["authors"]) or p["repository"] or f"https://crates.io/crates/{p['name']}"


def build():
    rows, groups = [], {}

    def add(name, version, spdx, lic, authors, texts, std=False):
        rows.append((name, version, spdx, lic, std))
        label = f"{name} {version}" + ("（標準ライブラリの中）" if std else "")
        if not texts:
            groups.setdefault((lic, None), []).append((label, [people(authors)], False))
        for t in texts:
            notice, body = split(t)
            key = (lic, re.sub(r"\W+", " ", body).strip().lower())
            groups.setdefault(key, []).append((label, notice or [people(authors)], bool(notice)))
            bodies.setdefault(key, body)

    bodies = {}
    for p in crates():
        lic = choose(p["license"])
        add(p["name"], p["version"], p["license"], lic, author(p), license_files(p, lic))
    for d in std_deps():
        add(*d, std=True)

    o = [MARK, "", "## 1. Rust のライブラリ", ""]
    o += ["アドオンの `bin/hanga` に入るものです。「選んだもの」は、いくつかのライセンスから選べるときに Hanga が使う方です。", ""]
    o += ["| ライブラリ | 版 | ライセンス | 選んだもの |", "|---|---|---|---|"]
    o += [f"| {n} | {v} | {s} | {c} |" for n, v, s, c, std in rows if not std]
    ver = run("rustc", "--version").split()[1]
    o += ["", f"**Rust の標準ライブラリ**（{ver}）: Apache-2.0 OR MIT（MIT を選ぶ）。Copyright (c) The Rust Project Developers"
          "（https://thanks.rust-lang.org ）。文字の表（`library/core/src/unicode`）は Unicode-3.0、Copyright © 1991-2024 Unicode, Inc.。"
          "下の crate も含みます（使われずに消えるものもあります）。このほか、" + STD_EXTRA + "を使います。どちらも Apache-2.0 OR MIT です"
          "（MIT を選ぶ）。", ""]
    o += ["| ライブラリ | 版 | ライセンス | 選んだもの |", "|---|---|---|---|"]
    o += [f"| {n} | {v} | {s} | {c} |" for n, v, s, c, std in rows if std]
    o += ["", "## 2. Rust のライブラリの著作権表示とライセンス文", "",
          "同じ文はまとめています。「（作者）」は、ライセンス文の中に著作権者の名前がないので、crate の作者の欄を写したものです。", ""]
    order = sorted(groups, key=lambda k: (k[0] != "MIT", k[0], -len(groups[k])))
    count = {}
    for key in order:
        lic = key[0]
        count[lic] = count.get(lic, 0) + 1
        o += [f"### {lic}（{count[lic]}）", ""]
        for label, notice, found in groups[key]:
            o.append(f"- **{label}**: " + " / ".join(notice) + ("" if found else "（作者）"))
        if key[1] is None:
            sys.exit("ライセンス文のファイルがない crate があります: " + ", ".join(g[0] for g in groups[key]))
        else:
            o += ["", "```text", bodies[key], "```", ""]
    uni = os.path.join(run("rustc", "--print", "sysroot").strip(), "share/doc/rust/licenses/Unicode-3.0.txt")
    o += ["### Unicode-3.0（標準ライブラリの文字の表）", "", "```text", open(uni, encoding="utf-8").read().strip("\n"), "```", ""]
    return "\n".join(o)


def main():
    old = open(OUT, encoding="utf-8").read()
    head = old.split(MARK)[0]
    new = head + build()
    if "--check" in sys.argv:
        if new != old:
            sys.exit("THIRD_PARTY_LICENSES.md が Cargo.lock と合っていません。python3 tools/licenses.py で作り直してください")
        print("THIRD_PARTY_LICENSES.md は合っています")
        return
    open(OUT, "w", encoding="utf-8").write(new)


if __name__ == "__main__":
    main()
