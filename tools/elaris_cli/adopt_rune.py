"""Port a commit from upstream Rune into Elaris UI, keeping its author."""

import argparse
import re
import subprocess
from typing import List, Tuple

from . import ui
from .common import ROOT

RUNE_URL = "https://github.com/anomalyco/rune.git"
CRATES = "core|edit|gpu|highlights|image|kit|media|motion|spell|staging|taffy|text"
# Upstream paths Elaris UI carries, with the prefix they were imported under.
PATH_RULES: Tuple[Tuple[str, str], ...] = (
    ("crates/rune-theme-opencode/", "crates/elaris-ui-theme-opencode/"),
    ("themes/opencode/", "crates/elaris-ui-theme-opencode/"),
    ("crates/rune-fx/", "crates/elaris-ui-gpu/tests/fixtures/rune-fx/"),
    ("crates/rune-light/", "crates/elaris-ui-gpu/tests/fixtures/rune-light/"),
    ("crates/rune-", "crates/elaris-ui-"),
    ("crates/rune/", "crates/elaris-ui/"),
    ("crates/procwatch/", "crates/procwatch/"),
    ("vendor/", "vendor/"),
    ("scripts/", "scripts/"),
)
# Imported once and since removed because Elaris does not use them. Upstream changes to them are dropped.
REMOVED = (
    "crates/elaris-ui/examples/cpu_vs_software_gpu_bench/",
    "crates/elaris-ui-mermaid/",
    "crates/elaris-ui-kit/assets/math/",
    "crates/elaris-ui-kit/build.rs",
    "crates/elaris-ui-kit/examples/layout_text_cost/",
    "crates/elaris-ui-kit/examples/markdown_large_bench/",
    "crates/elaris-ui-kit/src/chart/",
    "crates/elaris-ui-kit/src/diff/",
    "crates/elaris-ui-kit/src/line_selection.rs",
    "crates/elaris-ui-kit/src/markdown",
    "crates/elaris-ui-kit/src/math",
    "crates/elaris-ui-kit/src/mermaid",
    "crates/elaris-ui-kit/src/notes",
    "crates/elaris-ui-kit/tests/golden/",
    "crates/elaris-ui-kit/tests/integration/diff",
    "crates/elaris-ui-kit/tests/markdown",
    "crates/elaris-ui-kit/tests/mermaid",
    "crates/elaris-ui-kit/tests/a11y/docs.rs",
    "crates/elaris-ui-core/src/task/web.rs",
    "crates/elaris-ui-image/src/animated/web.rs",
    "crates/elaris-ui-image/src/from_url.js",
    "crates/elaris-ui-image/src/from_url.test.mjs",
    "crates/elaris-ui-media/src/video/web",
    "crates/elaris-ui-spell/src/web.",
    "crates/elaris-ui-text/src/fonts/platform_",
    "crates/elaris-ui-text/src/raster/browser_platform.js",
    "crates/elaris-ui-text/src/segmenter/web.",
    "crates/elaris-ui/src/app/web_island.rs",
    "crates/elaris-ui/src/clipboard/web",
    "crates/elaris-ui/src/input/cursor/web.rs",
    "crates/elaris-ui/src/platform/gl_links",
    "crates/elaris-ui/src/platform/web",
    "crates/elaris-ui/src/print/web.rs",
    "crates/elaris-ui/src/render/webgl_shader_tests.rs",
    "crates/elaris-ui/src/render/wgsl_minify.rs",
    "crates/elaris-ui/src/runtime/web/runtime",
    "crates/elaris-ui/src/runtime/web/a11y/schedule",
    "crates/elaris-ui-core/src/prefs/store.rs",
    "crates/elaris-ui-core/src/time/page_clock",
    "scripts/web-build.sh",
)
# These directories also contain supported files, including new upstream additions.
REMOVED_FILES = {
    "crates/elaris-ui-kit/tests/rest_memory.rs",
    *(f"crates/elaris-ui-kit/tests/a11y/golden/{name}.json" for name in (
        "charts", "diff", "markdown", "mermaid", "notes",
    )),
    *(f"crates/elaris-ui/examples/{name}" for name in """
        cache_pan_zoom.rs canvas_input.rs custom_titlebar.rs dock_menu_probe.rs effect_damage_cost.rs
        effect_warm_bench.rs embed_cost.rs expressive_press.json expressive_press.rs gpu_springs.rs
        growth_reorder.rs hold_layout.rs interaction_cost.rs keep_stuck.rs live_resize_check.rs
        long_note.rs matched_zoom.rs material_check.rs menu_probe.rs one_snap.rs one_snap_proof.rs
        overlay_hud_cost.rs pacing.rs pacing_overlay.rs pinch_bench.rs popup_menu.rs rewind_cost.rs
        scroll_anchor.rs scroll_commits.rs scroll_keys.rs shortcut_probe.rs slow_click.json
        slow_click.rs spaces_probe.rs sticky-collapse.json sticky.json sticky.rs taffy_adapter_bench.rs
        text_coverage.rs text_glide.rs tree_swap.rs upload_bench.rs window-panel.rs window_resize.rs
        window_scroll_cost.rs zoom_sweep.rs
    """.split()),
    *(f"crates/elaris-ui-kit/examples/{name}" for name in """
        diff.rs diff_scrolled.json glyphs.rs markdown_math.rs markdown_resize.rs mermaid_snap.rs
        number_field.rs scroll_bench.rs scroll_x.json scroll_x.rs shortcut_recorder.rs tab_strip.rs
    """.split()),
}
# Lower-case identifiers only: `RUNE_*` variables, `rune_compositor` and similar names stay as they were imported.
TEXT_RULES: Tuple[Tuple["re.Pattern[str]", str], ...] = (
    (re.compile(r"\brune-theme-opencode\b"), "elaris-ui-theme-opencode"),
    (re.compile(rf"\brune-({CRATES})\b"), r"elaris-ui-\1"),
    (re.compile(rf"\brune_({CRATES})\b"), r"elaris_ui_\1"),
    (re.compile(r"\brune::"), "elaris_ui::"),
)


