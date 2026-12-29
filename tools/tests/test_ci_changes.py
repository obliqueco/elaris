import os
import shutil
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest.mock import patch

from tools.elaris_cli import version


ROOT = Path(__file__).resolve().parents[2]


class WorkspaceLockfileTests(unittest.TestCase):
    def test_workflows_only_update_cargo_for_a_version_mismatch(self):
        for workflow in ("ci", "ladybird-bridge-linux", "ladybird-bridge-macos", "release"):
            source = (ROOT / f".github/workflows/{workflow}.yml").read_text()
            self.assertIn("sync_workspace_lockfile()", source)
            self.assertNotIn("update --workspace", source)
        with tempfile.TemporaryDirectory() as folder, patch.object(version.subprocess, "run") as update:
            root = Path(folder)
            (root / "Cargo.toml").write_text('[workspace.package]\nversion = "1.2.3"\n')
            with patch.object(version, "ROOT", root):
                for pinned in ("1.2.3", "1.2.2"):
                    (root / "Cargo.lock").write_text(f'[[package]]\nname = "elaris"\nversion = "{pinned}"\n')
                    version.sync_workspace_lockfile()
                    if pinned == "1.2.3":
                        update.assert_not_called()
                update.assert_called_once_with(["cargo", "update", "--workspace"], cwd=root, check=True)


@unittest.skipUnless(shutil.which("bash"), "requires bash")
class ChangedPathsTests(unittest.TestCase):
    def test_only_pull_requests_can_skip_checks(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        step = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[0]
        self.assertIn("        if: github.event_name == 'pull_request'\n", step)
        self.assertIn("BASE: ${{ github.event.pull_request.base.sha }}", step)
        self.assertNotIn("github.event.before", step)

    def test_browser_exclusions_use_real_git_paths(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        script = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[1]
        script = "unchanged() {" + script.split("unchanged() {", 1)[1].split("\n      #", 1)[0]
        script = script.replace('"$BASE" HEAD', "--cached")
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                return subprocess.check_output(["git", *args], cwd=folder, text=True).strip()

            git("init", "-q")
            output = Path(folder) / "outputs"
            for path, skip in (("SETUP.md", True), ("docs/how/to.md", True), ("services/feedback/a.js", True),
                               ("src/lib.rs", False), ("unknown", False)):
                file = Path(folder) / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.touch()
                git("add", path)
                output.write_text("")
                subprocess.run(["bash", "-euc", script], cwd=folder, check=True,
                               env={**os.environ, "GITHUB_OUTPUT": str(output)})
                self.assertEqual("skip-browser=true" in output.read_text(), skip, path)
                git("rm", "--cached", path)

    def test_shallow_comparison_and_unavailable_base(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        script = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[1]
        script = textwrap.dedent(script.split("\n      #", 1)[0])
        git = """
        git() {
            case "$1" in
              cat-file) return 1 ;;
              fetch) [[ "$*" == "fetch --no-tags --no-recurse-submodules --depth=1 origin $AVAILABLE" ]] || return 1
                     fetched=true ;;
              diff) [[ "$fetched" == true && "$4" == "$BASE" && "$5" == HEAD ]] || exit 2
                    [[ " $* " != *" $TOUCHED "* ]] ;;
              *) exit 3 ;;
            esac
        }
        """
        base = "b" * 40
        with tempfile.TemporaryDirectory() as folder:
            def changes(commit, touched):
                output = Path(folder) / "output"
                output.write_text("")
                subprocess.run(["bash", "-euc", git + script], cwd=folder, check=True, capture_output=True,
                               env={**os.environ, "BASE": commit, "AVAILABLE": base, "TOUCHED": touched,
                                    "GITHUB_OUTPUT": str(output)})
                return set(output.read_text().splitlines())

            self.assertEqual(changes(base, "."), {"skip-bridge=true", "skip-updater=true", "skip-framework=true"})
            for item in ("src/platform/macos/Gallery.swift", "elaris"):
                self.assertNotIn("skip-framework=true", changes(base, item))
            for missing in ("0" * 40, "", "a" * 40):
                self.assertEqual(changes(missing, "."), set())
