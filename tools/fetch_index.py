"""Download a patch's bundle index from the CDN and list every asset with its download link as JSON.

    python tools/fetch_index.py                          # live PoE 2 patch, global CDN
    python tools/fetch_index.py --region kakao
    python tools/fetch_index.py --poe1 --version 3.30.0.9.2
    python tools/fetch_index.py --shader-cache --compact

Writes under .cache/cdn/<game>/<version>/:
    Bundles2/_.index.bin   the index as the CDN serves it (reused on the next run; --force fetches again)
    index.json             what the other two hold, and how a URL is put together
    bundles.json           the bundles: name and size of each
    assets.json            the assets: which bundle each sits in, and where in it

An asset is a slice of a bundle: download the bundle, decompress it (tools/ooz.py),
then take the asset's "size" bytes at its "offset". The bundle's URL is

    "{prefix}{name}.bundle.bin"     ("url_template"; "url_regex" reads one back)

where name is the bundle whose "id" is the asset's "bundle".

index.json:
    {"game", "version", "region", "web_root",
     "bundle_count", "asset_count",
     "index_file_count", "shader_cache_left_out",       # the whole index, and what --shader-cache would add
     "files": [{"name", "list", "count", "bytes"}],     # bundles.json and assets.json
     "prefix",                                          # web_root + "Bundles2/"
     "url_template", "url_regex",
     "url_examples": [{"path", "bundle", "name", "url", "offset", "size"}]}   # three, spelled out

bundles.json:
    {"game", "version", "region", "web_root", "bundle_count",
     "bundles": [{"id", "name", "size", "asset_count"}]}   # size: decompressed bytes

assets.json:
    {"game", "version", "region", "web_root", "asset_count",
     "assets": [{"path", "bundle", "offset", "size"}]}      # offset/size: within the decompressed bundle

A port of src/bundles/index.rs. Needs libooz.dll: python tools/ooz.py --build
"""

from __future__ import annotations

import argparse
import json
import os
import re
import struct
import sys
import time
import urllib.request
from pathlib import Path

import fetch_version
import ooz

ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / ".cache" / "cdn"
INDEX_NAME = "_.index.bin"
BUNDLE_SUFFIX = ".bundle.bin"  # the index names bundles without it; the CDN serves them with it

MURMUR_ROOT = 0xF42A94E69CFF42FE  # first directory's hash when paths hash with MurmurHash64A
FNV_ROOT = 0x07E47507B4A92E53     # ... and with FNV-1a (GGPKs before 3.21.2)
MASK = 0xFFFFFFFFFFFFFFFF


# --- hashes -----------------------------------------------------------------

def murmur64a(key: bytes, seed: int = 0x1337B33F) -> int:
    m, r = 0xC6A4A7935BD1E995, 47
    n = len(key)
    h = (seed ^ (n * m)) & MASK
    blocks = n // 8
    for (k,) in struct.iter_unpack("<Q", key[:blocks * 8]):
        k = (k * m) & MASK
        k ^= k >> r
        k = (k * m) & MASK
        h ^= k
        h = (h * m) & MASK
    tail = key[blocks * 8:]
    if tail:
        h ^= int.from_bytes(tail, "little")
        h = (h * m) & MASK
    h ^= h >> r
    h = (h * m) & MASK
    h ^= h >> r
    return h


def fnv1a64(key: bytes) -> int:
    h = 0xCBF29CE484222325
    for b in key:
        h = ((h ^ b) * 0x100000001B3) & MASK
    return h


# --- index ------------------------------------------------------------------

class Reader:
    def __init__(self, data: bytes, pos: int = 0):
        self.data, self.pos = data, pos

    def take(self, fmt: str):
        values = struct.unpack_from(fmt, self.data, self.pos)
        self.pos += struct.calcsize(fmt)
        return values


def parse_index(data: bytes) -> tuple[list[dict], dict[int, dict]]:
    """(bundles, files by path hash) from a decompressed _.index.bin."""
    rd = Reader(data)
    bundles = []
    (count,) = rd.take("<i")
    for _ in range(count):
        (length,) = rd.take("<i")
        name = data[rd.pos:rd.pos + length].decode("utf-8", errors="replace")
        rd.pos += length
        (size,) = rd.take("<I")
        bundles.append({"name": name, "uncompressed_size": size})

    files = {}
    (count,) = rd.take("<i")
    for path_hash, bundle, offset, size in struct.iter_unpack("<QIII", data[rd.pos:rd.pos + count * 20]):
        files[path_hash] = {"bundle": bundle, "offset": offset, "size": size, "path": ""}
    rd.pos += count * 20

    (count,) = rd.take("<i")
    directories = list(struct.iter_unpack("<QIII", data[rd.pos:rd.pos + count * 20]))
    rd.pos += count * 20

    # What follows is another bundle: the path table every file's name is rebuilt from.
    path_rep, _ = ooz.decompress_bundle_at(memoryview(data)[rd.pos:])
    root = directories[0][0] if directories else None
    name_paths(directories, path_rep, files, root)
    return bundles, files


