"""Download every bundle of a patch from the CDN into <dest>/Bundles2, as a Steam install lays them out.

    python tools/fetch_index.py --shader-cache --compact          # writes .cache/cdn/<game>/<version>/bundles.json
    python tools/download_bundles.py .cache/cdn/poe2/<version>/bundles.json "D:/SteamLibrary/steamapps/common/PoE2" \
        https://patch-poe2.poecdn.com/<version>/

Resumable: a bundle already on disk is skipped, and one still downloading is kept as .part until it is whole.
A 404 fails at once without retrying. --skip leaves out bundles under the given top folders
(default: ShadersAGC ShadersXS, the console shaders the PC CDN does not serve; see AGENTS_CDN_USELESS.md).
"""
import argparse, concurrent.futures as cf, json, os, threading, time, urllib.error, urllib.request

ap = argparse.ArgumentParser()
ap.add_argument("bundles_json")
ap.add_argument("dest")
ap.add_argument("web_root")
ap.add_argument("--skip", nargs="*", default=["ShadersAGC", "ShadersXS"], help="top folders to leave out")
ap.add_argument("--jobs", type=int, default=8, help="parallel downloads")
args = ap.parse_args()

web_root = args.web_root.rstrip("/") + "/"
skip = {s.lower() for s in args.skip}
bundles = json.load(open(args.bundles_json, encoding="utf-8"))["bundles"]
names = ["_.index.bin"] + [b["name"] + ".bundle.bin" for b in bundles if b["name"].split("/")[0].lower() not in skip]
root = os.path.join(args.dest, "Bundles2")
lock = threading.Lock()
nbytes = 0
t0 = time.time()


def fetch(name):
    global nbytes
    out = os.path.join(root, *name.split("/"))
    if os.path.exists(out):
        return
    os.makedirs(os.path.dirname(out), exist_ok=True)
    url = web_root + "Bundles2/" + urllib.request.quote(name)
    last = None
    for attempt in range(5):
        try:
            with urllib.request.urlopen(url, timeout=120) as r:
                want = int(r.headers.get("Content-Length", "-1"))
                tmp, got = out + ".part", 0
                with open(tmp, "wb") as f:
                    while chunk := r.read(1 << 20):
                        f.write(chunk)
                        got += len(chunk)
                if want >= 0 and got != want:
                    raise IOError(f"short read {got}/{want}")
                os.replace(tmp, out)
                with lock:
                    nbytes += got
                return
        except urllib.error.HTTPError as e:
            if e.code == 404:
                raise RuntimeError(f"404 {name}")
            last = e
        except Exception as e:
            last = e
        time.sleep(2 * (attempt + 1))
    raise RuntimeError(f"{name}: {last}")


errors = []
with cf.ThreadPoolExecutor(args.jobs) as ex:
    futs = [ex.submit(fetch, n) for n in names]
    for i, fu in enumerate(cf.as_completed(futs), 1):
        try:
            fu.result()
        except Exception as e:
            errors.append(str(e))
        if i % 100 == 0 or i == len(names):
            el = max(time.time() - t0, 1)
            print(f"{i}/{len(names)} failed={len(errors)} {nbytes / 1e9:.2f} GB {nbytes / 1e6 / el:.1f} MB/s", flush=True)

for e in errors:
    print("FAIL", e)
print("FINISHED", "ok" if not errors else f"{len(errors)} failed")