def map_path(path: str) -> str:
    """The Elaris path of an upstream path, or "" when Elaris UI does not carry it."""
    for old, new in PATH_RULES:
        if path.startswith(old):
            mapped = new + path[len(old) :]
            return "" if mapped in REMOVED_FILES or mapped.startswith(REMOVED) else mapped
    return ""


def rewrite_text(line: str) -> str:
    for pattern, replacement in TEXT_RULES:
        line = pattern.sub(replacement, line)
    return line


def rewrite_section(section: List[str]) -> List[str]:
    """Rename the files and identifiers in one `diff --git` section; empty when its files are not carried."""
    header = re.match(r"diff --git a/(\S+) b/(\S+)", section[0])
    old, new = (map_path(path) for path in header.groups()) if header else ("", "")
    if not old or not new:
        return []
    out = [f"diff --git a/{old} b/{new}\n"]
    in_hunk = False
    for line in section[1:]:
        if line.startswith("@@"):
            in_hunk = True
        if in_hunk:
            out.append(rewrite_text(line) if line[:1] in {" ", "+", "-", "@"} else line)
            continue
        marker = next(
            (prefix for prefix in ("--- ", "+++ ", "rename from ", "rename to ", "copy from ", "copy to ")
             if line.startswith(prefix)),
            "",
        )
        if not marker:
            out.append(line)
            continue
        path = line[len(marker):].removesuffix("\n")
        newline = "\n" if line.endswith("\n") else ""
        if path == "/dev/null":
            mapped = path
        else:
            side = path[:2] if marker in ("--- ", "+++ ") and path.startswith(("a/", "b/")) else ""
            mapped = map_path(path[len(side):])
            if not mapped:
                return []
            mapped = side + mapped
        out.append(f"{marker}{mapped}{newline}")
    return out