def name_paths(directories, path_rep: bytes, files: dict[int, dict], root: int | None) -> None:
    if root == MURMUR_ROOT:
        hashers = [murmur64a]
    elif root == FNV_ROOT:
        hashers = [fnv1a64]
    else:
        hashers = [murmur64a, fnv1a64]

    for _hash, offset, size, _recursive in directories:
        chunk = path_rep[offset:offset + size]
        pos, base, bases = 0, False, []
        while pos + 4 <= len(chunk):
            (val,) = struct.unpack_from("<I", chunk, pos)
            pos += 4
            if val == 0:
                base = not base
                if base:
                    bases = []
                continue
            end = chunk.find(b"\0", pos)
            if end < 0:
                break
            text = chunk[pos:end]
            pos = end + 1
            idx = val - 1
            full = bases[idx] + text if idx < len(bases) else text
            if base:
                bases.append(full)
                continue
            for hasher in hashers:
                f = files.get(hasher(full)) or files.get(hasher(full.lower()))
                if f is not None:
                    f["path"] = full.decode("utf-8", errors="replace")
                    break


# --- download ---------------------------------------------------------------

def download(url: str, dest: Path) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_name(f"{dest.name}.tmp.{os.getpid()}")
    print(f"[CDN] {url}", file=sys.stderr)
    with urllib.request.urlopen(url, timeout=60) as resp, open(tmp, "wb") as out:
        total = int(resp.headers.get("Content-Length") or 0)
        done, last = 0, 0.0
        while chunk := resp.read(1 << 20):
            out.write(chunk)
            done += len(chunk)
            now = time.monotonic()
            if now - last > 0.5:
                last = now
                pct = f" {done * 100 // total}%" if total else ""
                print(f"\r  {done / 1e6:.1f} MB{pct}", end="", file=sys.stderr)
    print(f"\r  {done / 1e6:.1f} MB done", file=sys.stderr)
    os.replace(tmp, dest)  # atomic, so an interrupted download never looks complete


def url_examples(rows: list[dict], bundle_names: list[str], prefix: str, count: int = 3) -> list[dict]:
    """A few files of different kinds with their bundle's URL spelled out, to show how url_template reads."""
    picked: list[dict] = []
    for suffix in (".dds", ".datc64", ".ot", ""):
        row = next((r for r in rows if r["path"] and r["path"].endswith(suffix) and r not in picked
                    and r["bundle"] < len(bundle_names)), None)
        if row:
            picked.append(row)
        if len(picked) == count:
            break
    return [{"path": r["path"], "bundle": r["bundle"], "name": bundle_names[r["bundle"]],
             "url": f"{prefix}{bundle_names[r['bundle']]}{BUNDLE_SUFFIX}", "offset": r["offset"], "size": r["size"]}
            for r in picked]


def write_pretty(doc: dict, fp) -> None:
    """Indented, with each bundle and file on a line of its own: a million entries stay readable and greppable."""
    def one(value) -> str:
        return json.dumps(value, ensure_ascii=False, separators=(", ", ": "))

    fp.write("{\n")
    keys = list(doc)
    for n, key in enumerate(keys):
        value = doc[key]
        comma = "," if n < len(keys) - 1 else ""
        if isinstance(value, list):
            fp.write(f"  {one(key)}: [\n")
            for i, item in enumerate(value):
                fp.write(f"    {one(item)}{',' if i < len(value) - 1 else ''}\n")
            fp.write(f"  ]{comma}\n")
        else:
            fp.write(f"  {one(key)}: {one(value)}{comma}\n")
    fp.write("}\n")


