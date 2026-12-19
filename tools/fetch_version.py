"""Which patch is live, asked of the game's own patch server the way the client asks.

A Python port of src/patch_server.rs. Standard library only.

    python tools/fetch_version.py            # PoE 2
    python tools/fetch_version.py --poe1
    python tools/fetch_version.py --all
    python tools/fetch_version.py --region kakao --check   # name the Kakao CDN's root and check it serves the patch
    python tools/fetch_version.py --install "C:/Games/Path of Exile 2"   # use the client's logged protocol
"""

from __future__ import annotations

import argparse
import re
import socket
import sys
from dataclasses import dataclass
from pathlib import Path

# The protocol the clients spoke when this was written; their logs say "Send patching protocol version 7".
PROTOCOL = 7
TIMEOUT = 5.0
MAX_REPLY = 16 * 1024

# The hosts each client names for its own realm.
SERVERS = {
    "poe1": ["patch.pathofexile.com:12995", "patch2.pathofexile.com:12995",
             "patch3.pathofexile.com:12995", "patch4.pathofexile.com:12995"],
    "poe2": ["us.patch.pathofexile2.com:13060", "patch.pathofexile2.com:13060"],
}
LABELS = {"poe1": "PoE 1", "poe2": "PoE 2"}

# The CDNs each game's patches are served from. The patch servers pick one by the
# asker's IP (anycast, no region field in the request), so a region is chosen here
# by rebuilding the web root around the live version. "global" is the one the app
# fetches from (src/bundles/cdn.rs).
CDN_ROOTS = {
    "poe2": {
        "global": "https://patch-poe2.poecdn.com/{v}/",
        "kakao": "https://patch.poe2.kakaogames.com/production/patch/{v}/",
    },
    "poe1": {
        "global": "https://patch.poecdn.com/{v}/",
        "gdn": "https://poe.gdn.gamecdn.net/live/patch/{v}/",
    },
}
REGIONS = ["auto"] + sorted({r for roots in CDN_ROOTS.values() for r in roots})

SCHEME = "https://".encode("utf-16-le")
VERSION_RE = re.compile(r"^\d+(\.\d+){2,}$")


@dataclass
class LivePatch:
    version: str
    web_root: str  # where the patch's files are served, as the client would fetch them


def logged_protocol(install_root: Path) -> int | None:
    """The protocol number the installed client last sent."""
    marker = "Send patching protocol version "
    for name in ("logs/LatestClient.txt", "logs/Client.txt"):
        path = install_root / name
        try:
            with path.open("rb") as f:
                f.seek(0, 2)
                size = f.tell()
                f.seek(max(0, size - 512 * 1024))
                log = f.read().decode("utf-8", errors="replace")
        except OSError:
            continue
        at = log.rfind(marker)
        if at < 0:
            continue
        m = re.match(r"\d+", log[at + len(marker):])
        if m:
            return int(m.group())
    return None


def parse(reply: bytes) -> LivePatch | None:
    """The first UTF-16LE web root in a reply that ends in a patch number."""
    start = 0
    while True:
        at = reply.find(SCHEME, start)
        if at < 0:
            return None
        start = at + 1
        chars = []
        for i in range(at, len(reply) - 1, 2):
            unit = reply[i] | (reply[i + 1] << 8)
            if not 0x21 <= unit < 0x7F:
                break
            chars.append(chr(unit))
        web_root = "".join(chars)
        # A web root ends in a slash, so one cut short by a partial read is never taken for a whole one.
        if not web_root.endswith("/"):
            continue
        version = web_root[:-1].rsplit("/", 1)[-1]
        if VERSION_RE.match(version):
            return LivePatch(version, web_root)


def connect(server: str) -> socket.socket:
    host, port = server.rsplit(":", 1)
    sock = socket.create_connection((host, int(port)), timeout=TIMEOUT)
    sock.settimeout(TIMEOUT)
    return sock


