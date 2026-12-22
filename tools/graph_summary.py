"""Print what an effect graph (.fxgraph) takes and makes, to read how a module works.

    python tools/graph_summary.py .cache/extract/metadata/effects/graphs/general/uvs/uv_flipbook.fxgraph [...]

For each graph: its custom parameters (the names a material's instance sets) with their node type and default, and each
output the graph writes (UV, AlbedoColor, ...) with the chain of nodes that feeds it, back to the parameters and inputs.
Extract the graphs first: python tools/extract.py files Metadata/Effects/Graphs
"""

import json
import sys


def load(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        text = f.read()
    return json.loads(text[text.find("{"):])


def key(end):
    return (end["type"], end["index"], end.get("stage"))


def label(node):
    name = f'{node["type"]}{node["index"]}'
    if node.get("custom_parameter"):
        name += f' "{node["custom_parameter"]}"'
    if node.get("stage"):
        name += f' @{node["stage"]}'
    return name


def summary(path):
    doc = load(path)
    nodes = {key(n): n for n in doc["nodes"]}
    into = {}
    for link in doc["links"]:
        src, dst = link["src"], link["dst"]
        into.setdefault(key(dst), []).append((dst.get("variable"), dst.get("swizzle"), src))
    print(f"== {path}")
    for n in doc["nodes"]:
        if n.get("custom_parameter"):
            print(f'  param {n["custom_parameter"]!r}: {n["type"]} = {json.dumps(n.get("parameters", [{}])[0])}')

    shown = set()

    def chain(k, depth):
        for variable, swizzle, src in into.get(k, []):
            s = nodes.get(key(src)) or {"type": src["type"], "index": src["index"]}
            where = f'{variable}{"." + swizzle if swizzle else ""}'
            got = f'{src.get("variable")}{"." + src["swizzle"] if src.get("swizzle") else ""}'
            again = key(src) in shown and into.get(key(src))
            print(f'{"  " * depth}{where} <- {label(s)}.{got}{"  (above)" if again else ""}')
            if not again:
                shown.add(key(src))
                chain(key(src), depth + 1)

    # Each node's inputs are listed the first time it comes up, and named only after that.
    outputs = [n for n in doc["nodes"] if n.get("stage") and not n["type"].startswith("Input")]
    for n in outputs:
        print(f"  writes {label(n)}")
        chain(key(n), 2)


if __name__ == "__main__":
    for p in sys.argv[1:]:
        summary(p)
