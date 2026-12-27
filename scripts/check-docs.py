#!/usr/bin/env python3
"""Check documentation links and repository-derived inventory claims."""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]
DOC_FILES = (
    [
        ROOT / name
        for name in ("README.md", "QUICKSTART.md", "SECURITY.md", "CHANGELOG.md")
    ]
    + sorted((ROOT / "docs").rglob("*.md"))
    + [
        ROOT / "chaos-lab/README.md",
    ]
    + sorted((ROOT / "chaos-lab/docs").glob("*.md"))
)


# Paths the docs name that git does not hold: a build or the user makes them.
GENERATED_PATHS = {
    "web/build": "the build of the web UI, made by npm --prefix web run build",
    "chaos-lab/.env": "the file of local overrides that the user writes",
}
# Pages that record the past: they name paths that were true at their date.
DATED = ("docs/releases/", "docs/blog/", "docs/security/upgrade-to-3-1-2.md")
HEADING = re.compile(r"^#{1,6}\s+(.+?)(?:\s+#+)?\s*$")
HTML_ANCHOR = re.compile(r"""\b(?:id|name)=["']([^"']+)["']""")
ANCHOR_LINK = re.compile(r"(?<!!)\[[^]]*\]\(([^)\s#]*)#([^)\s]+)\)")
CODE_SPAN = re.compile(r"`[^`]*`")
BACKTICKED = re.compile(r"`([^`\s]+)`")
LINE_SUFFIX = re.compile(r":\d+(-\d+)?(,\d+)*$")


def fail(errors: list[str], path: Path, message: str) -> None:
    errors.append(f"{path.relative_to(ROOT)}: {message}")


def repository_files(root: Path) -> list[str]:
    """Tracked files that are still there, and new files git does not ignore."""
    out = subprocess.run(
        ["git", "-C", str(root), "ls-files", "-z", "--cached", "--others"]
        + ["--exclude-standard"],
        capture_output=True,
        check=True,
    ).stdout.decode("utf-8")
    names = sorted({name for name in out.split("\0") if name})
    return [name for name in names if (root / name).is_file()]


def prose_lines(text: str) -> list[tuple[int, str]]:
    """The numbered lines of a page outside its fenced code blocks."""
    lines, fence = [], False
    for number, line in enumerate(text.splitlines(), 1):
        if line.lstrip().startswith(("```", "~~~")):
            fence = not fence
            continue
        if not fence:
            lines.append((number, line))
    return lines


