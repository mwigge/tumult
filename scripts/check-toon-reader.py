#!/usr/bin/env python3
"""Guard for the one TOON reader: only tumult-core/src/toon.rs calls the library.

A check, an approval and a run must read one text alike. So the code of the
workspace reads and writes TOON with `tumult_core::toon`, and names the
library `toon_format` nowhere else. This script fails on

    library-call        the library named in code outside that file
    library-dependency  a manifest other than that of tumult-core that takes
                        the library as more than a dev-dependency

Test code may call the library: `tests/` and `benches/` directories, files
named `*tests.rs`, and items behind `#[cfg(test)]`. Comments are not checked.

usage: check-toon-reader.py [--root DIR]
"""

import argparse
import importlib.util
import re
import sys
import tomllib
from pathlib import Path

READER = Path("tumult-core/src/toon.rs")
OWNER = Path("tumult-core/Cargo.toml")
LIBRARY = re.compile(r"\btoon_format(?:_05)?\b")


def _rust():
    """The Rust source reader of check-sql-quoting.py."""
    path = Path(__file__).with_name("check-sql-quoting.py")
    spec = importlib.util.spec_from_file_location("check_sql_quoting", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


rust = _rust()


def calls_in(source):
    """The lines of `source` that name the library, outside its test items."""
    _, shape = rust.split_source(source)
    tests = rust.test_item_spans(shape)
    return [
        source.count("\n", 0, match.start()) + 1
        for match in LIBRARY.finditer(shape)
        if not any(start <= match.start() < end for start, end in tests)
    ]


def takes_library(manifest):
    """Whether `manifest`, a parsed Cargo.toml, has the library in the code it
    builds, on any target."""
    tables = [manifest, *manifest.get("target", {}).values()]
    named = [
        (name, entry)
        for table in tables
        for kind in ("dependencies", "build-dependencies")
        for name, entry in table.get(kind, {}).items()
    ]
    return any(
        name.startswith("toon-format")
        or (isinstance(entry, dict) and entry.get("package") == "toon-format")
        for name, entry in named
    )


def check_tree(root):
    """A line for each finding under `root`."""
    findings = []
    for path in rust.rust_sources(root):
        if path == READER or path.name.endswith("tests.rs"):
            continue
        for line in calls_in((root / path).read_text(encoding="utf-8")):
            findings.append(f"{path}:{line}: library-call: use tumult_core::toon")
    for path in sorted(root.glob("tumult*/**/Cargo.toml")):
        relative = path.relative_to(root)
        if relative == OWNER or "target" in relative.parts:
            continue
        if takes_library(tomllib.loads(path.read_text(encoding="utf-8"))):
            findings.append(
                f"{relative}:0: library-dependency: only tumult-core takes toon-format"
            )
    return findings


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument(
        "--root", type=Path, default=Path(__file__).resolve().parent.parent
    )
    findings = check_tree(parser.parse_args(argv).root)
    for finding in findings:
        print(finding)
    if findings:
        return 1
    print("toon reader ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