def main() -> int:
    ap = argparse.ArgumentParser(description="Download a patch's bundle index and write bundles.json and assets.json.")
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--poe1", action="store_const", dest="game", const="poe1", help="Path of Exile 1")
    g.add_argument("--poe2", action="store_const", dest="game", const="poe2", help="Path of Exile 2 (default)")
    ap.add_argument("--version", help="patch version (default: the live one, asked of the patch server)")
    ap.add_argument("--region", choices=fetch_version.REGIONS, default="global",
                    help="CDN to download from and link to (default: global; auto = the one the patch server names)")
    ap.add_argument("--shader-cache", action="store_true", help="keep shadercache*/ entries (about two thirds of PoE 2's index)")
    ap.add_argument("--compact", action="store_true", help="write the JSON on one line (default: pretty, one entry per line)")
    ap.add_argument("--force", action="store_true", help="download the index again even if it is cached")
    ap.add_argument("-o", "--out-dir", type=Path, help="where to write bundles.json and assets.json (default: .cache/cdn/<game>/<version>)")
    args = ap.parse_args()
    game = args.game or "poe2"

    if args.version:
        patch = fetch_version.LivePatch(args.version, fetch_version.CDN_ROOTS[game]["global"].format(v=args.version))
    else:
        patch = fetch_version.live(game)
    web_root = fetch_version.web_root_for(game, args.region, patch)
    region = fetch_version.region_of(game, web_root)
    print(f"{fetch_version.LABELS[game]} {patch.version} [{region}] {web_root}", file=sys.stderr)

    folder = CACHE / game / patch.version
    raw_path = folder / "Bundles2" / INDEX_NAME
    if args.force or not raw_path.exists():
        download(web_root + "Bundles2/" + INDEX_NAME, raw_path)
    else:
        print(f"[cache] {raw_path}", file=sys.stderr)

    started = time.monotonic()
    index = ooz.decompress_bundle(raw_path.read_bytes())
    bundles, files = parse_index(index)
    named = sum(1 for f in files.values() if f["path"])
    print(f"parsed {len(bundles)} bundles, {len(files)} files ({named} named) in {time.monotonic() - started:.1f}s",
          file=sys.stderr)

    prefix = web_root + "Bundles2/"
    bundle_names = [b["name"] for b in bundles]
    rows = []
    dropped = 0
    for f in files.values():
        if not args.shader_cache and f["path"][:11].lower() == "shadercache":
            dropped += 1
            continue
        rows.append({"path": f["path"], "bundle": f["bundle"], "offset": f["offset"], "size": f["size"]})
    rows.sort(key=lambda r: r["path"])
    if dropped:
        print(f"left out {dropped} shader-cache entries (--shader-cache keeps them)", file=sys.stderr)

    asset_counts = [0] * len(bundles)
    for r in rows:
        if r["bundle"] < len(asset_counts):
            asset_counts[r["bundle"]] += 1

    out_dir = args.out_dir or folder
    head = {"game": game, "version": patch.version, "region": region, "web_root": web_root}
    bundles_doc = {**head, "bundle_count": len(bundles),
                   "bundles": [{"id": i, "name": b["name"], "size": b["uncompressed_size"], "asset_count": asset_counts[i]}
                               for i, b in enumerate(bundles)]}
    assets_doc = {**head, "asset_count": len(rows), "assets": rows}
    written = {}
    for name, doc in (("bundles.json", bundles_doc), ("assets.json", assets_doc)):
        path = write_json(out_dir / name, doc, args.compact)
        written[name] = path.stat().st_size
        print(f"wrote {path} ({written[name] / 1e6:.1f} MB)", file=sys.stderr)

    index_doc = {**head,
                 "bundle_count": len(bundles),
                 "asset_count": len(rows),
                 "index_file_count": len(files),
                 "shader_cache_left_out": dropped,
                 "files": [{"name": "bundles.json", "list": "bundles", "count": len(bundles), "bytes": written["bundles.json"]},
                           {"name": "assets.json", "list": "assets", "count": len(rows), "bytes": written["assets.json"]}],
                 "prefix": prefix,
                 "url_template": "{prefix}{name}" + BUNDLE_SUFFIX,
                 "url_regex": "^" + re.escape(prefix) + r"(?P<name>.+)" + re.escape(BUNDLE_SUFFIX) + "$",
                 "url_examples": url_examples(rows, bundle_names, prefix)}
    path = out_dir / "index.json"
    out_dir.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f"{path.name}.tmp.{os.getpid()}")
    with open(tmp, "w", encoding="utf-8", newline="\n") as fp:
        json.dump(index_doc, fp, ensure_ascii=False, indent=None if args.compact else 2)
        fp.write("\n")
    os.replace(tmp, path)
    print(f"wrote {path}", file=sys.stderr)
    print(path)
    return 0


def write_json(path: Path, doc: dict, compact: bool) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f"{path.name}.tmp.{os.getpid()}")
    with open(tmp, "w", encoding="utf-8", newline="\n") as fp:
        if compact:
            json.dump(doc, fp, ensure_ascii=False, separators=(",", ":"))
        else:
            write_pretty(doc, fp)
    os.replace(tmp, path)
    return path


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (RuntimeError, OSError, ValueError) as e:
        print(f"error: {e}", file=sys.stderr)
        sys.exit(1)