def rewrite_patch(patch: str) -> str:
    """Rewrite a `git format-patch` mail for Elaris UI's crate names and paths, dropping files it does not carry."""
    lines = patch.splitlines(keepends=True)
    starts = [i for i, line in enumerate(lines) if line.startswith("diff --git ")]
    if not starts:
        return ""
    trailer: List[str] = []
    signature = max((i for i, line in enumerate(lines) if line == "-- \n"), default=-1)
    if signature > starts[0]:
        trailer = lines[signature:]
        lines = lines[:signature]
    sections = [lines[a:b] for a, b in zip(starts, starts[1:] + [len(lines)])]
    kept = [rewritten for section in sections if (rewritten := rewrite_section(section))]
    if not kept:
        return ""
    return "".join(lines[: starts[0]]) + "".join("".join(section) for section in kept) + "".join(trailer)


def git(*command: str, stdin: str = "", check: bool = True) -> subprocess.CompletedProcess:
    result = subprocess.run(
        ("git", *command), cwd=ROOT, input=stdin, capture_output=True, text=True, check=False
    )
    if check and result.returncode:
        raise SystemExit(f"elaris: git {' '.join(command)} failed:\n{(result.stderr or result.stdout).strip()}")
    return result


def adopt(args: argparse.Namespace) -> None:
    if not args.check and git("status", "--porcelain", "--untracked-files=no").stdout.strip():
        raise SystemExit("elaris: commit or stash your changes first; the patch is applied as a commit")
    rows = []
    for ref in args.commits:
        git("fetch", "--quiet", args.repo, ref)
        sha = git("rev-parse", "FETCH_HEAD").stdout.strip()
        if len(git("rev-list", "--parents", "-n1", sha).stdout.split()) > 2:
            raise SystemExit(f"elaris: {sha[:9]} is a merge commit; port the commits it merged instead")
        patch = rewrite_patch(git("format-patch", "-1", "--stdout", sha).stdout)
        if not patch:
            raise SystemExit(f"elaris: {sha[:9]} changes no files Elaris UI carries")
        if args.check:
            result = git("apply", "--check", "--3way", stdin=patch, check=False)
            if result.returncode:
                ui.warning(f"{sha[:9]} does not apply cleanly:\n{result.stderr.strip()}")
            else:
                ui.success(f"{sha[:9]} applies")
            continue
        applied = git("am", "-3", stdin=patch, check=False)
        if applied.returncode:
            raise SystemExit(
                f"elaris: {sha[:9]} did not apply cleanly.\n{applied.stdout.strip()}\n"
                "Resolve the conflicts, then `git add` and `git am --continue` (or `git am --abort`), "
                "and add the trailer with `git commit --amend --trailer 'Rune-Commit: " + sha + "'`."
            )
        git("commit", "--amend", "--no-edit", "--trailer", f"Rune-Commit: {sha}")
        subject = git("log", "-1", "--format=%s").stdout.strip()
        rows.append(f"| {git('log', '-1', '--format=%as').stdout.strip()} | `{sha[:9]}` | {subject} | `{git('rev-parse', '--short', 'HEAD').stdout.strip()}` |")
        ui.success(f"Ported {sha[:9]}: {subject}")
    if rows:
        print("\nAdd to the adoption table in docs/ElarisUI.md, then review the diff before building:\n")
        print("\n".join(rows))


def register_commands(commands) -> None:
    command = commands.add_parser("adopt-rune", help="Port upstream Rune commits, keeping authorship")
    command.add_argument("commits", nargs="+", metavar="COMMIT", help="Upstream commit to port (full or abbreviated SHA)")
    command.add_argument("--repo", default=RUNE_URL, help="Rune repository URL or path (default: upstream)")
    command.add_argument("--check", action="store_true", help="Only report whether each patch applies; commit nothing")
    command.set_defaults(handler=adopt)
