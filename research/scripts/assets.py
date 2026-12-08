"""The game's types and data of one build, unpacked once and indexed, so questions like
"where is digitalInput inside PlayerInput", "which components hold a LocomotionMask" or
"which resource is the updraft" take seconds instead of a decompile.

usage: python -I assets.py build <server or game dir> [--client] [--types <reflection.json>] [--resources <unpacked dir>]
       python -I assets.py find <regex> [--build N] [--limit 40]
       python -I assets.py type <name regex> [--build N] [--depth 2]
       python -I assets.py type --contains <type name regex> [--build N] [--depth 4]
       python -I assets.py res <guid | name regex> [--build N] [--full]
       python -I assets.py hash <qualifiedHash, e.g. 0x90b25f1b> [--build N]
       python -I assets.py diff <build A> <build B>

`build` reads the build id from the Steam manifest and writes research/assets/<build>/:
reflection.json (kfc-parser extract-types), resources/ (kfc-parser unpack, one JSON per
resource), index.sqlite (types, fields, enum values, resources with their names and every
short string they contain). --types / --resources reuse existing output (the resources
folder is moved, not copied). Without --build the newest indexed build is used. The client
exe on disk is DRM-packed: for the client pass --types from a dump or an older extraction.
"""
import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import time
from multiprocessing import Pool
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ASSETS = ROOT / "research" / "assets"
KFC_PARSER = ROOT / "tools" / "eml" / "kfc-parser.exe"
UUID = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$", re.I)
NAME_KEYS = ("name", "debugName", "internalName", "displayName", "identifier")
# types that only wrap another type (their innerType is the content, not a base class)
WRAPPERS = {"TYPEDEF", "BLOB_ARRAY", "DS_ARRAY", "STATIC_ARRAY", "BLOB_OPTIONAL", "DS_OPTIONAL", "OBJECT_REFERENCE", "BLOB_VARIANT", "DS_VARIANT", "ENUM", "BITMASK8", "BITMASK16", "BITMASK32", "BITMASK64"}


def arg(name, default=None):
    if name in sys.argv:
        i = sys.argv.index(name)
        value = sys.argv[i + 1]
        del sys.argv[i : i + 2]
        return value
    return default


def flag(name):
    if name in sys.argv:
        sys.argv.remove(name)
        return True
    return False


# ---- build -------------------------------------------------------------------------------


def build_id(game_dir, client):
    manifest = (game_dir.parent.parent / "appmanifest_1203620.acf") if client else (game_dir / "steamapps" / "appmanifest_2278520.acf")
    m = re.search(r'"buildid"\s+"(\d+)"', manifest.read_text(encoding="utf-8"))
    if not m:
        raise SystemExit(f"no buildid in {manifest}")
    return m.group(1)


def scan_resource(path):
    """(guid, type, path, names, strings) of one unpacked resource."""
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    names, strings = [], set()

    def walk(v, key, depth):
        if isinstance(v, dict):
            for k, x in v.items():
                walk(x, k, depth + 1)
        elif isinstance(v, list):
            for x in v:
                walk(x, key, depth + 1)
        elif isinstance(v, str) and 2 <= len(v) <= 200 and not UUID.match(v) and not key.startswith("$"):
            strings.add(v)
            if key in NAME_KEYS and depth <= 5 and len(names) < 8 and v not in names:
                names.append(v)

    walk(data, "", 0)
    guid = data.get("$guid") or Path(path).name.split("_")[0]
    return guid, data.get("$type", Path(path).parent.name), str(path), names, sorted(strings)


def type_name(types, idx, depth=0):
    t = types.get(idx)
    if t is None:
        return f"<type {idx}>"
    if t["primitiveType"] in WRAPPERS - {"ENUM", "BITMASK8", "BITMASK16", "BITMASK32", "BITMASK64", "TYPEDEF"} and "innerType" in t and depth < 6:
        return f"{t['primitiveType'].lower()}<{type_name(types, t['innerType'], depth + 1)}>"
    return t["qualifiedName"]


def load_types(path):
    return {t["index"]: t for t in json.loads(Path(path).read_text(encoding="utf-8"))["types"]}


def is_component(types, t, depth=0):
    if t["qualifiedName"] == "keen::ecs::Component":
        return True
    inner = t.get("innerType")
    return depth < 8 and inner in types and is_component(types, types[inner], depth + 1)


