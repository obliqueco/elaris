"""Check setup routing without installing packages or touching a real profile."""

from contextlib import redirect_stderr
import io
import os
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, Mock, call, patch

from cli import parser
from elaris_cli import dependencies, project


class SetupTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        root = patch.object(project, "ROOT", self.root)
        root.start()
        self.addCleanup(root.stop)

    def test_setup_defaults_to_recursive_submodules_without_overriding_preferences(self):
        def git(*args):
            return subprocess.run(["git", *args], cwd=self.root, capture_output=True, text=True, check=True)

        key = "submodule.recurse"
        config = self.root / "global"
        with (
            patch.dict(os.environ, GIT_CONFIG_GLOBAL=str(config), GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_COUNT="0"),
            patch.object(project, "dependencies"),
            patch.object(project, "run"),
            patch.object(project, "prepare_ladybird_paths"),
        ):
            git("init", "-q")
            self.invoke(["--ui", "--skip-system-deps", "--dry-run"])
            self.assertNotIn(key, git("config", "--local", "--list", "--name-only").stdout)

            # UI-only setup does not enable worktreeConfig when submodule.recurse is unset.
            self.invoke(["--ui", "--skip-system-deps"])
            self.assertNotIn("extensions.worktreeconfig", git("config", "--local", "--list", "--name-only").stdout)

            # UI-only setup with uninitialized Ladybird disables recursion per worktree
            # when shared local config has submodule.recurse=true.
            git("config", "--local", key, "true")
            self.invoke(["--ui", "--skip-system-deps"])
            self.assertEqual(git("config", "--worktree", key).stdout.strip(), "false")
            self.assertEqual(git("config", "--get", key).stdout.strip(), "false")

            # A subsequent full setup replaces the setup-generated false with true.
            self.invoke(["--skip-system-deps"])
            self.assertEqual(git("config", "--get", key).stdout.strip(), "true")

            # User-set worktree false (without the setup marker) is preserved by full setup.
            git("config", "--worktree", key, "false")
            self.invoke(["--skip-system-deps"])
            self.assertEqual(git("config", "--worktree", key).stdout.strip(), "false")

            # Finding Ladybird already initialized also replaces a setup-generated false.
            git("config", "--worktree", "--unset", key)
            self.invoke(["--ui", "--skip-system-deps"])
            self.assertEqual(git("config", "--get", key).stdout.strip(), "false")
            (self.root / "vendor" / "ladybird" / ".git").mkdir(parents=True)
            self.invoke(["--ui", "--skip-system-deps"])
            self.assertEqual(git("config", "--get", key).stdout.strip(), "true")

            # Native setup respects global false and enables per-worktree true when unset.
            git("config", "--local", "--unset", key)
            git("config", "--global", key, "false")
            self.invoke(["--skip-system-deps"])
            self.assertEqual(
                subprocess.run(["git", "config", "--worktree", "--get", key], cwd=self.root).returncode,
                1,
            )
            git("config", "--global", "--unset", key)
            self.invoke(["--skip-system-deps"])
            self.assertEqual(git("config", "--worktree", key).stdout.strip(), "true")

    def test_setup_does_not_break_worktrees_from_bare_repositories(self):
        env = {
            **os.environ,
            "GIT_CONFIG_GLOBAL": str(self.root / "global"),
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_COUNT": "0",
            "GIT_AUTHOR_NAME": "Test",
            "GIT_AUTHOR_EMAIL": "test@example.com",
            "GIT_COMMITTER_NAME": "Test",
            "GIT_COMMITTER_EMAIL": "test@example.com",
        }

        def git(cwd, *args):
            return subprocess.run(["git", *args], cwd=cwd, env=env, capture_output=True, text=True, check=True)

        seed = self.root / "seed"
        seed.mkdir()
        git(seed, "init", "-q", "-b", "main")
        (seed / "README.md").write_text("hi\n")
        git(seed, "add", "README.md")
        git(seed, "commit", "-q", "-m", "init")

        bare = self.root / "bare.git"
        git(self.root, "clone", "-q", "--bare", str(seed), str(bare))
        git(bare, "config", "--local", "core.bare", "1")
        git(bare, "config", "--local", "submodule.recurse", "1")

        worktree = self.root / "bare-wt"
        git(bare, "worktree", "add", "-q", "-b", "wt-branch", str(worktree), "main")

        with (
            patch.dict(os.environ, env, clear=True),
            patch.object(project, "ROOT", worktree),
            patch.object(project, "dependencies"),
        ):
            self.invoke(["--ui", "--skip-system-deps"])

        # git status must still succeed and worktreeConfig must remain unset.
        git(worktree, "status", "--short")
        self.assertNotIn(
            "extensions.worktreeconfig",
            git(bare, "config", "--local", "--list", "--name-only").stdout,
        )

    def test_ui_worktree_git_operations_survive_submodule_pin_changes(self):
        env = {
            **os.environ,
            "GIT_CONFIG_GLOBAL": str(self.root / "global"),
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_COUNT": "0",
            "GIT_AUTHOR_NAME": "Test",
            "GIT_AUTHOR_EMAIL": "test@example.com",
            "GIT_COMMITTER_NAME": "Test",
            "GIT_COMMITTER_EMAIL": "test@example.com",
        }

        def git(cwd, *args):
            return subprocess.run(["git", *args], cwd=cwd, env=env, capture_output=True, text=True, check=True)

        sub_origin = self.root / "ladybird-origin"
        sub_origin.mkdir()
        git(sub_origin, "init", "-q", "-b", "main")
        (sub_origin / "rev.txt").write_text("v1\n")
        git(sub_origin, "add", "rev.txt")
        git(sub_origin, "commit", "-q", "-m", "v1")

        main_repo = self.root / "elaris-main"
        main_repo.mkdir()
        git(main_repo, "init", "-q", "-b", "main")
        git(main_repo, "-c", "protocol.file.allow=always", "submodule", "add", "-q", str(sub_origin), "vendor/ladybird")
        git(main_repo, "commit", "-q", "-m", "add submodule v1")

        # Simulate existing main checkout with shared submodule.recurse=true.
        git(main_repo, "config", "--local", "submodule.recurse", "true")

        # Create a linked UI-only worktree with uninitialized vendor/ladybird.
        worktree = self.root / "elaris-ui-wt"
        git(main_repo, "worktree", "add", "-q", "--no-checkout", "-b", "ui-branch", str(worktree), "main")
        git(worktree, "-c", "submodule.recurse=false", "checkout", "-q", "HEAD", "--", ".")

        with (
            patch.dict(os.environ, env, clear=True),
            patch.object(project, "ROOT", worktree),
            patch.object(project, "dependencies"),
        ):
            self.invoke(["--ui", "--skip-system-deps"])

        self.assertEqual(git(worktree, "config", "--get", "submodule.recurse").stdout.strip(), "false")
        self.assertFalse((worktree / "vendor" / "ladybird" / ".git").exists())

        # Bump the submodule pin on main.
        (sub_origin / "rev.txt").write_text("v2\n")
        git(sub_origin, "add", "rev.txt")
        git(sub_origin, "commit", "-q", "-m", "v2")
        git(main_repo / "vendor" / "ladybird", "pull", "-q", "origin", "main")
        git(main_repo, "add", "vendor/ladybird")
        git(main_repo, "commit", "-q", "-m", "bump submodule to v2")
        v2_sha = git(main_repo, "rev-parse", "main").stdout.strip()

        # All standard git operations across the pin change must succeed and keep Ladybird empty.
        git(worktree, "checkout", "-q", v2_sha)
        git(worktree, "status", "--short")
        git(worktree, "checkout", "-q", "ui-branch")
        git(worktree, "pull", "-q", "--ff-only", ".", "main")
        git(worktree, "reset", "--hard", "-q", "HEAD~1")
        git(worktree, "status", "--short")
        self.assertFalse((worktree / "vendor" / "ladybird" / ".git").exists())

    @staticmethod
    def invoke(argv):
        args = parser().parse_args(["setup", *argv])
        args.handler(args)

    def test_ui_setup_and_launch_never_initialise_ladybird(self):
        with (
            patch.object(project, "dependencies") as prereq,
            patch.object(project, "run") as run,
            patch.object(project, "prepare_ladybird_paths") as prepare,
            patch.object(project, "launch") as launch,
        ):
            self.invoke(["--ui", "--run", "--jobs", "2"])
        self.assertEqual(prereq.mock_calls, [
            call.install_ui_system_dependencies(),
            call.verify_ui_system_dependencies(),
            call.install_rust_toolchain(),
        ])
        run.assert_not_called()
        prepare.assert_not_called()
        args = launch.call_args.args[0]
        self.assertTrue(args.ui)
        self.assertEqual(args.jobs, "2")
        self.assertIsNone(args.url)

    def test_full_build_keeps_the_pinned_dependency_setup_order(self):
        calls = MagicMock()
        with (
            patch.object(project, "dependencies", calls.dependencies),
            patch.object(project, "run", calls.run),
            patch.object(project, "prepare_ladybird_paths", calls.prepare),
            patch.object(project, "build", calls.build),
        ):
            self.invoke(["--skip-system-deps", "--build", "--jobs", "3"])
        self.assertEqual(calls.mock_calls[:-1], [
            call.dependencies.verify_system_dependencies(),
            call.dependencies.install_rust_toolchain(),
            call.run("git", "submodule", "update", "--init", "--recursive"),
            call.prepare(),
            call.dependencies.verify_ladybird_compiler(),
            call.dependencies.install_ladybird_toolchain(),
        ])
        calls.build.assert_called_once()
        args = calls.build.call_args.args[0]
        self.assertFalse(args.ui)
        self.assertEqual(args.jobs, "3")

    def test_build_and_run_are_mutually_exclusive(self):
        with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as result:
            parser().parse_args(["setup", "--build", "--run"])
        self.assertEqual(result.exception.code, 2)

    def test_ui_setup_without_system_install_still_checks_prerequisites(self):
        with patch.object(project, "dependencies") as prereq:
            with patch.object(project, "launch") as launch:
                self.invoke(["--ui", "--skip-system-deps"])
        self.assertEqual(prereq.mock_calls, [
            call.verify_ui_system_dependencies(),
            call.install_rust_toolchain(),
        ])
        launch.assert_not_called()

    def test_linux_engine_setup_installs_the_shader_compiler_without_changing_ui_setup(self):
        for manager, packages in dependencies.LINUX_PACKAGES.items():
            with self.subTest(manager=manager):
                compiler = "glslang-tools" if manager == "apt-get" else "glslang"
                self.assertIn(compiler, packages)
                self.assertNotIn(compiler, dependencies.UI_LINUX_PACKAGES[manager])

    def test_apt_ui_install_does_not_add_package_repositories(self):
        with (
            patch.object(dependencies.platform, "system", return_value="Linux"),
            patch.object(dependencies, "_linux_package_manager", return_value="apt-get"),
            patch.object(dependencies, "linux_ui_ready", return_value=False),
            patch.object(dependencies, "_privileged_prefix", return_value=("sudo",)),
            patch.object(dependencies, "run") as run,
        ):
            dependencies.install_ui_system_dependencies()
        self.assertEqual(run.call_args_list[0], call("sudo", "apt-get", "update"))
        self.assertEqual(len(run.call_args_list), 2)
        self.assertEqual(run.call_args.args[:4], ("sudo", "apt-get", "install", "-y"))
        packages = run.call_args.args[4:]
        self.assertIn("libxkbcommon-dev", packages)
        self.assertIn("libwayland-dev", packages)
        self.assertFalse(any(name.startswith(("qt", "clang")) for name in packages))

    def test_ci_reaches_the_allowed_package_command_without_validating_sudo(self):
        with (
            patch.dict(os.environ, {"CI": "true"}),
            patch.object(dependencies.os, "geteuid", return_value=1000),
            patch.object(dependencies.shutil, "which", return_value="/usr/bin/sudo"),
            patch.object(dependencies.platform, "system", return_value="Linux"),
            patch.object(dependencies, "_linux_package_manager", return_value="apt-get"),
            patch.object(dependencies, "linux_ui_ready", return_value=False),
            patch.object(dependencies, "run") as run,
        ):
            dependencies.install_ui_system_dependencies()
        self.assertEqual(len(run.call_args_list), 2)
        self.assertEqual(run.call_args_list[0], call("sudo", "-n", "apt-get", "update"))
        self.assertEqual(run.call_args.args[:5], ("sudo", "-n", "apt-get", "install", "-y"))

    def test_rustup_uses_configured_cargo_home_without_changing_shell_profiles(self):
        with tempfile.TemporaryDirectory() as temporary:
            cargo_bin = Path(temporary) / "bin"
            cargo_bin.mkdir()
            with (
                patch.dict(os.environ, {"CARGO_HOME": temporary, "PATH": "/usr/bin"}),
                patch.object(dependencies, "command_path", return_value=None),
                patch.object(dependencies, "require"),
                patch.object(dependencies, "run") as run,
                patch.object(dependencies, "_ensure_rust_toolchain") as ensure,
            ):
                dependencies.install_rust_toolchain()
                self.assertEqual(os.environ["PATH"].split(os.pathsep)[0], str(cargo_bin))
            self.assertIn("--no-modify-path", run.call_args.args)
            self.assertEqual(ensure.call_args_list[0], call("stable"))
            self.assertEqual(ensure.call_args_list[1:], [call(dependencies.pinned_rust_channel())])

    def test_incomplete_rust_toolchain_is_reinstalled_instead_of_failing_setup(self):
        def rustup(command, **_):
            if command[:3] == ["rustup", "toolchain", "list"]:
                return Mock(returncode=0, stdout="1.98.0-aarch64-unknown-linux-gnu (default)\n", stderr="")
            attempts.append(command)
            if len(attempts) == 1:
                return Mock(returncode=1, stdout="", stderr="error: missing manifest in toolchain\n")
            return Mock(returncode=0, stdout="clippy-aarch64\nrustfmt-aarch64\n", stderr="")

        attempts = []
        with (
            patch.object(dependencies.subprocess, "run", side_effect=rustup),
            patch.object(dependencies, "run") as run,
            patch("sys.stderr"),
        ):
            dependencies._ensure_rust_toolchain("1.98.0")
        self.assertEqual(len(attempts), 2)
        self.assertEqual(
            [item.args[:4] for item in run.call_args_list],
            [
                ("rustup", "toolchain", "uninstall", "1.98.0-aarch64-unknown-linux-gnu"),
                ("rustup", "toolchain", "install", "1.98.0"),
            ],
        )

    def test_rust_toolchain_that_stays_broken_still_fails_with_the_reason(self):
        broken = Mock(returncode=1, stdout="", stderr="error: missing manifest\n")
        listing = Mock(returncode=0, stdout="1.98.0-x86_64-unknown-linux-gnu\n", stderr="")
        with (
            patch.object(dependencies.subprocess, "run", side_effect=[listing, broken, broken]),
            patch.object(dependencies, "run"),
            patch("sys.stderr"),
            self.assertRaises(SystemExit) as raised,
        ):
            dependencies._ensure_rust_toolchain("1.98.0")
        self.assertIn("failed with exit code 1", str(raised.exception))

    def test_new_stamp_cannot_hide_an_old_executable(self):
        with tempfile.TemporaryDirectory() as temporary, patch.object(project, "ROOT", Path(temporary)):
            with patch.dict(os.environ, {"CARGO_TARGET_DIR": "target", "ELARIS_CHANNEL": "alpha"}):
                source = project.ROOT / "Cargo.toml"
                executable = project._executable("release")
                stamp = project._build_stamp(True, "release")
                executable.parent.mkdir(parents=True)
                for path, timestamp in [(executable, 10), (source, 20), (stamp, 30)]:
                    path.write_text("alpha")
                    os.utime(path, (timestamp, timestamp))

                self.assertFalse(project._run_artifacts_are_current(True, "release"))
                os.utime(executable, (25, 25))
                self.assertTrue(project._run_artifacts_are_current(True, "release"))

    def test_bridge_stamp_from_another_ladybird_revision_is_stale(self):
        with tempfile.TemporaryDirectory() as temporary, patch.object(project, "ROOT", Path(temporary)):
            with patch.dict(os.environ, {"CARGO_TARGET_DIR": "target", "ELARIS_CHANNEL": "dev"}), \
                patch.object(project, "BRIDGE_LIB_DIRS", (Path(temporary) / "lib",)), \
                patch.object(project, "bridge_files", return_value=[]), \
                patch.object(project.subprocess, "run", return_value=SimpleNamespace(stdout="new\n")):
                (Path(temporary) / "lib").mkdir()
                (Path(temporary) / "lib" / "libelaris_ladybird.dylib").write_text("")
                executable = project._executable("debug")
                executable.parent.mkdir(parents=True)
                executable.write_text("")
                stamp = project._build_stamp(False, "debug")
                stamp.write_text("dev\nold")
                self.assertFalse(project._run_artifacts_are_current(False, "debug"))
                stamp.write_text("dev\nnew")
                self.assertTrue(project._run_artifacts_are_current(False, "debug"))

    def test_build_and_launch_use_the_same_custom_target_directory(self):
        with patch.dict(os.environ, {"CARGO_TARGET_DIR": "alternate-target"}):
            self.assertEqual(project._executable("debug").parent, project.ROOT / "alternate-target" / "debug")
            self.assertEqual(project._build_stamp(True, "debug").parent, project._executable("debug").parent)