def ask(sock: socket.socket, protocol: int) -> LivePatch:
    with sock:
        sock.sendall(bytes([1, protocol]))
        reply = b""
        while len(reply) < MAX_REPLY:
            try:
                chunk = sock.recv(2048)
            except OSError:
                break
            if not chunk:
                break
            reply += chunk
            patch = parse(reply)
            if patch:
                return patch
    raise RuntimeError(f"the {len(reply)}-byte reply names no patch")


def live(game: str, logged: int | None = None) -> LivePatch:
    """Asks the game's patch servers in turn. `logged` is the protocol from the install's log, tried first."""
    protocols: list[int] = []
    for p in ([logged] if logged is not None else []) + [PROTOCOL, PROTOCOL + 1, PROTOCOL + 2, PROTOCOL - 1]:
        if p not in protocols:
            protocols.append(p)

    failure = f"no patch server is known for {LABELS[game]}"
    for server in SERVERS[game]:
        reached = False
        for protocol in protocols:
            try:
                sock = connect(server)
            except OSError as e:
                failure = f"{server}: {e}"
                break
            reached = True
            try:
                return ask(sock, protocol)
            except (OSError, RuntimeError) as e:
                failure = f"{server} (protocol {protocol}): {e}"
        # A game's servers run one service, so one that answers and names no patch speaks for the rest.
        if reached:
            break
    raise RuntimeError(failure)


def region_of(game: str, web_root: str) -> str:
    """Which known CDN a web root belongs to, or "other"."""
    for region, template in CDN_ROOTS[game].items():
        if web_root.startswith(template.split("{v}")[0]):
            return region
    return "other"


def web_root_for(game: str, region: str, patch: LivePatch) -> str:
    if region == "auto":
        return patch.web_root
    try:
        return CDN_ROOTS[game][region].format(v=patch.version)
    except KeyError:
        known = ", ".join(CDN_ROOTS[game])
        raise RuntimeError(f"{LABELS[game]} has no '{region}' CDN (known: {known})") from None


def serves(web_root: str) -> str:
    """HTTP status of the patch's bundle index on that CDN, or the error."""
    import urllib.error
    import urllib.request

    req = urllib.request.Request(web_root + "Bundles2/_.index.bin", method="HEAD")
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return str(resp.status)
    except urllib.error.HTTPError as e:
        return str(e.code)
    except OSError as e:
        return f"error: {e}"


def main() -> int:
    ap = argparse.ArgumentParser(description="Print the live Path of Exile patch version and its CDN web root.")
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--poe1", action="store_const", dest="games", const=["poe1"], help="Path of Exile 1")
    g.add_argument("--poe2", action="store_const", dest="games", const=["poe2"], help="Path of Exile 2 (default)")
    g.add_argument("--all", action="store_const", dest="games", const=["poe1", "poe2"], help="both games")
    ap.add_argument("--install", type=Path, help="game install folder; its client log names the protocol to try first")
    ap.add_argument("--region", choices=REGIONS, default="auto",
                    help="CDN to name: auto = the one the patch server picked for this IP (default); "
                         "PoE 2: global, kakao; PoE 1: global, gdn")
    ap.add_argument("--check", action="store_true", help="also check the CDN serves the patch's bundle index")
    ap.add_argument("--version-only", action="store_true", help="print only the version number")
    args = ap.parse_args()
    games = args.games or ["poe2"]

    logged = logged_protocol(args.install) if args.install else None
    ok = True
    for game in games:
        try:
            patch = live(game, logged)
            web_root = web_root_for(game, args.region, patch)
        except RuntimeError as e:
            print(f"{LABELS[game]}: error: {e}", file=sys.stderr)
            ok = False
            continue
        if args.version_only:
            print(patch.version)
            continue
        region = region_of(game, web_root)
        line = f"{LABELS[game]}: {patch.version} [{region}] at {web_root}"
        if args.region != "auto":
            line += f" (server named {region_of(game, patch.web_root)})"
        if args.check:
            status = serves(web_root)
            line += f" - index {status}"
            ok = ok and status == "200"
        print(line)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