def cmd_build():
    client = flag("--client")
    types_arg, resources_arg = arg("--types"), arg("--resources")
    game_dir = Path(sys.argv[2]).resolve()
    build = build_id(game_dir, client)
    out = ASSETS / build
    out.mkdir(parents=True, exist_ok=True)
    file_name = "enshrouded" if client else "enshrouded_server"
    t0 = time.time()

    reflection = out / "reflection.json"
    if types_arg:
        shutil.copyfile(types_arg, reflection)
    else:
        subprocess.run([str(KFC_PARSER), "extract-types", "-g", str(game_dir), "--file-name", file_name], check=True)
        shutil.move(str(KFC_PARSER.parent / "reflection_data.json"), reflection)
    print(f"types: {reflection}")

    resources = out / "resources"
    if resources_arg:
        if Path(resources_arg).resolve() != resources.resolve():
            if resources.exists():
                raise SystemExit(f"{resources} exists already")
            shutil.move(resources_arg, resources)
    elif not resources.exists():
        subprocess.run([str(KFC_PARSER), "unpack", "-g", str(game_dir), "--file-name", file_name, "-o", str(resources)], check=True)
    print(f"resources: {resources} ({time.time() - t0:.0f} s)")

    db_path = out / "index.sqlite"
    if db_path.exists():
        db_path.unlink()
    db = sqlite3.connect(db_path)
    db.executescript(
        """
        CREATE TABLE types (idx INTEGER PRIMARY KEY, name TEXT, qualified TEXT, size INTEGER, primitive TEXT, hash TEXT, component INTEGER, attributes TEXT);
        CREATE TABLE fields (type INTEGER, name TEXT, offset INTEGER, field_type INTEGER, field_type_name TEXT);
        CREATE TABLE enums (type INTEGER, name TEXT, value INTEGER);
        CREATE TABLE resources (guid TEXT, type TEXT, path TEXT, names TEXT);
        CREATE TABLE strings (guid TEXT, value TEXT);
        """
    )
    types = load_types(reflection)
    for t in types.values():
        db.execute(
            "INSERT INTO types VALUES (?,?,?,?,?,?,?,?)",
            (t["index"], t["name"], t["qualifiedName"], t["size"], t["primitiveType"], f"{t['qualifiedHash']:#010x}", int(is_component(types, t)), ",".join((t.get("attributes") or {}).keys())),
        )
        for f in (t.get("structFields") or {}).values():
            db.execute("INSERT INTO fields VALUES (?,?,?,?,?)", (t["index"], f["name"], f["dataOffset"], f["type"], type_name(types, f["type"])))
        for e in (t.get("enumFields") or {}).values():
            db.execute("INSERT INTO enums VALUES (?,?,?)", (t["index"], e["name"], e.get("value")))
    print(f"indexed {len(types)} types ({time.time() - t0:.0f} s)")

    files = [str(p) for p in resources.rglob("*.json")]
    with Pool(max(2, (os.cpu_count() or 4) - 1)) as pool:
        for i, r in enumerate(pool.imap_unordered(scan_resource, files, chunksize=64)):
            if r is None:
                continue
            guid, rtype, path, names, strings = r
            db.execute("INSERT INTO resources VALUES (?,?,?,?)", (guid, rtype, os.path.relpath(path, out), "\n".join(names)))
            db.executemany("INSERT INTO strings VALUES (?,?)", [(guid, s) for s in strings])
            if i % 5000 == 0:
                print(f"  {i}/{len(files)} resources ({time.time() - t0:.0f} s)")
    db.executescript(
        """
        CREATE INDEX types_q ON types(qualified); CREATE INDEX types_h ON types(hash);
        CREATE INDEX fields_t ON fields(type); CREATE INDEX res_g ON resources(guid);
        CREATE INDEX str_g ON strings(guid);
        """
    )
    db.commit()
    rows = db.execute("SELECT count(*) FROM strings").fetchone()[0]
    db.close()
    print(f"indexed {len(files)} resources, {rows} strings -> {db_path} ({db_path.stat().st_size >> 20} MB, {time.time() - t0:.0f} s)")


# ---- queries -----------------------------------------------------------------------------


