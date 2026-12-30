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
    def test_pushes_only_filter_mac_against_last_successful_main(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        step = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[0]
        self.assertIn("if: github.event_name == 'pull_request' || steps.baseline.outputs.sha != ''", step)
        self.assertIn("branch=main&event=push&status=success", workflow)
        self.assertIn("BASE: ${{ github.event.pull_request.base.sha || steps.baseline.outputs.sha }}", step)
        self.assertNotIn("github.event.before", step)

    def test_browser_exclusions_use_real_git_paths(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        script = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[1]
        script = "unchanged() {" + script.split("unchanged() {", 1)[1].split("\n  ui-source:", 1)[0]
        script = script.replace('"$BASE" HEAD', "--cached")
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                return subprocess.check_output(["git", *args], cwd=folder, text=True).strip()

            git("init", "-q")
            output = Path(folder) / "outputs"
            for path, skip, mac, native in (
                ("SETUP.md", True, False, False),
                ("docs/how/to.md", True, False, False),
                ("services/feedback/a.js", True, False, False),
                ("src/lib.rs", False, True, False),
                ("unknown", False, False, False),
                ("src/browser/history.rs", False, True, False),
                ("src/ui/internal/settings/shell.rs", False, True, False),
                ("src/app/profile_actions.rs", False, True, False),
                ("src/platform/linux/menu.rs", False, False, False),
                ("src/platform/macos/menu.rs", False, True, False),
                ("crates/elaris-ui-gpu/src/lib.rs", False, True, False),
                ("vendor/winit/src/lib.rs", False, True, False),
                ("bridge/README.md", False, False, False),
                ("bridge/patches/native-dependencies.patch", False, True, True),
                ("Cargo.lock", False, True, True),
                ("vendor/ladybird", False, True, True),
                ("src/engine/runtime.rs", False, True, True),
                ("src/app/window.rs", False, True, False),
            ):
                file = Path(folder) / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text("fixture")
                git("add", path)
                output.write_text("")
                subprocess.run(["bash", "-euc", script], cwd=folder, check=True,
                               env={**os.environ, "GITHUB_EVENT_NAME": "pull_request", "GITHUB_OUTPUT": str(output)})
                self.assertEqual("skip-browser=true" in output.read_text(), skip, path)
                self.assertEqual("skip-macos=true" not in output.read_text(), mac, path)
                self.assertEqual("skip-native=true" not in output.read_text(), native, path)
                git("rm", "--cached", path)

    def test_mac_gate_only_accepts_an_intentional_skip(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        gate = textwrap.dedent(workflow.split("  gate:\n")[1].split("        run: |\n")[1])
        for result, skip, passed in (("success", "", True), ("skipped", "true", True),
                                     ("skipped", "", False), ("failure", "true", False), ("cancelled", "", False)):
            env = dict.fromkeys(("CHANGES", "SOURCE", "PLATFORMS", "TESTS", "UPDATER"), "success")
            check = subprocess.run(["bash", "-ec", gate], env={**os.environ, **env, "MACOS": result, "SKIP_MACOS": skip})
            self.assertEqual(check.returncode == 0, passed, result)

    def test_shallow_comparison_and_unavailable_base(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        script = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[1]
        script = textwrap.dedent(script.split("\n  ui-source:", 1)[0])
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
            def changes(commit, touched, event="pull_request"):
                output = Path(folder) / "output"
                output.write_text("")
                subprocess.run(["bash", "-euc", git + script], cwd=folder, check=True, capture_output=True,
                               env={**os.environ, "BASE": commit, "AVAILABLE": base, "TOUCHED": touched,
                                    "GITHUB_EVENT_NAME": event, "GITHUB_OUTPUT": str(output)})
                return set(output.read_text().splitlines())

            self.assertEqual(changes(base, "."), {"skip-bridge=true", "skip-updater=true", "skip-framework=true",
                                                  "skip-macos=true", "skip-native=true"})
            self.assertEqual(changes(base, ".", "push"), {"skip-macos=true", "skip-native=true"})
            self.assertEqual(changes(base, "bridge", "push"), set())
            for item in ("src/platform/macos/Gallery.swift", "elaris"):
                self.assertNotIn("skip-framework=true", changes(base, item))
            for missing in ("0" * 40, "", "a" * 40):
                self.assertEqual(changes(missing, "."), set())