def slug(heading: str) -> str:
    """The anchor of a heading, as GitHub and the site make it."""
    text = re.sub(r"<[^>]+>", "", heading)
    text = re.sub(r"\[([^]]*)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"[^\w\- ]", "", text.replace("`", "").strip().lower())
    return text.replace(" ", "-")


def anchors(text: str) -> set[str]:
    """The headings of a page as anchors, a repeated one with `-1`, `-2`."""
    found: set[str] = set()
    seen: dict[str, int] = {}
    for _, line in prose_lines(text):
        found.update(HTML_ANCHOR.findall(line))
        heading = HEADING.match(line)
        if not heading:
            continue
        name = slug(heading[1])
        count = seen.get(name, 0)
        seen[name] = count + 1
        found.add(f"{name}-{count}" if count else name)
    return found


def check_anchors(errors: list[str], root: Path = ROOT) -> None:
    """Every link to `#anchor` of a markdown page lands on one of its
    headings: the page itself, or the `.md` page the link names."""
    pages = [name for name in repository_files(root) if name.endswith(".md")]
    for page in pages:
        path = root / page
        text = path.read_text(encoding="utf-8")
        for _, line in prose_lines(text):
            for target, anchor in ANCHOR_LINK.findall(CODE_SPAN.sub("", line)):
                if target and not target.endswith(".md"):
                    continue
                linked = (path.parent / unquote(target)).resolve() if target else path
                if not linked.is_file():
                    continue
                if anchor not in anchors(linked.read_text(encoding="utf-8")):
                    errors.append(
                        f"{page}: link to a missing heading: {target}#{anchor}"
                    )


def repository_path(token: str, top: set[str]) -> str | None:
    """The repository path a backticked token names, or None when it is not
    one: no `/`, a glob or a placeholder, or a first part that is not a
    top-level entry of the repository. A line suffix (`:12`) is dropped."""
    path = LINE_SUFFIX.sub("", token).rstrip("/.,")
    if "/" not in path or any(c in path for c in "*{}<>$?|"):
        return None
    return path if path.split("/", 1)[0] in top else None


def check_repo_paths(
    errors: list[str], root: Path = ROOT, generated: dict[str, str] = GENERATED_PATHS
) -> None:
    """Every backticked repository path of a markdown page exists, except in
    the dated records. A page of a sub-project (`chaos-lab/`) may also name a
    path from its own folder."""
    files = repository_files(root)
    present = set(files)
    for name in files:
        parts = name.split("/")
        present.update("/".join(parts[:end]) for end in range(1, len(parts)))
    top = {name.split("/", 1)[0] for name in files}
    named = set()
    for page in files:
        dated = page.endswith("CHANGELOG.md") or page.startswith(DATED)
        if not page.endswith(".md") or dated:
            continue
        project = page.split("/", 1)[0] + "/" if "/" in page else ""
        text = (root / page).read_text(encoding="utf-8")
        for number, line in enumerate(text.splitlines(), 1):
            for token in BACKTICKED.findall(line):
                path = repository_path(token, top)
                if path is None or path in present or project + path in present:
                    continue
                if path in generated:
                    named.add(path)
                    continue
                errors.append(f"{page}:{number}: no such repository path: {token}")
    for path in sorted(set(generated) - named):
        errors.append(
            f"scripts/check-docs.py: GENERATED_PATHS lists {path}, no page names it"
        )


def check_links(errors: list[str]) -> None:
    link_re = re.compile(r"(?<!!)\[[^]]*\]\(([^)]+)\)")
    for path in DOC_FILES:
        text = path.read_text(encoding="utf-8")
        for raw in link_re.findall(text):
            target = raw.strip().split(maxsplit=1)[0].strip("<>")
            if (
                not target
                or "{{" in target
                or "{%" in target
                or target.startswith(
                    ("#", "http://", "https://", "mailto:", "tumult://")
                )
            ):
                continue
            local = unquote(target.split("#", 1)[0])
            resolved = (path.parent / local).resolve()
            if ROOT not in resolved.parents and resolved != ROOT:
                fail(errors, path, f"link escapes the repository: {target}")
            elif not resolved.exists():
                fail(errors, path, f"broken local link: {target}")


def check_blog(errors: list[str]) -> None:
    posts = sorted((ROOT / "docs/blog").glob("[0-9][0-9]-*.md"))
    if len(posts) != 27:
        errors.append(f"docs/blog: expected 27 numbered posts, found {len(posts)}")
    index = (ROOT / "docs/blog/index.md").read_text(encoding="utf-8")
    for post in posts:
        text = post.read_text(encoding="utf-8")
        if not re.search(r"^updated: \d{4}-\d{2}-\d{2}$", text, re.M):
            fail(errors, post, "missing an `updated:` editorial review date")
        if f"({post.name})" not in index:
            fail(errors, ROOT / "docs/blog/index.md", f"missing {post.name}")

    discouraged = {
        "here's the thing": "replace canned rhetorical phrasing",
        "here’s the thing": "replace canned rhetorical phrasing",
        "here's the part": "replace canned rhetorical phrasing",
        "here’s the part": "replace canned rhetorical phrasing",
        "that's the whole point": "replace canned rhetorical phrasing",
        "that’s the whole point": "replace canned rhetorical phrasing",
        "nobody else ships": "remove unsupported competitor claim",
    }
    for post in posts:
        lowered = post.read_text(encoding="utf-8").lower()
        for phrase, message in discouraged.items():
            if phrase in lowered:
                fail(errors, post, f"{message}: {phrase!r}")


def check_mcp_inventory(errors: list[str]) -> None:
    schema_dir = ROOT / "tumult-mcp/src/handler/schema"
    source = "\n".join(
        path.read_text(encoding="utf-8") for path in schema_dir.glob("*.rs")
    )
    tools = set(re.findall(r'name\s*=\s*"(tumult_[a-z0-9_]+)"', source))
    if len(tools) != 56:
        errors.append(f"MCP schemas: expected 56 named tools, found {len(tools)}")

    output = (ROOT / "tumult-mcp/src/handler/output_schema.rs").read_text(
        encoding="utf-8"
    )
    match = re.search(r"STRUCTURED_TOOLS:\s*&\[&str\]\s*=\s*&\[(.*?)\];", output, re.S)
    structured = (
        set(re.findall(r'"(tumult_[a-z0-9_]+)"', match.group(1))) if match else set()
    )
    if len(structured) != 46:
        errors.append(
            f"structured MCP schemas: expected 46 tools, found {len(structured)}"
        )

    readme = (ROOT / "README.md").read_text(encoding="utf-8")
    documented = set(re.findall(r"`(tumult_[a-z0-9_]+)`", readme))
    missing = sorted(tools - documented)
    extra = sorted(documented - tools)
    if missing:
        errors.append(f"README MCP inventory missing: {', '.join(missing)}")
    if extra:
        errors.append(
            f"README MCP inventory contains unknown tools: {', '.join(extra)}"
        )
    if (
        "exposes 56 tools" not in readme
        or "Forty-six tools return structured content" not in readme
    ):
        errors.append("README MCP totals do not match the checked wording")


def check_stale_claims(errors: list[str]) -> None:
    active = [
        ROOT / "README.md",
        ROOT / "docs/get-started/index.md",
        ROOT / "SECURITY.md",
        ROOT / "docs/blog/index.md",
    ]
    stale = ("2.12.1", "1,026 tests", "1026 tests", "18 structured", "13-rule")
    for path in active:
        text = path.read_text(encoding="utf-8").lower()
        for phrase in stale:
            if phrase.lower() in text:
                fail(errors, path, f"stale active-document claim: {phrase!r}")


def check_homepage_claims(errors: list[str]) -> None:
    path = ROOT / "docs/index.html"
    text = path.read_text(encoding="utf-8")
    if "56 MCP" not in text:
        fail(errors, path, "homepage must state the current 56-tool MCP surface")
    banned = (
        "24 MCP",
        "13 plugin",
        "64 actions",
        "921 tests",
        "1,026 tests",
        "15 crates",
    )
    lowered = text.lower()
    for phrase in banned:
        if phrase.lower() in lowered:
            fail(errors, path, f"stale homepage claim: {phrase!r}")


def check_cli_reference_claims(errors: list[str]) -> None:
    path = ROOT / "docs/guides/cli-reference.md"
    text = path.read_text(encoding="utf-8")
    for phrase in ("24 tools", "16 tools return structuredContent"):
        if phrase in text:
            fail(errors, path, f"stale MCP surface claim: {phrase!r}")


def check_blog_tool_counts(errors: list[str]) -> None:
    # Post 17 is explicitly labeled a historical 1.0-era retrospective and
    # post 20 documents the 24-tool surface "for version 2.1.0"; both are
    # versioned historical claims, so the present-tense ban exempts them.
    exempt = {"17-tumult-1.0.md", "20-mcp-first-class.md"}
    for path in sorted((ROOT / "docs/blog").glob("[0-9][0-9]-*.md")):
        if path.name in exempt:
            continue
        text = path.read_text(encoding="utf-8")
        for phrase in ("14 MCP tools", "All 14 MCP tools"):
            if phrase in text:
                fail(errors, path, f"stale MCP tool count: {phrase!r}")


def check_mermaid_accessibility(errors: list[str]) -> None:
    for path in DOC_FILES:
        text = path.read_text(encoding="utf-8")
        for block in re.findall(r"```mermaid\s*\n(.*?)```", text, re.S):
            if "accTitle:" not in block:
                fail(errors, path, "Mermaid diagram is missing accTitle")
            if "accDescr:" not in block:
                fail(errors, path, "Mermaid diagram is missing accDescr")


API_PAGE = "docs/reference/http-api.md"
ROUTE_TABLE = "tumult-api/src/auth/route_table.rs"
ROUTE = re.compile(
    r'\(\s*"(GET|POST|PUT|PATCH|DELETE)",\s*"([^"]+)",\s*Role::(\w+),?\s*\)'
)
API_ROW = re.compile(r"^\| `(GET|POST|PUT|PATCH|DELETE) (/[^`]*)` \| (\w+) \|", re.M)
SETTINGS_PAGE = "docs/operate/daemon-settings.md"
ENTITY_PAGE = "docs/guides/entity-events.md"
TELEMETRY_PAGE = "docs/guides/telemetry-reference.md"
# Settings of one area that a page of their own lists in full.
SETTING_PAGES = {
    "KRONIKA_OTAP_": TELEMETRY_PAGE,
    "KRONIKA_GRPC_": TELEMETRY_PAGE,
    "KRONIKA_ENTITY_": ENTITY_PAGE,
}
SETTING = re.compile(r'"((?:KRONIKA|TUMULTD)_[A-Z0-9_]+)"')
DOC_SETTING = re.compile(r"`((?:KRONIKA|TUMULTD)_[A-Z0-9_]+)`")
METRIC = re.compile(r'"(tumultd_[a-z0-9_]+)"')


def read(root: Path, name: str) -> str:
    path = root / name
    return path.read_text(encoding="utf-8") if path.is_file() else ""


def check_api_reference(errors: list[str], root: Path = ROOT) -> None:
    """Every route of the route table is a row of the HTTP API page with its
    role, and every row of the page is a route of the table."""
    table = {
        (method, path): role.lower()
        for method, path, role in ROUTE.findall(read(root, ROUTE_TABLE))
    }
    rows = {
        (method, path): role
        for method, path, role in API_ROW.findall(read(root, API_PAGE))
    }
    for (method, path), role in sorted(table.items()):
        if (method, path) not in rows:
            errors.append(f"{API_PAGE}: no row for {method} {path}")
        elif rows[(method, path)] != role:
            errors.append(
                f"{API_PAGE}: {method} {path} needs the {role} role, "
                f"the page says {rows[(method, path)]}"
            )
    for method, path in sorted(rows.keys() - table.keys()):
        errors.append(f"{API_PAGE}: {method} {path} is not in {ROUTE_TABLE}")


def code_names(root: Path, pattern: re.Pattern[str], prefix: str = "") -> set[str]:
    """The names `pattern` finds in the Rust files under `prefix`."""
    names: set[str] = set()
    for name in repository_files(root):
        if name.endswith(".rs") and name.startswith(prefix):
            names.update(pattern.findall(read(root, name)))
    return names


def check_daemon_settings(errors: list[str], root: Path = ROOT) -> None:
    """Every `KRONIKA_*` and `TUMULTD_*` setting the code reads is named on
    the daemon settings page, or on the page of its area. Every one the
    settings page names is read by the code."""
    names = code_names(root, SETTING)
    for name in sorted(names):
        page = next(
            (page for start, page in SETTING_PAGES.items() if name.startswith(start)),
            SETTINGS_PAGE,
        )
        if f"`{name}`" not in read(root, page):
            errors.append(f"{page}: does not name {name}, a setting the code reads")
    for name in sorted(set(DOC_SETTING.findall(read(root, SETTINGS_PAGE))) - names):
        errors.append(f"{SETTINGS_PAGE}: names {name}, which no code reads")


def check_daemon_metrics(errors: list[str], root: Path = ROOT) -> None:
    """Every `tumultd_*` metric of the daemon is named on the daemon
    settings page, or on the entity events page for `tumultd_entity_*`."""
    for name in sorted(code_names(root, METRIC, "tumult-ingest/src/")):
        page = ENTITY_PAGE if name.startswith("tumultd_entity_") else SETTINGS_PAGE
        if f"`{name}`" not in read(root, page):
            errors.append(f"{page}: does not name the metric {name}")


POLICY_READER = "tumult-core/src/tool_policy/file.rs"
POLICY_PAGE = "docs/security/tool-policy-file.md"
POLICY_STRUCT = re.compile(r"^pub struct PolicyFile \{\n(.*?)^\}", re.M | re.S)
POLICY_FIELD = re.compile(r"^    pub (\w+):", re.M)
POLICY_SECTION = re.compile(r"^#{2,3} `(\w+)`\s*$", re.M)
POLICY_GLANCE = re.compile(r"^\| \[`(\w+)`\]\(#\1\) \|", re.M)
SHIPPED_POLICIES = "docker/policies"
TOON_BLOCK = re.compile(r"^```toon\n(.*?)^```", re.M | re.S)


def check_tool_policy_reference(errors: list[str], root: Path = ROOT) -> None:
    """The reference of the tool policy file has one section, a heading
    that is the name in backticks, and one row of the table at a glance for
    each list the reader takes, no section for a list it does not take, and
    shows each shipped policy file as it is."""
    struct = POLICY_STRUCT.search(read(root, POLICY_READER))
    if struct is None:
        errors.append(f"scripts/check-docs.py: no PolicyFile struct in {POLICY_READER}")
        return
    lists = set(POLICY_FIELD.findall(struct.group(1)))
    sections = set(POLICY_SECTION.findall(read(root, POLICY_PAGE)))
    for name in sorted(lists - sections):
        errors.append(
            f"{POLICY_PAGE}: has no section for {name},"
            " a list the reader of the tool policy takes"
        )
    for name in sorted(sections - lists):
        errors.append(
            f"{POLICY_PAGE}: has a section for {name},"
            " which the reader of the tool policy does not take"
        )
    page = read(root, POLICY_PAGE)
    for name in sorted(lists - set(POLICY_GLANCE.findall(page))):
        errors.append(
            f"{POLICY_PAGE}: has no row at a glance for {name},"
            " a list the reader of the tool policy takes"
        )
    blocks = set(TOON_BLOCK.findall(page))
    for shipped in sorted((root / SHIPPED_POLICIES).glob("*.toon")):
        if shipped.read_text(encoding="utf-8") not in blocks:
            name = shipped.relative_to(root).as_posix()
            errors.append(
                f"{POLICY_PAGE}: does not show {name} as the repository ships it"
            )


FRONT_MATTER_FIELD = re.compile(r"^(\w+):\s*[\"']?(.*?)[\"']?\s*$", re.M)


def front_matter(text: str) -> dict[str, str]:
    """The fields of the front matter of a page, or none when it has none."""
    if not text.startswith("---\n"):
        return {}
    end = text.find("\n---", 4)
    return dict(FRONT_MATTER_FIELD.findall(text[4:end])) if end > 0 else {}


def check_nav_orders(errors: list[str], root: Path = ROOT) -> None:
    """No two pages of one parent share a `nav_order`: the site would show
    them in an order of its own choosing."""
    taken: dict[tuple[str, str, float], str] = {}
    for page in repository_files(root):
        if not (page.startswith("docs/") and page.endswith(".md")):
            continue
        fields = front_matter((root / page).read_text(encoding="utf-8"))
        if "nav_order" not in fields:
            continue
        parent = fields.get("parent", "")
        order = fields["nav_order"]
        place = (fields.get("grand_parent", ""), parent, float(order))
        if place in taken:
            errors.append(
                f"{page}: nav_order {order} under {parent} is the place of"
                f" {taken[place]} already"
            )
            continue
        taken[place] = page


SCHEMA_SOURCE = "tumult-lake/src/schema/mod.rs"
SCHEMA_VERSION = re.compile(r"CURRENT_SCHEMA_VERSION: i64 = (\d+);")
# The copy an upgrade makes, `lake.duckdb.v28-to-v32.bak`, and its error.
UPGRADE = re.compile(r"\bv\d+-to-v(\d+)\b|\bfrom schema v\d+ to v(\d+)\b")
DIAGRAM_SCHEMA = re.compile(r"\bschema v(\d+)\b")


def check_lake_version(errors: list[str], root: Path = ROOT) -> None:
    """The pages and the diagram sources name the upgrade of this build:
    each upgrade copy or upgrade error goes to the current schema version,
    and a diagram shows the lake at that version. Dated records keep the
    versions of their day."""
    found = SCHEMA_VERSION.search(read(root, SCHEMA_SOURCE))
    if not found:
        errors.append(
            f"{SCHEMA_SOURCE}: no CURRENT_SCHEMA_VERSION to check the docs against"
        )
        return
    current = found[1]
    for page in repository_files(root):
        diagram = page.startswith("docs/images/") and page.endswith(".json")
        active = page.endswith(".md") or page == "docs/index.html" or diagram
        if not active or page.endswith("CHANGELOG.md") or page.startswith(DATED):
            continue
        text = (root / page).read_text(encoding="utf-8")
        for number, line in enumerate(text.splitlines(), 1):
            for upgrade in UPGRADE.finditer(line):
                target = upgrade[1] or upgrade[2]
                if target != current:
                    errors.append(
                        f"{page}:{number}: names the upgrade to schema v{target},"
                        f" but this build upgrades a lake to v{current}"
                    )
            if not diagram:
                continue
            for version in DIAGRAM_SCHEMA.findall(line):
                if version != current:
                    errors.append(
                        f"{page}:{number}: says schema v{version}, but this build"
                        f" writes v{current}"
                    )


EXPORTS_PAGE = "docs/guides/dora-exports.md"
OSCAL_PROP = re.compile(r'Property::tumult\(\s*"([a-z0-9-]+)"')


def check_oscal_props(errors: list[str], root: Path = ROOT) -> None:
    """The props table of the exports page names every prop of Tumult that
    the OSCAL exports write."""
    page = read(root, EXPORTS_PAGE)
    start = page.find("\n## Props of Tumult\n")
    end = page.find("\n## ", start + 1)
    table = page[start:end] if start >= 0 else ""
    named = set(BACKTICKED.findall(table))
    for name in sorted(code_names(root, OSCAL_PROP, "tumult-compliance/src/") - named):
        errors.append(
            f"{EXPORTS_PAGE}: the props table does not name {name}, a prop the"
            " OSCAL exports write"
        )


CI_README = "deploy/ci/README.md"
CI_SECRET = re.compile(r"\bsecrets\.([A-Z0-9_]+)")


def prerequisites(text: str) -> str:
    """The list under `Prerequisites:`: its items and their wrapped lines."""
    lines = text.splitlines()
    if "Prerequisites:" not in lines:
        return ""
    block = []
    for line in lines[lines.index("Prerequisites:") + 1 :]:
        if line and not line.startswith(("- ", "  ")):
            break
        block.append(line)
    return "\n".join(block)


def check_ci_prerequisites(errors: list[str], root: Path = ROOT) -> None:
    """The prerequisites of the CI templates name every secret a template
    reads, so a reader who sets up the list has every job working."""
    listed = prerequisites(read(root, CI_README))
    for page in repository_files(root):
        if not (page.startswith("deploy/ci/") and page.endswith(".yml")):
            continue
        for name in sorted(set(CI_SECRET.findall(read(root, page)))):
            if f"`{name}`" not in listed:
                errors.append(
                    f"{CI_README}: the prerequisites do not name {name}, a secret"
                    f" of {page}"
                )


# Claims the review of 3.0.10 found wrong: the page, the words, and what
# the code does instead. A page that says them again fails.
WRONG_CLAIMS = (
    (
        "README.md",
        "A run from the CLI or the MCP server asks no one",
        "over HTTP an agent asks the daemon, and a person approves; only the"
        " CLI and the MCP server over stdio ask no one",
    ),
    (
        "docs/index.html",
        "<p>A risky run you start in Krönika waits",
        "a risky run an agent asks for over HTTP waits too",
    ),
    (
        "docs/architecture/runs-and-approvals.md",
        "in one write",
        "the worker stores the run rows, then the final state: two commits",
    ),
    (
        "docs/guides/scheduling.md",
        "The others are the GameDay campaign, the approval sweep and the"
        " recovery at start",
        "the approval sweep and the recovery at start start no run",
    ),
    (
        "docs/guides/how-a-run-starts.md",
        "| A schedule, a daemon GameDay | The daemon |",
        "an operator starts a GameDay campaign, and the daemon starts its"
        " experiments",
    ),
    (
        "docs/guides/how-a-run-starts.md",
        "It writes draft files and runs nothing",
        "tumult recommend prints its drafts; only --generate-experiments"
        " writes files",
    ),
    (
        "docs/guides/how-a-run-starts.md",
        "| `tumult run` with `TUMULT_DAEMON_URL`, a script with the operator role |",
        "tumult gameday run and the MCP server send their journals there too",
    ),
    (
        "docs/guides/how-a-run-starts.md",
        "`experiments` and `activity_results` from `tumult store export`",
        "tumult import also reads the load results, the probe samples, the run"
        " roots and the version history",
    ),
    (
        "docs/guides/how-a-run-starts.md",
        "| A draft in `manual_experiments`, written by the MCP server |",
        "the MCP server cannot write the lake while tumultd holds it",
    ),
    (
        "docs/guides/execution-flow.md",
        "from Kronika or the API",
        "the name is Krönika",
    ),
    (
        EXPORTS_PAGE,
        "With `year`, the view keeps the evidence of that calendar year and is"
        " scored at its end",
        "the running year is scored now, so its file changes with each download",
    ),
    (
        EXPORTS_PAGE,
        "open **Scores**, then **DORA and maturity**. The links",
        "the side bar has a DORA entry that opens the view",
    ),
    (
        "docs/guides/cli-reference.md",
        "`full` (every row of the full framework)",
        "the full profile leaves out the rows that need a flag or bind a"
        " microenterprise only",
    ),
    (
        "docs/guides/cli-reference.md",
        "or import the register you file |",
        "tumult roi also reconciles the register",
    ),
    (
        "docs/guides/dora-score.md",
        "Tumult links each row to the law it reads",
        "only the exports link the article and the paragraph; the DORA view"
        " links the whole act",
    ),
    (
        "docs/guides/dora-score.md",
        "(payment services), or `payment-services` or `supporting-function`",
        "payment-services is eba_TA:x28, which Annex II lists for credit"
        " institutions only",
    ),
    (
        "docs/reference/star-map-mapping.md",
        "or a register of information file",
        "Tumult imports the register of information an entity files",
    ),
)


def check_wrong_claims(
    errors: list[str],
    root: Path = ROOT,
    claims: tuple[tuple[str, str, str], ...] = WRONG_CLAIMS,
) -> None:
    """No page says a claim of `claims` again, also across a line break."""
    for page, words, fact in claims:
        if not (root / page).is_file():
            errors.append(
                f"scripts/check-docs.py: WRONG_CLAIMS names {page}, which is not there"
            )
            continue
        text = " ".join(read(root, page).split())
        if words in text:
            errors.append(f"{page}: says {words!r}, but {fact}")


# Every person of the demo signs in with DEMO_PASSWORD, which is admin. The
# passwords of an older demo, by their key in .env or by value.
OLD_DEMO_PASSWORD = re.compile(
    r"LAB_LEARNER_PASSWORD|LAB_REVIEWER_PASSWORD|DEMO_SECOND_ADMIN_PASSWORD"
    r"|demo-bob-[a-z-]+"
)
# What names them on purpose: the records of the past, the start script, which
# says that they are not read any more, and its test and the ones of this check.
MAY_NAME_THEM = (
    "CHANGELOG.md",
    *DATED,
    "docs/security/upgrade-to-",
    "scripts/check-docs.py",
    "scripts/demo-up.sh",
    "scripts/test-check-docs.py",
    "scripts/test-distribution.py",
)
# The pages and the files of the demo, the Tour and the labs.
DEMO_PAGES = (
    "README.md",
    ".env.example",
    "Makefile",
    "install.sh",
    "chaos-lab/",
    "demo/",
    "docker/",
    "docs/get-started/",
    "docs/guides/platform-walkthrough.md",
    "docs/sli-to-dora/",
    "dr-lab/",
    "labs/",
    "perf-lab/",
    "resilience-lab/",
)
# A server of your own keeps the strict rules.
OWN_SERVER = "docs/get-started/your-own-server.md"
# What a page says about a random, a one-time or a changed password.
OTHER_SIGN_IN = re.compile(
    r"KRONIKA_BOOTSTRAP_ADMIN_PASSWORD(?!: \$\{DEMO_PASSWORD:-admin\})"
    r"|one-time password"
    r"|password that `?make demo"
    r"|(?<!DEMO_)password of `?\.env"
    r"|first sign-in asks",
    re.IGNORECASE,
)


def check_demo_sign_in(errors: list[str], root: Path = ROOT) -> None:
    """Nothing names an old password of the demo, and no page of the demo
    says that its sign-in needs another one than DEMO_PASSWORD, also across a
    line break."""
    for name in repository_files(root):
        if name.startswith(MAY_NAME_THEM) or name.endswith((".png", ".lock")):
            continue
        try:
            text = " ".join(read(root, name).split())
        except UnicodeDecodeError:
            continue
        old = OLD_DEMO_PASSWORD.search(text)
        if old:
            errors.append(
                f"{name}: names {old[0]}, a password the demo no longer has;"
                " every person signs in with DEMO_PASSWORD"
            )
            continue
        if not name.startswith(DEMO_PAGES) or name == OWN_SERVER:
            continue
        other = OTHER_SIGN_IN.search(text)
        if other:
            errors.append(
                f"{name}: says {other[0]!r}, but every person of the demo signs"
                " in with DEMO_PASSWORD, which is admin, and changes nothing"
            )


LAB_TABLE = "labs/labs.json"
LABS_COMPOSE = "docker/docker-compose.labs.yml"
LABS_APP = "labs/engine/labs_app.py"
# The labs that also run alone: the compose file and the service of each.
LABS_ALONE = {"chaos": ("chaos-lab/docker-compose.yml", "lab")}
LAB_TABLE_HEAD = "| Lab | What it teaches |"
LAB_TITLE = re.compile(r'"([\w-]+)": Lab\(\s*path="[^"]*",\s*title="([^"]+)"')
LOOPBACK_PORT = re.compile(r"127\.0\.0\.1:(?:\$\{\w+:-)?(\d+)\}?:\d+")
LAB_ADDRESS = re.compile(r"`(127\.0\.0\.1:\d+(?:/[\w/-]*)?)`")
LAB_ID = re.compile(r"`LAB=([\w-]+)`")
LABS_TABLE_NAME = "README.md: the learn labs table"


def compose_port(text: str, service: str) -> str | None:
    """The port a service of a compose file publishes on 127.0.0.1, with the
    default of a `${VAR:-port}`; None when it publishes none."""
    block = re.search(
        rf"^  {re.escape(service)}:\n((?:    .*\n|[ \t]*\n)*)", text, re.M
    )
    port = LOOPBACK_PORT.search(block[1]) if block else None
    return port[1] if port else None


def lab_rows(section: str) -> dict[str, list[str]] | None:
    """The cells of each row of the table of the labs, by the id of its
    `LAB=` cell; None when the section has no such table."""
    lines = section.splitlines()
    heads = [n for n, line in enumerate(lines) if line.startswith(LAB_TABLE_HEAD)]
    if not heads:
        return None
    rows: dict[str, list[str]] = {}
    for line in lines[heads[0] + 2 :]:
        if not line.startswith("|"):
            break
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        found = LAB_ID.search(line)
        rows[found[1] if found else cells[0]] = cells
    return rows


def published(errors: list[str], root: Path, compose: str, service: str) -> str | None:
    """The loopback port of a service, or None with an error."""
    port = compose_port(read(root, compose), service)
    if port is None:
        errors.append(
            f"{compose}: the service {service} publishes no port on 127.0.0.1"
        )
    return port


def lab_addresses(errors: list[str], root: Path, lab: dict) -> set[str]:
    """The addresses of a lab: its path in the labs shell, and the port of
    the lab alone when it also runs alone."""
    found = set()
    port = published(errors, root, LABS_COMPOSE, "labs")
    if port:
        found.add(f"127.0.0.1:{port}/{lab['path']}/")
    if lab["id"] not in LABS_ALONE:
        return found
    alone = published(errors, root, *LABS_ALONE[lab["id"]])
    if alone:
        found.add(f"127.0.0.1:{alone}")
    return found


def check_lab_row(
    errors: list[str], root: Path, lab: dict, cells: list[str], titles: dict[str, str]
) -> None:
    """One row of the table of the labs against the lab table, the labs
    shell and the compose files."""
    lab_id, where = lab["id"], LABS_TABLE_NAME
    title = titles.get(lab_id)
    if title is None:
        errors.append(f"{LABS_APP}: HOSTED has no title for the lab {lab_id}")
    elif cells[0] != title:
        errors.append(
            f"{where} calls the lab {lab_id} {cells[0]}, the labs shell calls it {title}"
        )
    expected = lab_addresses(errors, root, lab)
    given = set(LAB_ADDRESS.findall(cells[2]))
    for address in sorted(expected - given):
        errors.append(f"{where} does not give the lab {lab_id} its address {address}")
    for address in sorted(given - expected):
        errors.append(
            f"{where} gives the lab {lab_id} the address {address},"
            " which is not one of that lab"
        )
    targets = BACKTICKED.findall(cells[-1])
    if sorted(targets) != sorted(lab["services"]):
        errors.append(
            f"{where} gives the lab {lab_id} the targets {', '.join(targets) or 'none'},"
            f" {LAB_TABLE} gives it {', '.join(lab['services']) or 'none'}"
        )
    for used in lab.get("uses", []):
        name = titles.get(used, used)
        if name not in cells[-1]:
            errors.append(
                f"{where} does not say that the lab {lab_id} uses the targets of"
                f" the {name}"
            )


def check_lab_table(errors: list[str], root: Path = ROOT) -> None:
    """The table of the labs in the section Learn labs of the README has a
    row for each lab of labs/labs.json, with the title the labs shell gives
    it, the addresses the compose files publish and the targets of the lab
    table, and no row for a lab the table does not have."""
    section = re.search(
        r"^## Learn labs\n(.*?)(?=^## |\Z)", read(root, "README.md"), re.M | re.S
    )
    rows = lab_rows(section[1]) if section else None
    if rows is None:
        errors.append("README.md: the section Learn labs has no table of the labs")
        return
    labs = json.loads(read(root, LAB_TABLE))["labs"]
    titles = dict(LAB_TITLE.findall(read(root, LABS_APP)))
    for lab in labs:
        if lab["id"] not in rows:
            errors.append(
                f"{LABS_TABLE_NAME} has no row for the lab {lab['id']} of {LAB_TABLE}"
            )
            continue
        check_lab_row(errors, root, lab, rows[lab["id"]], titles)
    known = {lab["id"] for lab in labs}
    for lab_id in sorted(rows.keys() - known):
        errors.append(
            f"{LABS_TABLE_NAME} has a row for the lab {lab_id},"
            f" which {LAB_TABLE} does not have"
        )


def main() -> int:
    errors: list[str] = []
    check_links(errors)
    check_blog(errors)
    check_mcp_inventory(errors)
    check_stale_claims(errors)
    check_homepage_claims(errors)
    check_cli_reference_claims(errors)
    check_blog_tool_counts(errors)
    check_mermaid_accessibility(errors)
    check_anchors(errors)
    check_repo_paths(errors)
    check_api_reference(errors)
    check_daemon_settings(errors)
    check_daemon_metrics(errors)
    check_tool_policy_reference(errors)
    check_nav_orders(errors)
    check_lake_version(errors)
    check_oscal_props(errors)
    check_ci_prerequisites(errors)
    check_wrong_claims(errors)
    check_lab_table(errors)
    check_demo_sign_in(errors)
    if errors:
        print("Documentation checks failed:", file=sys.stderr)
        for error in errors:
            print(f"- {error}", file=sys.stderr)
        return 1
    print(
        "Documentation checks passed: local links and anchors, repository paths,"
        " 27-post index, MCP inventory, API routes, daemon settings and metrics,"
        " the lists of the tool policy file, nav orders, lake version, OSCAL props,"
        " CI prerequisites, wrong claims, the table of the learn labs, the sign-in"
        " of the demo."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