def open_build():
    build = arg("--build")
    if build is None:
        builds = sorted((p for p in ASSETS.glob("*") if (p / "index.sqlite").exists()), key=lambda p: int(p.name) if p.name.isdigit() else 0)
        if not builds:
            raise SystemExit("no indexed build: run `assets.py build` first")
        out = builds[-1]
    else:
        out = ASSETS / build
    db = sqlite3.connect(out / "index.sqlite")
    db.create_function("REGEXP", 2, lambda p, s: s is not None and re.search(p, s, re.I) is not None, deterministic=True)
    return out, db


def cmd_find():
    limit = int(arg("--limit", "40"))
    out, db = open_build()
    pattern = sys.argv[2]
    print(f"build {out.name}")
    sections = [
        ("types", "SELECT qualified, size, hash, component FROM types WHERE qualified REGEXP ?1 LIMIT ?2", lambda r: f"  {r[0]}  size {r[1]}, hash {r[2]}{', component' if r[3] else ''}"),
        ("fields", "SELECT t.qualified, f.name, f.offset, f.field_type_name FROM fields f JOIN types t ON t.idx = f.type WHERE f.name REGEXP ?1 LIMIT ?2", lambda r: f"  {r[0]}.{r[1]}  +{r[2]:#x}: {r[3]}"),
        ("enum values", "SELECT t.qualified, e.name, e.value FROM enums e JOIN types t ON t.idx = e.type WHERE e.name REGEXP ?1 LIMIT ?2", lambda r: f"  {r[0]}::{r[1]} = {r[2]}"),
        ("resource names", "SELECT type, guid, names FROM resources WHERE names REGEXP ?1 LIMIT ?2", lambda r: f"  {r[0]} {r[1]}  {' | '.join(n for n in r[2].splitlines() if re.search(pattern, n, re.I))}"),
        (
            "strings in resources",
            "SELECT r.type, s.guid, group_concat(s.value, ' | ') FROM strings s JOIN resources r ON r.guid = s.guid WHERE s.value REGEXP ?1 GROUP BY s.guid LIMIT ?2",
            lambda r: f"  {r[0]} {r[1]}  {r[2][:160]}",
        ),
    ]
    for title, sql, fmt in sections:
        rows = db.execute(sql, (pattern, limit + 1)).fetchall()
        if rows:
            print(f"{title}{' (first ' + str(limit) + ')' if len(rows) > limit else ''}:")
            for r in rows[:limit]:
                print(fmt(r))


def resolve(types, idx):
    """The struct a field of this type lays out (typedefs followed), or None."""
    for _ in range(8):
        t = types.get(idx)
        if t is None:
            return None
        if t["primitiveType"] == "STRUCT":
            return t
        if t["primitiveType"] == "TYPEDEF" and "innerType" in t:
            idx = t["innerType"]
            continue
        return None
    return None


def flatten(types, t, depth, base=0, path=""):
    """(absolute offset, path, field type index) of a struct's fields, base classes and nested
    structs included down to `depth` levels."""
    rows = []
    parent = types.get(t.get("innerType")) if t["primitiveType"] == "STRUCT" else None
    if parent and parent["primitiveType"] == "STRUCT" and parent.get("structFields"):
        rows += flatten(types, parent, depth, base, path)
    for f in sorted((t.get("structFields") or {}).values(), key=lambda f: f["dataOffset"]):
        at, name = base + f["dataOffset"], f"{path}{f['name']}"
        rows.append((at, name, f["type"]))
        inner = resolve(types, f["type"])
        if inner and depth > 1 and inner.get("structFields"):
            rows += flatten(types, inner, depth - 1, at, name + ".")
    return rows


