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
class CacheWorkflowTests(unittest.TestCase):
    def test_windows_jobs_share_only_successful_ui_caches_and_gate_native_work(self) -> None:
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        ui, native = ci.split("\n  windows:\n")[1].split("\n  check:\n")[0].split("\n  windows-native:\n")
        self.assertIn("needs: changes\n", ui)
        self.assertIn("native: false", ui)
        self.assertIn("needs: [changes, ui-source]", native)
        self.assertIn("skip-windows-native != 'true'", native)
        self.assertIn("native: true", native)
        self.assertIn("reuse-link: ${{ needs.changes.outputs.windows-link-only == 'true' }}", native)
        self.assertIn("macos:\n    needs: [changes, ui-source]", ci)
        workflow = (ROOT / ".github/workflows/ladybird-bridge-windows.yml").read_text()
        self.assertNotIn("CACHE_ON_FAILURE", workflow)
        self.assertNotIn("cache-on-failure: true", workflow)
        self.assertIn("restore-only: ${{ inputs.native }}", workflow)
        for step in ("Check shared and Windows Rust code", "Build and smoke-test the Windows UI package",
                     "Test profiles", "Test browser imports on Windows", "Test the browser on Windows"):
            self.assertIn(f"- name: {step}\n        if: " + "${{ !inputs.native }}", workflow)
        self.assertIn("id: build\n        if: inputs.native\n", workflow)
        self.assertIn("ALLOW_REUSE: ${{ inputs.reuse-link }}", workflow)
        self.assertIn("github.run_attempt == '1' && (github.event_name == 'pull_request' || "
                      "(github.event_name == 'push' && github.ref == 'refs/heads/main'))", workflow)
        self.assertIn("steps.link.outputs.name && steps.link.outputs.hit != 'true'", workflow)
        self.assertIn("id: vcpkg\n        if: inputs.native && steps.link.outputs.hit != 'true'", workflow)

    def test_windows_vcpkg_saves_only_useful_main_builds(self) -> None:
        workflow = (ROOT / ".github/workflows/ladybird-bridge-windows.yml").read_text()
        report, save = workflow.split("      - name: Report Windows caches\n")[1].split("      - name: Save vcpkg packages\n")
        script = textwrap.dedent(report.split("        run: |\n")[1])
        save = save.split("\n      - name:", 1)[0]
        main = "github.event_name == 'push' && github.ref == 'refs/heads/main'"
        self.assertIn(f"!cancelled() && {main} && steps.caches.outputs.save-key != ''", " ".join(save.split()))
        self.assertIn("key: ${{ steps.caches.outputs.save-key }}", save)
        self.assertIn("save-if: ${{ !inputs.native && " + main + " }}", workflow)

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            output = root / "output"
            archives = root / "vcpkg"

            def saved(**changes: str) -> str:
                output.write_text("")
                env = dict(os.environ, GITHUB_OUTPUT=str(output), GITHUB_STEP_SUMMARY=str(root / "summary"),
                           GITHUB_EVENT_NAME="push", GITHUB_REF="refs/heads/main", GITHUB_RUN_ID="7",
                           GITHUB_RUN_ATTEMPT="1", VCPKG_ARCHIVES=str(archives), VCPKG_KEY="native",
                           VCPKG_MATCH="fallback", RESTORED="0", BUILD="success", RUST_HIT="true")
                subprocess.run(["bash", "-euo", "pipefail", "-c", script], env={**env, **changes}, check=True)
                return output.read_text().strip()

            self.assertEqual(saved(), "")
            (archives / "ab").mkdir(parents=True)
            (archives / "ab/one.zip").write_bytes(b"one")
            self.assertEqual(saved(BUILD="failure", VCPKG_MATCH="miss"), "save-key=native-partial-7-1")
            self.assertEqual(saved(BUILD="failure", RESTORED="1"), "")
            self.assertEqual(saved(BUILD="failure", RESTORED=""), "")
            (archives / "ab/two.zip").write_bytes(b"two")
            self.assertEqual(saved(BUILD="failure", RESTORED="1", GITHUB_RUN_ATTEMPT="2"), "save-key=native-partial-7-2")
            self.assertEqual(saved(BUILD="failure", GITHUB_RUN_ID="8"), "save-key=native-partial-8-1")
            self.assertEqual(saved(RESTORED="2"), "save-key=native")
            for case in ({"GITHUB_EVENT_NAME": "pull_request"}, {"GITHUB_EVENT_NAME": "workflow_dispatch"},
                         {"GITHUB_REF": "refs/heads/topic"}, {"BUILD": "cancelled"}, {"BUILD": "skipped"},
                         {"VCPKG_MATCH": "exact"}, {"VCPKG_KEY": ""}):
                self.assertEqual(saved(**case), "", case)

    @unittest.skipUnless(shutil.which("jq"), "requires jq")
    def test_cache_reports_require_complete_api_responses(self) -> None:
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        for name, ids, summary in (
            ("Record main cache IDs before builds", "ids=[2,3]", ""),
            ("Report cache usage after builds", "", "Repository cache usage: 3 MiB. Main entries removed during CI: 1 of 2."),
        ):
            step = workflow.split(f"      - name: {name}\n")[1].split("\n      - ", 1)[0]
            script = textwrap.dedent(step.split("        run: |\n")[1])
            pages = ('{"actions_caches":[{"id":2,"size_in_bytes":1048576}]}\n'
                     '{"actions_caches":[{"id":3,"size_in_bytes":2097152}]}')
            for response, status in (("", 1), (pages.splitlines()[0], 1), (pages, 0)):
                with self.subTest(name=name, status=status, response=response), tempfile.TemporaryDirectory() as folder:
                    output = Path(folder) / "output"
                    report = Path(folder) / "summary"
                    output.touch()
                    report.touch()
                    env = dict(os.environ, GITHUB_REPOSITORY="org/repo", GITHUB_OUTPUT=str(output),
                               GITHUB_STEP_SUMMARY=str(report), BEFORE="[1,2]", RESPONSE=response, STATUS=str(status))
                    mock = 'gh() { echo "$RESPONSE"; return "$STATUS"; }\n'
                    subprocess.run(["bash", "-euo", "pipefail", "-c", mock + script], env=env, check=True)
                    self.assertEqual(output.read_text().strip(), "" if status else ids)
                    if status:
                        self.assertIn("unavailable", report.read_text())
                        self.assertNotIn("MiB", report.read_text())
                    else:
                        self.assertEqual(report.read_text().strip(), summary)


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
                ("tools/ci_rust_cache.py", False, True, False, True, False),
                ("tools/ci_windows_link.py", False, False, False, True, True),
                ("tools/elaris_cli/adopt_rune.py", False, True, True, True, True),
                ("src/platform/windows/ladybird_sessions.cpp", False, False, False, True, True),
                (".github/actions/rust-path-cache/action.yml", False, True, False, True, False),
                ("tools/check_windows_executable.py", False, False, False, True, False),
                (".github/workflows/ladybird-bridge-windows.yml", False, False, False, True, True),
                ("tools/pgo/pin/linux-x86_64.zip", False, False, False, False, False),
                ("examples/ladybird_smoke.rs", False, True, True, True, False),
                ("tests/ladybird_forms.rs", False, True, True, True, False),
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
                if windows_native:
                    eligible = ("src/platform/windows/mod.rs", "Cargo.lock", "src/engine/runtime.rs", "tools/elaris_cli/adopt_rune.py")
                    self.assertEqual("windows-link-only=true" in output.read_text(), path in eligible, path)
                git("rm", "--cached", path)
            git("add", "src/engine/runtime.rs")
            output.write_text("")
            subprocess.run(["bash", "-euc", script], cwd=folder, check=True,
                           env={**os.environ, "GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/heads/main",
                                "GITHUB_OUTPUT": str(output)})
            self.assertIn("windows-link-only=true", output.read_text())
            self.assertNotIn("skip-windows-native=true", output.read_text())
            git("add", "src/platform/windows/ladybird_sessions.cpp")
            for event in ("push", "pull_request"):
                output.write_text("")
                subprocess.run(["bash", "-euc", script], cwd=folder, check=True,
                               env={**os.environ, "GITHUB_EVENT_NAME": event, "GITHUB_REF": "refs/heads/main",
                                    "GITHUB_OUTPUT": str(output)})
                self.assertNotIn("windows-link-only=true", output.read_text())
                self.assertNotIn("skip-windows-native=true", output.read_text())

    def test_cumulative_changes_on_push_and_pull_request(self):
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

            base = git("rev-parse", "HEAD")
            for path, skip_native in (("tools/pgo/pin/SHA256SUMS", True), ("bridge/src/bridge.cpp", False)):
                file = Path(folder) / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text("fixture")
                git("add", path)
                git("commit", "-qm", "fixture")
                for event in ("push", "pull_request"):
                    outputs = skips(event)
                    for job in ("macos", "native", "windows", "windows-native"):
                        self.assertEqual(f"skip-{job}=true" in outputs, skip_native, (event, path, job))

    def test_platform_gate_only_accepts_an_intentional_skip(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        gate = workflow.split("      - name: Require all applicable checks\n")[1].split("        run: |\n")[1]
        gate = textwrap.dedent(gate.split("\n      - name:", 1)[0])
        for result, skip, passed in (("success", "", True), ("skipped", "true", True),
                                     ("skipped", "", False), ("failure", "true", False), ("cancelled", "", False)):
            env = dict.fromkeys(("CHANGES", "SOURCE", "PLATFORMS", "TESTS", "UPDATER"), "success")
            for platform in ("MACOS", "WINDOWS", "WINDOWS_NATIVE"):
                results = dict.fromkeys(("MACOS", "WINDOWS", "WINDOWS_NATIVE"), "success")
                results.update({platform: result, f"SKIP_{platform}": skip})
                check = subprocess.run([shutil.which("bash") or "bash", "-ec", gate], env={**os.environ, **env, **results}, check=False)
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

            platform = {"skip-macos=true", "skip-native=true", "skip-windows=true", "skip-windows-native=true",
                        "windows-link-only=true"}
            self.assertEqual(changes(base, "."), platform | {"skip-bridge=true", "skip-updater=true", "skip-framework=true"})
            self.assertEqual(changes(base, ".", "push"), platform)
            self.assertEqual(changes(base, "bridge", "push"), set())
            for item in ("src/platform/macos/Gallery.swift", "elaris"):
                self.assertNotIn("skip-framework=true", changes(base, item))
            for missing in ("0" * 40, "", "a" * 40):
                for event in ("push", "pull_request"):
                    self.assertEqual(changes(missing, "tools/pgo", event), set())
