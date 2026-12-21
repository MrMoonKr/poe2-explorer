"""Take game files and data tables out of the install into .cache, and read what they say.

    python tools/extract.py files Metadata/Monsters/Skeletons Metadata/Characters/Character.ao
    python tools/extract.py tables ItemStances WieldableClasses
    python tools/extract.py sockets bow quiver crossbow

files    writes each path (a file or a folder) under .cache/extract/, lower-cased as the
         export writes it; text files the game keeps in UTF-16 (.ao, .aoc, .ot, ...) are
         rewritten as UTF-8 so they can be searched.
tables   writes each table as JSON under .cache/tables/.
sockets  counts, for each word, the sockets the .ao files under .cache/extract/ hang an
         object whose file name holds the word from (attached_object = "<socket> <file>"),
         the way the game's own archers showed that a bow is held at L_Weapon.

The work is done by the explorer's own command line (target/release/ggpk-explorer.exe,
built with `cargo build --release`), reading the install the settings name.
"""

import argparse
import collections
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CACHE = os.path.join(ROOT, ".cache")
EXTRACT = os.path.join(CACHE, "extract")
TABLES = os.path.join(CACHE, "tables")
EXPLORER = os.path.join(ROOT, "target", "release", "ggpk-explorer.exe" if os.name == "nt" else "ggpk-explorer")
TEXT = (".ao", ".aoc", ".ot", ".otc", ".atl", ".act", ".epk", ".pet", ".trl", ".mat", ".fxgraph", ".hlsl", ".ffx", ".amd")


def explorer(args):
    if not os.path.exists(EXPLORER):
        sys.exit(f"{EXPLORER} is missing: run `cargo build --release` first")
    env = dict(os.environ)
    env.setdefault("OOZ_PATH", os.path.join(ROOT, "ooz"))
    done = subprocess.run([EXPLORER, *args], cwd=ROOT, env=env, capture_output=True, text=True, errors="replace")
    last = [line for line in done.stdout.splitlines() if line.strip()][-1:] or done.stderr.splitlines()[-1:]
    print("\n".join(last))
    if done.returncode != 0:
        sys.exit(done.returncode)


def as_utf8(path):
    """Rewrites a UTF-16 text file as UTF-8, leaving any other file as it is."""
    with open(path, "rb") as f:
        data = f.read()
    if data[:2] in (b"\xff\xfe", b"\xfe\xff"):
        text = data.decode("utf-16")
    elif len(data) >= 8 and data[1:8:2] == b"\0\0\0\0" and data[0:8:2].isascii():
        # UTF-16 little-endian with no byte order mark, as .mat files are written.
        text = data.decode("utf-16-le")
    else:
        return
    with open(path, "w", encoding="utf-8", newline="") as f:
        f.write(text)


def files(paths):
    os.makedirs(EXTRACT, exist_ok=True)
    for path in paths:
        explorer(["export", path, "-o", EXTRACT])
    for folder, _, names in os.walk(EXTRACT):
        for name in names:
            if name.lower().endswith(TEXT):
                as_utf8(os.path.join(folder, name))


def tables(names):
    os.makedirs(TABLES, exist_ok=True)
    explorer(["export-tables", "-o", TABLES, "--only", ",".join(names)])


ATTACHED = re.compile(r'attached_object\s*=\s*"(\S+)\s+(\S+)', re.I)


def sockets(words):
    found = []
    for folder, _, names in os.walk(EXTRACT):
        for name in names:
            if name.lower().endswith(".ao"):
                with open(os.path.join(folder, name), encoding="utf-8", errors="replace") as f:
                    found.extend(ATTACHED.findall(f.read()))
    print(f"{len(found)} attached objects under {EXTRACT}")
    for word in words:
        counts = collections.Counter(at for at, file in found if word.lower() in os.path.basename(file).lower())
        print(f"{word}: " + (", ".join(f"{at} {n}" for at, n in counts.most_common(6)) or "none"))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("files", help="game files or folders into .cache/extract").add_argument("paths", nargs="+")
    sub.add_parser("tables", help="data tables into .cache/tables").add_argument("names", nargs="+")
    sub.add_parser("sockets", help="where the extracted .ao files hang objects named by each word").add_argument("words", nargs="+")
    args = parser.parse_args()
    {"files": lambda: files(args.paths), "tables": lambda: tables(args.names), "sockets": lambda: sockets(args.words)}[args.command]()


if __name__ == "__main__":
    main()
