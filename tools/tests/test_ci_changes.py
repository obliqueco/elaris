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
        for workflow in ("ci", "ladybird-bridge-linux", "ladybird-bridge-macos", "ladybird-bridge-windows", "release"):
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
    def test_main_uses_last_successful_baseline(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        step = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[0]
        self.assertIn("if: github.event_name == 'pull_request' || github.event_name == 'push'", step)
        self.assertIn("branch=main&event=push&status=success", workflow)
        self.assertIn("BASE: ${{ github.event.pull_request.base.sha || steps.baseline.outputs.sha || (github.ref != 'refs/heads/main' && github.event.before) }}", step)

    def test_browser_exclusions_use_real_git_paths(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        script = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[1]
        script = "unchanged() {" + script.split("unchanged() {", 1)[1].split("\n  codeql:", 1)[0]
        script = script.replace('"$BASE" HEAD', "--cached")
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                return subprocess.check_output(["git", *args], cwd=folder, text=True).strip()

            git("init", "-q")
            output = Path(folder) / "outputs"
            for path, skip, mac, native, windows, windows_native in (
                (".agents/skills/elaris-ui/SKILL.md", True, False, False, False, False),
                (".agents/skills/elaris-ui/agents/openai.yaml", True, False, False, False, False),
                (".agents/skills/elaris-ui/scripts/check.py", False, False, False, False, False),
                (".agents/skills/elaris-ui/action.yaml", False, False, False, False, False),
                (".github/workflows/codeql.yml", False, False, False, False, False),
                ("SETUP.md", True, False, False, False, False),
                ("docs/how/to.md", True, False, False, False, False),
                ("services/feedback/a.js", True, False, False, False, False),
                ("src/platform/windows/mod.rs", False, False, False, True, True),
                ("crates/elaris-ui/src/platform/win32/taskbar.rs", False, False, False, True, False),
                ("packaging/windows/honey.ico", False, False, False, True, False),
                ("tools/check_windows_executable.py", False, False, False, True, False),
                (".github/workflows/ladybird-bridge-windows.yml", False, False, False, True, True),
                ("src/lib.rs", False, True, False, True, False),
                ("unknown", False, False, False, False, False),
                ("src/browser/history.rs", False, True, False, True, False),
                ("src/ui/internal/settings/shell.rs", False, True, False, True, False),
                ("src/app/profile_actions.rs", False, True, False, True, False),
                ("src/platform/linux/menu.rs", False, False, False, False, False),
                ("src/platform/macos/menu.rs", False, True, False, False, False),
                ("crates/elaris-ui-gpu/src/lib.rs", False, True, False, True, False),
                ("vendor/winit/src/lib.rs", False, True, False, True, False),
                ("bridge/README.md", False, False, False, False, False),
                ("bridge/patches/native-dependencies.patch", False, True, True, True, True),
                ("Cargo.lock", False, True, True, True, True),
                ("vendor/ladybird", False, True, True, True, True),
                ("src/engine/runtime.rs", False, True, True, True, True),
                ("src/app/window.rs", False, True, False, True, False),
            ):
                file = Path(folder) / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text("fixture")
                git("add", path)
                output.write_text("")
                subprocess.run([shutil.which("bash") or "bash", "-euc", script], cwd=folder, check=True,
                               env={**os.environ, "GITHUB_EVENT_NAME": "pull_request", "GITHUB_OUTPUT": str(output)})
                self.assertEqual("skip-browser=true" in output.read_text(), skip, path)
                self.assertEqual("skip-codeql=true" in output.read_text(), skip and not path.startswith("services/"), path)
                self.assertEqual("skip-macos=true" not in output.read_text(), mac, path)
                self.assertEqual("skip-native=true" not in output.read_text(), native, path)
                self.assertEqual("skip-windows=true" not in output.read_text(), windows, path)
                self.assertEqual("skip-windows-native=true" not in output.read_text(), windows_native, path)
                git("rm", "--cached", path)

    def test_skill_only_and_mixed_changes(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        script = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[1]
        script = textwrap.dedent(script.split("\n  codeql:", 1)[0])
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                return subprocess.check_output(["git", *args], cwd=folder, text=True).strip()

            git("init", "-q")
            git("config", "user.name", "Test")
            git("config", "user.email", "test@example.org")
            git("config", "commit.gpgsign", "false")

            def skips(event):
                output = Path(folder) / "outputs"
                output.write_text("")
                subprocess.run([shutil.which("bash") or "bash", "-euc", script], cwd=folder, check=True,
                               env={**os.environ, "BASE": base, "GITHUB_EVENT_NAME": event, "GITHUB_REF": "refs/heads/main", "GITHUB_OUTPUT": str(output)})
                return set(output.read_text().splitlines())

            for name in ("src/lib.rs", ".agents/skills/ui/SKILL.md", ".agents/skills/ui/agents/openai.yaml", "docs/ui.md"):
                file = Path(folder) / name
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text(name)
            git("add", "src")
            git("commit", "-qm", "fixture")
            base = git("rev-parse", "HEAD")
            git("add", ".agents", "docs")
            git("commit", "-qm", "fixture")
            for event in ("push", "pull_request"):
                self.assertEqual(skips(event), {f"skip-{job}=true" for job in
                                                ("codeql", "browser", "updater", "macos", "native", "windows", "windows-native", "bridge", "framework")})
            git("mv", "src/lib.rs", "docs/old.md")
            git("commit", "-qm", "fixture")
            for event in ("push", "pull_request"):
                outputs = skips(event)
                self.assertNotIn("skip-codeql=true", outputs)
                self.assertNotIn("skip-browser=true", outputs)

    def test_platform_gate_only_accepts_an_intentional_skip(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        gate = textwrap.dedent(workflow.split("  gate:\n")[1].split("        run: |\n")[1])
        for result, skip, passed in (("success", "", True), ("skipped", "true", True),
                                     ("skipped", "", False), ("failure", "true", False), ("cancelled", "", False)):
            env = dict.fromkeys(("CHANGES", "SOURCE", "PLATFORMS", "TESTS", "UPDATER"), "success")
            for platform in ("MACOS", "WINDOWS"):
                results = {"MACOS": "success", "WINDOWS": "success", platform: result, f"SKIP_{platform}": skip}
                check = subprocess.run([shutil.which("bash") or "bash", "-ec", gate], env={**os.environ, **env, **results})
                self.assertEqual(check.returncode == 0, passed, (platform, result))

    def test_shallow_comparison_and_unavailable_base(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        script = workflow.split("      - id: changes\n", 1)[1].split("        run: |\n", 1)[1]
        script = textwrap.dedent(script.split("\n  codeql:", 1)[0])
        git = """
        git() {
            case "$1" in
              cat-file) return 1 ;;
              fetch) [[ "$*" == "fetch --no-tags --no-recurse-submodules --depth=1 origin $AVAILABLE" ]] || return 1
                     fetched=true ;;
              diff) [[ "$fetched" == true && "$4" == "$BASE" && "$5" == HEAD ]] || exit 2
                    [[ " $* " != *" . "* && " $* " != *" $TOUCHED "* ]] ;;
              *) exit 3 ;;
            esac
        }
        """
        base = "b" * 40
        with tempfile.TemporaryDirectory() as folder:
            def changes(commit, touched, event="pull_request"):
                output = Path(folder) / "output"
                output.write_text("")
                subprocess.run([shutil.which("bash") or "bash", "-euc", git + script], cwd=folder, check=True, capture_output=True,
                               env={**os.environ, "BASE": commit, "AVAILABLE": base, "TOUCHED": touched,
                                    "GITHUB_EVENT_NAME": event, "GITHUB_REF": "refs/heads/main", "GITHUB_OUTPUT": str(output)})
                return set(output.read_text().splitlines())

            self.assertEqual(changes(base, "."), {"skip-bridge=true", "skip-updater=true", "skip-framework=true",
                                                  "skip-macos=true", "skip-native=true", "skip-windows=true", "skip-windows-native=true"})
            self.assertEqual(changes(base, ".", "push"), {"skip-macos=true", "skip-native=true", "skip-windows=true", "skip-windows-native=true"})
            self.assertEqual(changes(base, "bridge", "push"), set())
            for item in ("src/platform/macos/Gallery.swift", "elaris"):
                self.assertNotIn("skip-framework=true", changes(base, item))
            for missing in ("0" * 40, "", "a" * 40):
                self.assertEqual(changes(missing, "."), set())
