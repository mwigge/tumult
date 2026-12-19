#!/usr/bin/env python3
"""Check that the Krönika pages of the docs say what the web UI does.

docs/reference/kronika-pages.md is the index. Its table of every page of the
app has one row a route: the route in backticks, what the page answers, the
role to read it, and a link to the page of the docs that holds its block.
The pages read are the index and every `kronika-*.md` page it links.

Fails, with the block, the row or the page and the reason, on:
  missing      a page calls an API endpoint that its block does not list
  not-called   a block lists an endpoint that its page does not call
  table-call   a table row of a block names an endpoint its `**API:**`
               bullet does not list
  no-route     a block names a route with no folder under web/src/routes
  no-blocks    the pages hold no `### Page` block with a route
  no-endpoint  a function of the client fetches no endpoint the check can read
  layout-call  the layout makes a call that the text before the first `##`
               heading of the index does not name
  unlisted     a route folder with a `+page.svelte` has no row in the index
  no-block     a row of the index links a page that holds no block of its route
  not-indexed  a block names a route that no row of the index has
  role         the role of a row is not the role the route table of the
               daemon asks for the page
  colour       the "Colours of a run" table and RUN_TONE of
               web/src/lib/tone.ts disagree on a run ending

A block is a `### Page` heading with a line that starts with `Route` or
`Routes` and names the routes in backticks, up to the first `.` or `;`, and
a `**API:**` bullet that names the endpoints as `METHOD /api/path`. Blocks on
one route folder (`/scores` and `/scores?view=dora`) are checked as one.

The calls of a route are the `api.<name>(` calls of the files of its folder
and of every file they import through `$lib/`, `#lib/` or a relative path.
web/src/lib/api.ts says which endpoints each client function fetches. Test
files are left out. The calls of the layout are made on every page, so the
blocks do not list them.

The role of a page is the highest role of the reads (`GET`) it makes, in
ROUTE_TABLE of tumult-api/src/auth/route_table.rs. A page that reads nothing
takes the lowest role of its calls. An endpoint the auth middleware lets
through with no sign-in is `Anyone`; one the table does not list is
`Admin`, as the daemon fails closed. A row passes when its role cell starts
with that role.

In the colour table, ok is Green, fail is Red, warn is Amber and neutral is
Grey, and every run ending of RUN_TONE is in exactly one row.

Usage: scripts/check-kronika-pages.py [--root DIR]
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PAGE = "docs/reference/kronika-pages.md"
LIB = "web/src/lib"
ROUTES = "web/src/routes"
ROUTE_TABLE = "tumult-api/src/auth/route_table.rs"
MIDDLEWARE = "tumult-api/src/auth/middleware.rs"
ROLES = ("Anyone", "Viewer", "Operator", "Approver", "Admin")
TONE_COLOUR = {"ok": "Green", "fail": "Red", "warn": "Amber", "neutral": "Grey"}

CLIENT_FUNCTION = re.compile(
    r"^ {4}(\w+): (?:async )?\((.*?)(?=^ {4}\w+: (?:async )?\(|^\};)", re.S | re.M
)
CLIENT_PATH = re.compile(
    r"""\(\s*(?:'([A-Z]+)',\s*)?[`']((?:/api|/report)[^`']*)[`']"""
)
FETCH_METHOD = re.compile(r"method:\s*'([A-Z]+)'")
IMPORT = re.compile(r"""(?:from|import)\s+['"]([$#]lib/[^'"]+|\.{1,2}/[^'"]+)['"]""")
# A call may break its chain over lines: `api\n    .posture(env)`.
API_CALL = re.compile(r"\bapi\s*\.\s*(\w+)\(")
ROUTE_LINE = re.compile(r"^Routes? (.*?)[.;]", re.M)
DOC_ENDPOINT = re.compile(r"`((?:GET|POST|PUT|PATCH|DELETE) /api/[^`]*)`")
COLOUR_ROW = re.compile(r"^\| (\w+) \| ([^|]*) \|", re.M)
# A row of the index: `| `/route` | what | Role | [Name](kronika-x.md#a) |`.
INDEX_ROW = re.compile(
    r"^\| `(/[^`]*)` \|[^|]*\| ([^|]*) \| \[[^\]]*\]\(([\w.-]+\.md)(?:#[^)]*)?\) \|",
    re.M,
)
PAGE_LINK = re.compile(r"\]\((kronika-[\w-]+\.md)(?:#[^)]*)?\)")
ROLE_ENTRY = re.compile(r'\(\s*"([A-Z]+)",\s*"([^"]+)",\s*Role::(\w+),?\s*\)')
OPEN_ROUTE = re.compile(r'method == "([A-Z]+)" && path == "([^"]+)"')


def normalize(endpoint: str) -> str:
    """`METHOD /path` with every path parameter written `{}`."""
    return re.sub(r"\{[^}]*\}", "{}", endpoint.split("?", 1)[0]).rstrip("/")


def client_endpoints(api_text: str) -> dict[str, set[str]]:
    """The endpoints each function of the `api` client fetches."""
    client = api_text.split("export const api = {", 1)[-1]
    out: dict[str, set[str]] = {}
    for name, body in CLIENT_FUNCTION.findall(client):
        fetch_method = FETCH_METHOD.search(body) if "fetch(" in body else None
        endpoints = set()
        for method, path in CLIENT_PATH.findall(body):
            path = re.sub(r"(?<=/)\$\{[^}]*\}", "{}", path)
            path = re.split(r"\$\{|\?", path)[0]
            method = method or (fetch_method[1] if fetch_method else "GET")
            endpoints.add(normalize(f"{method} {path}"))
        out[name] = endpoints
    return out


def resolve_import(root: Path, file: Path, spec: str) -> Path | None:
    """The file an import of `file` names, or None when it is not ours."""
    if spec.startswith(("$lib/", "#lib/")):
        base = root / LIB / spec[5:]
    else:
        base = file.parent / spec
    candidates = [base, base.with_suffix(".ts"), base.with_suffix(".svelte")]
    candidates.append(base / "index.ts")
    if base.suffix == ".js":
        candidates.insert(0, base.with_suffix(".ts"))
    for candidate in candidates:
        if candidate.is_file():
            return candidate.resolve()
    return None


def reachable(root: Path, start: list[Path]) -> set[Path]:
    """`start` and every file it imports, directly or not, but the client."""
    seen: set[Path] = set()
    todo = list(start)
    while todo:
        file = todo.pop()
        if file in seen or ".test." in file.name:
            continue
        seen.add(file)
        for spec in IMPORT.findall(file.read_text(encoding="utf-8")):
            found = resolve_import(root, file, spec)
            if found and found != (root / LIB / "api.ts").resolve():
                todo.append(found)
    return seen


def calls(root: Path, start: list[Path], client: dict[str, set[str]]) -> set[str]:
    """The endpoints the files of `start` call through the client."""
    out: set[str] = set()
    for file in reachable(root, start):
        for name in API_CALL.findall(file.read_text(encoding="utf-8")):
            out |= client.get(name, set())
    return out


def route_folder(root: Path, route: str) -> Path | None:
    """The folder of a route, `{id}` read as the one `[param]` folder."""
    folder = root / ROUTES
    for part in route.split("?", 1)[0].strip("/").split("/"):
        if not part:
            continue
        if part.startswith("{"):
            params = sorted(folder.glob("[[]*[]]"))
            folder = params[0] if len(params) == 1 else folder / part
        else:
            folder = folder / part
    return folder if folder.is_dir() else None


def route_files(folder: Path) -> list[Path]:
    """The files of one route folder, without the folders below it."""
    return [
        file.resolve()
        for file in sorted(folder.iterdir())
        if file.suffix in (".svelte", ".ts")
    ]


def page_blocks(page: str) -> dict[str, tuple[list[str], set[str], set[str]]]:
    """Each block of one page as name: (routes, listed endpoints, endpoints
    named in the table rows of the block)."""
    found: dict[str, tuple[list[str], set[str], set[str]]] = {}
    for block in re.split(r"^### ", page, flags=re.M)[1:]:
        block = re.split(r"^## ", block, flags=re.M)[0]
        route_line = ROUTE_LINE.search(block)
        if not route_line:
            continue
        name = block.splitlines()[0].strip()
        routes = re.findall(r"`(/[^`]*)`", route_line[1])
        api = block.split("**API:**", 1)[1] if "**API:**" in block else ""
        rows = "\n".join(line for line in block.splitlines() if line.startswith("|"))
        found[name] = (
            routes,
            {normalize(e) for e in DOC_ENDPOINT.findall(api)},
            {normalize(e) for e in DOC_ENDPOINT.findall(rows)},
        )
    return found


def blocks(pages: dict[str, str]) -> dict[str, tuple[list[str], set[str], set[str]]]:
    """Each page block of the pages as name: (routes, listed endpoints, table
    endpoints). Blocks on one route folder are joined under `A + B`."""
    found: dict[str, tuple[list[str], set[str], set[str]]] = {}
    for page in pages.values():
        found.update(page_blocks(page))
    joined: dict[tuple[str, ...], list[str]] = {}
    for name, (routes, _, _) in found.items():
        key = tuple(sorted({route.split("?", 1)[0] for route in routes}))
        joined.setdefault(key, []).append(name)
    out = {}
    for names in joined.values():
        routes = [route for name in names for route in found[name][0]]
        listed = set().union(*(found[name][1] for name in names))
        table = set().union(*(found[name][2] for name in names))
        out[" + ".join(names)] = (routes, listed, table)
    return out


def block_routes(page: str) -> set[str]:
    """The routes the blocks of one page name."""
    return {route for routes, _, _ in page_blocks(page).values() for route in routes}


def read_pages(root: Path) -> dict[str, str]:
    """The index and every `kronika-*.md` page it links, by file name."""
    folder = (root / PAGE).parent
    index = (root / PAGE).read_text(encoding="utf-8")
    pages = {Path(PAGE).name: index}
    for name in PAGE_LINK.findall(index):
        if name not in pages and (folder / name).is_file():
            pages[name] = (folder / name).read_text(encoding="utf-8")
    return pages


def index_rows(index: str) -> list[tuple[str, str, str]]:
    """The rows of the index as (route, role cell, linked page)."""
    return [(r, role.strip(), page) for r, role, page in INDEX_ROW.findall(index)]


def page_routes(root: Path) -> list[str]:
    """The route of each folder that holds a `+page.svelte`, `[id]` read as
    `{id}`."""
    base = root / ROUTES
    out = []
    for file in sorted(base.rglob("+page.svelte")):
        parts = file.parent.relative_to(base).parts
        out.append("/" + "/".join(re.sub(r"^\[(.*)\]$", r"{\1}", p) for p in parts))
    return out


def route_roles(root: Path) -> dict[str, str]:
    """The minimum role of each endpoint, `Anyone` for the ones the auth
    middleware lets through with no sign-in."""
    table = (root / ROUTE_TABLE).read_text(encoding="utf-8")
    roles = {
        normalize(f"{method} {path}"): role
        for method, path, role in ROLE_ENTRY.findall(table)
    }
    middleware = (root / MIDDLEWARE).read_text(encoding="utf-8")
    for method, path in OPEN_ROUTE.findall(middleware):
        roles[normalize(f"{method} {path}")] = "Anyone"
    return roles


def page_role(called: set[str], roles: dict[str, str]) -> str:
    """The role to read a page: the highest role of its reads, else the
    lowest of its calls, else `Anyone`. An unknown endpoint is `Admin`."""
    rank = [ROLES.index(roles.get(e, "Admin")) for e in called]
    reads = [ROLES.index(roles.get(e, "Admin")) for e in called if e.startswith("GET ")]
    if reads:
        return ROLES[max(reads)]
    return ROLES[min(rank)] if rank else "Anyone"


def check_index(
    root: Path, pages: dict[str, str], client: dict[str, set[str]], shared: set[str]
) -> list[tuple[str, str, str]]:
    """Every page of the app has a row, each row a block on the page it
    links, and the role the route table asks for."""
    rows = index_rows(pages[Path(PAGE).name])
    indexed = {route_folder(root, route) for route, _, _ in rows}
    failures = [
        ("index", "unlisted", route)
        for route in page_routes(root)
        if route_folder(root, route) not in indexed
    ]
    roles = route_roles(root)
    for route, cell, linked in rows:
        if route not in block_routes(pages.get(linked, "")):
            failures.append((route, "no-block", linked))
        folder = route_folder(root, route)
        if folder is None:
            continue
        wanted = page_role(calls(root, route_files(folder), client) - shared, roles)
        shown = re.match(r"\w*", cell)[0]
        if shown != wanted:
            failures.append(
                (route, "role", f"{shown} on the page, {wanted} in the route table")
            )
    return failures


def check_calls(root: Path, pages: dict[str, str]) -> list[tuple[str, str, str]]:
    client = client_endpoints((root / LIB / "api.ts").read_text(encoding="utf-8"))
    layout = sorted((root / ROUTES).glob("+layout.*"))
    shared = calls(root, [file.resolve() for file in layout], client)
    index = pages[Path(PAGE).name]
    intro = re.split(r"^## ", index, maxsplit=1, flags=re.M)[0]
    named = {normalize(e) for e in DOC_ENDPOINT.findall(intro)}
    failures = [("api.ts", "no-endpoint", f) for f, e in client.items() if not e]
    failures += [("intro", "layout-call", e) for e in sorted(shared - named)]
    failures += check_index(root, pages, client, shared)
    indexed = {route for route, _, _ in index_rows(index)}
    found = blocks({name: text for name, text in pages.items() if text is not index})
    if not found:
        failures.append(("pages", "no-blocks", "no `### Page` with a route"))
    for name, (routes, listed, table) in found.items():
        start = []
        for route in routes:
            if route not in indexed:
                failures.append((name, "not-indexed", route))
            folder = route_folder(root, route)
            if folder is None:
                failures.append((name, "no-route", route))
                continue
            start += route_files(folder)
        called = calls(root, start, client) - shared
        failures += [(name, "missing", e) for e in sorted(called - listed)]
        failures += [(name, "not-called", e) for e in sorted(listed - called)]
        failures += [(name, "table-call", e) for e in sorted(table - listed)]
    return failures


def check_colours(root: Path, pages: dict[str, str]) -> list[tuple[str, str, str]]:
    holders = [text for text in pages.values() if "## Colours of a run" in text]
    page = holders[0] if holders else ""
    tone = (root / LIB / "tone.ts").read_text(encoding="utf-8")
    table = tone.split("RUN_TONE", 1)[-1].split("};", 1)[0]
    code = {
        status: TONE_COLOUR.get(t, t)
        for status, t in re.findall(r"(\w+): '(\w+)'", table)
    }
    section = page.split("## Colours of a run", 1)[-1].split("\n## ", 1)[0]
    documented: dict[str, str] = {}
    problems = []
    for colour, cell in COLOUR_ROW.findall(section):
        for status in re.findall(r"`(\w+)`", cell):
            if status in documented:
                problems.append(f"{status}: in more than one row")
            documented[status] = colour
    if not documented:
        return [
            ("Colours of a run", "colour", "no row of the table names a run ending")
        ]
    for status, colour in code.items():
        if status not in documented:
            problems.append(f"{status}: {colour} in tone.ts, not on the page")
        elif documented[status] != colour:
            problems.append(
                f"{status}: {colour} in tone.ts, {documented[status]} on the page"
            )
    problems += [
        f"{status}: on the page, not in tone.ts"
        for status in documented
        if status not in code
    ]
    return [("Colours of a run", "colour", problem) for problem in problems]


def check(root: Path) -> list[tuple[str, str, str]]:
    """Every failure as (block, rule, detail)."""
    pages = read_pages(root)
    return check_colours(root, pages) + check_calls(root, pages)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args()
    failures = check(args.root)
    for block, rule, detail in failures:
        sys.stdout.write(f"{block}: {rule}: {detail}\n")
    if failures:
        sys.stdout.write(f"{len(failures)} failure(s) in {PAGE} and its pages\n")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