def cmd_type():
    out, db = open_build()
    types = load_types(out / "reflection.json")
    contains = arg("--contains")
    depth = int(arg("--depth", "4" if contains else "2"))
    if contains:
        wanted = {i for i, t in types.items() if re.search(contains, t["qualifiedName"], re.I) and t["primitiveType"] not in ("STRUCT",)} or {i for i, t in types.items() if re.search(contains, t["qualifiedName"], re.I)}
        for t in sorted(types.values(), key=lambda t: t["qualifiedName"]):
            if t["primitiveType"] != "STRUCT" or t["qualifiedName"].startswith("keen::ds::"):
                continue
            hits = [(at, name, ft) for at, name, ft in flatten(types, t, depth) if ft in wanted]
            if hits:
                comp = ", component" if is_component(types, t) else ""
                print(f"{t['qualifiedName']}  size {t['size']}, hash {t['qualifiedHash']:#010x}{comp}")
                for at, name, ft in hits:
                    print(f"    +{at:#06x} {name}: {type_name(types, ft)}")
        return
    pattern = sys.argv[2]
    matches = [t for t in types.values() if re.search(pattern, t["qualifiedName"], re.I)]
    exact = [t for t in matches if t["name"].lower() == pattern.lower() or t["qualifiedName"].lower() == pattern.lower()]
    for t in exact or matches[:20]:
        comp = ", component" if is_component(types, t) else ""
        attrs = ", ".join((t.get("attributes") or {}).keys())
        print(f"{t['qualifiedName']}  [{t['primitiveType']}, size {t['size']}, hash {t['qualifiedHash']:#010x}{comp}]{'  ' + attrs if attrs else ''}")
        for at, name, ft in flatten(types, t, depth):
            print(f"    +{at:#06x} {name}: {type_name(types, ft)}")
        for e in (t.get("enumFields") or {}).values():
            print(f"    {e['name']} = {e.get('value')}")
    if not exact and len(matches) > 20:
        print(f"... {len(matches) - 20} more")


def cmd_res():
    full = flag("--full")
    out, db = open_build()
    q = sys.argv[2]
    if UUID.match(q):
        rows = db.execute("SELECT guid, type, path, names FROM resources WHERE guid = ?", (q,)).fetchall()
    else:
        rows = db.execute("SELECT guid, type, path, names FROM resources WHERE names REGEXP ? LIMIT 30", (q,)).fetchall()
    for guid, rtype, path, names in rows:
        print(f"{rtype} {guid}\n    {out / path}")
        if names:
            print("    names: " + " | ".join(names.splitlines()))
        if full:
            text = json.dumps(json.loads((out / path).read_text(encoding="utf-8")), indent=1)
            print(text if len(text) < 20000 else text[:20000] + f"\n... ({len(text)} characters)")


def cmd_hash():
    out, db = open_build()
    value = int(sys.argv[2], 16)
    rows = db.execute("SELECT qualified, size, primitive, component FROM types WHERE hash = ?", (f"{value:#010x}",)).fetchall()
    for q, size, prim, comp in rows:
        print(f"{value:#010x} = {q}  [{prim}, size {size}{', component' if comp else ''}]")
    if not rows:
        print(f"{value:#010x}: no type with this qualifiedHash in build {out.name}")


def cmd_diff():
    a, b = (load_types(ASSETS / n / "reflection.json") for n in sys.argv[2:4])
    by_a = {t["qualifiedName"]: t for t in a.values()}
    by_b = {t["qualifiedName"]: t for t in b.values()}
    for name in sorted(by_a.keys() | by_b.keys()):
        if name.startswith("keen::ds::"):
            continue
        ta, tb = by_a.get(name), by_b.get(name)
        if ta is None or tb is None:
            print(f"{'+' if ta is None else '-'} {name}")
            continue
        fa = {f["name"]: f["dataOffset"] for f in (ta.get("structFields") or {}).values()}
        fb = {f["name"]: f["dataOffset"] for f in (tb.get("structFields") or {}).values()}
        changes = [f"{n} +{fa[n]:#x} -> +{fb[n]:#x}" for n in fa.keys() & fb.keys() if fa[n] != fb[n]]
        changes += [f"- {n}" for n in fa.keys() - fb.keys()] + [f"+ {n}" for n in fb.keys() - fa.keys()]
        if ta["size"] != tb["size"] or changes:
            print(f"~ {name}  size {ta['size']} -> {tb['size']}")
            for c in sorted(changes):
                print(f"    {c}")


def main():
    commands = {"build": cmd_build, "find": cmd_find, "type": cmd_type, "res": cmd_res, "hash": cmd_hash, "diff": cmd_diff}
    if len(sys.argv) < 2 or sys.argv[1] not in commands:
        raise SystemExit(__doc__)
    if sys.argv[1] == "type" and "--contains" in sys.argv:
        sys.argv.insert(2, "")
    commands[sys.argv[1]]()


if __name__ == "__main__":
    main()
