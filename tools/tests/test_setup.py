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


def git(cwd: Path, *args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, check=True)


class SetupTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        env = patch.dict(
            os.environ,
            {key: value for key, value in os.environ.items() if not key.startswith("GIT_")},
            clear=True,
            GIT_CONFIG_GLOBAL=str(self.root / "global"),
            GIT_CONFIG_NOSYSTEM="1",
            GIT_AUTHOR_NAME="Test",
            GIT_AUTHOR_EMAIL="test@example.com",
            GIT_COMMITTER_NAME="Test",
            GIT_COMMITTER_EMAIL="test@example.com",
        )
        env.start()
        self.addCleanup(env.stop)
        root = patch.object(project, "ROOT", self.root)
        root.start()
        self.addCleanup(root.stop)

    def test_setup_defaults_to_recursive_submodules_without_overriding_preferences(self):
        def git(*args):
            return subprocess.run(["git", *args], cwd=self.root, capture_output=True, text=True, check=True)

        key = "submodule.recurse"
        with (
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
            ladybird = self.root / "vendor" / "ladybird"
            ladybird.mkdir(parents=True)
            subprocess.run(["git", "init", "-q"], cwd=ladybird, check=True)
            (ladybird / "README.md").write_text("lb\n")
            subprocess.run(["git", "add", "README.md"], cwd=ladybird, check=True)
            subprocess.run(
                ["git", "-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "-m", "init"],
                cwd=ladybird,
                check=True,
            )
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
            patch.object(project, "ROOT", worktree),
            patch.object(project, "dependencies"),
        ):
            self.invoke(["--ui", "--skip-system-deps"])

            git_dir = Path(git(worktree, "rev-parse", "--absolute-git-dir").stdout.strip())
            stub = worktree / "vendor/ladybird/.git"
            stub.parent.mkdir(parents=True)
            stub.write_text(f"gitdir: {git_dir}/modules/vendor/ladybird\n")
            with self.assertRaisesRegex(SystemExit, "cannot safely disable submodule.recurse"):
                self.invoke(["--ui", "--skip-system-deps"])
            self.assertTrue(stub.is_file())
            git(bare, "config", "--local", "submodule.recurse", "false")
            self.invoke(["--ui", "--skip-system-deps"])
            self.assertFalse(stub.exists())

        # git status must still succeed and worktreeConfig must remain unset.
        git(worktree, "status", "--short")
        self.assertNotIn(
            "extensions.worktreeconfig",
            git(bare, "config", "--local", "--list", "--name-only").stdout,
        )

    def test_full_setup_in_main_followed_by_linked_ui_worktree_overrides_copied_true(self):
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

        # Full setup in main writes worktree-scoped submodule.recurse=true.
        with (
            patch.object(project, "ROOT", main_repo),
            patch.object(project, "dependencies"),
            patch.object(project, "run"),
            patch.object(project, "prepare_ladybird_paths"),
        ):
            self.invoke(["--skip-system-deps"])
        self.assertEqual(git(main_repo, "config", "--worktree", "submodule.recurse").stdout.strip(), "true")

        # git worktree add copies config.worktree (with submodule.recurse=true) to the new worktree.
        worktree = self.root / "elaris-ui-wt"
        git(main_repo, "worktree", "add", "-q", "--no-checkout", "-b", "ui-branch", str(worktree), "main")
        git(worktree, "-c", "submodule.recurse=false", "checkout", "-q", "HEAD", "--", ".")

        with (
            patch.object(project, "ROOT", worktree),
            patch.object(project, "dependencies"),
        ):
            self.invoke(["--ui", "--skip-system-deps"])
        self.assertEqual(git(worktree, "config", "--get", "submodule.recurse").stdout.strip(), "false")

        # Bump Ladybird pin on main and verify checkout + status succeed in the UI worktree.
        (sub_origin / "rev.txt").write_text("v2\n")
        git(sub_origin, "add", "rev.txt")
        git(sub_origin, "commit", "-q", "-m", "v2")
        git(main_repo / "vendor" / "ladybird", "pull", "-q", "origin", "main")
        git(main_repo, "add", "vendor/ladybird")
        git(main_repo, "commit", "-q", "-m", "bump to v2")
        v2_sha = git(main_repo, "rev-parse", "main").stdout.strip()
        git(worktree, "checkout", "-q", v2_sha)
        git(worktree, "status", "--short")

        # Later full setup in the same worktree restores submodule.recurse=true.
        with (
            patch.object(project, "ROOT", worktree),
            patch.object(project, "dependencies"),
            patch.object(project, "run"),
            patch.object(project, "prepare_ladybird_paths"),
        ):
            self.invoke(["--skip-system-deps"])
        self.assertEqual(git(worktree, "config", "--get", "submodule.recurse").stdout.strip(), "true")

    def test_setup_rejects_enclosing_repository_even_without_a_stub(self) -> None:
        git(self.root, "init", "-q")
        git(self.root, "config", "submodule.recurse", "true")
        child = self.root / "child"
        (child / ".git").mkdir(parents=True)
        config = self.root / ".git/config"
        original = config.read_bytes()
        with (
            patch.object(project, "ROOT", child),
            patch.object(project, "dependencies"),
            patch.object(project, "run") as run,
            patch.object(project, "prepare_ladybird_paths"),
        ):
            self.invoke(["--ui", "--dry-run", "--skip-system-deps"])
            for args in (["--ui"], []):
                with self.subTest(args=args), self.assertRaisesRegex(SystemExit, "Elaris Git worktree"):
                    self.invoke([*args, "--skip-system-deps"])
            run.assert_not_called()
        self.assertEqual(config.read_bytes(), original)
        self.assertFalse((self.root / ".git/config.worktree").exists())

    def test_ci_patch_check_probes_ladybird_without_parent_git_environment(self) -> None:
        ladybird = self.root / "vendor/ladybird"
        ladybird.mkdir(parents=True)
        git(self.root, "init", "-q")
        git(ladybird, "init", "-q")
        git(ladybird, "commit", "--allow-empty", "-qm", "initial")
        with (
            patch.dict(os.environ, GIT_DIR=str(self.root / ".git"), GIT_WORK_TREE=str(self.root)),
            patch.object(project, "command_path", return_value=None),
        ):
            steps = project.check_steps(ci=True, members=())
            self.assertIn("patches", [key for key, *_ in steps])
            self.assertEqual(os.environ["GIT_DIR"], str(self.root / ".git"))

    def test_setup_respects_existing_opt_out_when_enabling_worktree_config(self) -> None:
        git(self.root, "init", "-q")
        config = self.root / ".git/config.worktree"
        contents = "[submodule]\n\trecurse = false\n"
        config.write_text(contents)
        with (
            patch.object(project, "dependencies"),
            patch.object(project, "run"),
            patch.object(project, "prepare_ladybird_paths"),
        ):
            self.invoke(["--skip-system-deps"])
            self.assertEqual(config.read_text(), contents)
            git(self.root, "config", "--local", "extensions.worktreeConfig", "false")
            git(self.root, "config", "--local", "submodule.recurse", "true")
            self.invoke(["--ui", "--skip-system-deps"])
            self.assertEqual(config.read_text(), contents)
            self.invoke(["--skip-system-deps"])
            self.assertEqual(git(self.root, "config", "--get", "submodule.recurse").stdout.strip(), "false")

    def test_config_read_error_is_not_an_unset_key(self) -> None:
        failure = subprocess.CompletedProcess([], 1, "", "cannot read config")
        with (
            patch.object(project.subprocess, "run", return_value=failure),
            self.assertRaisesRegex(SystemExit, "cannot read config"),
        ):
            project._git_config_bool("--get", "submodule.recurse")

    def test_config_only_broken_ladybird_stub_is_repaired(self):
        git(self.root, "init", "-q")
        git(self.root, "config", "--local", "submodule.recurse", "true")

        mod_dir = self.root / ".git" / "modules" / "vendor" / "ladybird"
        mod_dir.mkdir(parents=True)
        settings = (
            b"[core]\r\n\trepositoryformatversion = 0\r\n"
            b'[remote "custom"]\r\n\turl = https://example.invalid/ladybird.git\r\n'
        )
        (mod_dir / "config").write_bytes(settings)
        ladybird = self.root / "vendor" / "ladybird"
        ladybird.mkdir(parents=True)
        (ladybird / ".git").write_text(f"gitdir: {mod_dir}\n")

        other = self.root / "other"
        other.mkdir()
        git(other, "init", "-q")
        foreign = other / ".git"
        original = (foreign / "config").read_bytes()
        with (
            patch.dict(
                os.environ, GIT_DIR=str(foreign), GIT_COMMON_DIR=str(foreign), GIT_WORK_TREE=str(other),
                GIT_CONFIG=str(foreign / "config"), GIT_INDEX_FILE=str(foreign / "index"),
            ),
            patch.object(project, "dependencies"),
        ):
            self.invoke(["--ui", "--skip-system-deps"])
            self.assertEqual(os.environ["GIT_DIR"], str(foreign))

        self.assertEqual((foreign / "config").read_bytes(), original)
        self.assertFalse((foreign / "config.worktree").exists())
        self.assertEqual(git(self.root, "config", "--get", "submodule.recurse").stdout.strip(), "false")
        self.assertFalse((ladybird / ".git").exists())
        self.assertFalse(mod_dir.exists())
        backups = list(mod_dir.parent.glob("ladybird-*.bak/config"))
        self.assertEqual(len(backups), 1)
        self.assertEqual(backups[0].read_bytes(), settings)

    def test_broken_ladybird_stub_with_extra_files_is_not_deleted(self):
        git(self.root, "init", "-q")

        mod_dir = self.root / ".git" / "modules" / "vendor" / "ladybird"
        mod_dir.mkdir(parents=True)
        (mod_dir / "config").write_text("[core]\n\trepositoryformatversion = 0\n")
        ladybird = self.root / "vendor" / "ladybird"
        ladybird.mkdir(parents=True)
        (ladybird / ".git").write_text(f"gitdir: {mod_dir}\n")
        extra = ladybird / "keep.txt"
        extra.write_text("user file\n")

        with (
            patch.object(project, "dependencies"),
            self.assertRaises(SystemExit),
        ):
            self.invoke(["--ui", "--skip-system-deps"])

        self.assertTrue((ladybird / ".git").exists())
        self.assertTrue(extra.exists())
        self.assertTrue(mod_dir.exists())

    def test_failed_submodule_recurse_false_write_exits_nonzero(self):
        git(self.root, "init", "-q")
        git(self.root, "config", "--local", "submodule.recurse", "true")

        real_run = subprocess.run

        def fail_worktree_false(cmd, *args, **kwargs):
            if cmd == ["git", "config", "--worktree", "submodule.recurse", "false"]:
                return subprocess.CompletedProcess(cmd, 1, "", "locked")
            return real_run(cmd, *args, **kwargs)

        with (
            patch.object(project, "dependencies"),
            patch.object(project.subprocess, "run", side_effect=fail_worktree_false),
            self.assertRaises(SystemExit),
        ):
            self.invoke(["--ui", "--skip-system-deps"])

    def test_stub_repair_refuses_config_directory_and_symlinks(self):
        git(self.root, "init", "-q")

        # Case 1: `config` inside modules/vendor/ladybird is a directory containing a file.
        mod_dir = self.root / ".git" / "modules" / "vendor" / "ladybird"
        config_dir = mod_dir / "config"
        config_dir.mkdir(parents=True)
        sentinel = config_dir / "keep.txt"
        sentinel.write_text("do not delete\n")
        ladybird = self.root / "vendor" / "ladybird"
        ladybird.mkdir(parents=True)
        (ladybird / ".git").write_text(f"gitdir: {mod_dir}\n")

        with (
            patch.object(project, "dependencies"),
            self.assertRaises(SystemExit),
        ):
            self.invoke(["--ui", "--skip-system-deps"])
        self.assertTrue(sentinel.exists())
        self.assertTrue((ladybird / ".git").exists())

        # Case 2: modules/vendor/ladybird is a symlink to an outside directory.
        sentinel.unlink()
        config_dir.rmdir()
        mod_dir.rmdir()
        outside = self.root / "outside-dir"
        outside.mkdir()
        outside_file = outside / "config"
        outside_file.write_text("outside\n")
        mod_dir.symlink_to(outside)

        with (
            patch.object(project, "dependencies"),
            self.assertRaises(SystemExit),
        ):
            self.invoke(["--ui", "--skip-system-deps"])
        self.assertTrue(outside_file.exists())

        # Case 3: dangling symlink at vendor/ladybird/.git.
        (ladybird / ".git").unlink()
        (ladybird / ".git").symlink_to(self.root / "does-not-exist")
        with (
            patch.object(project, "dependencies"),
            self.assertRaises(SystemExit),
        ):
            self.invoke(["--ui", "--skip-system-deps"])
        self.assertTrue((ladybird / ".git").is_symlink())

    def test_failed_unsets_and_marker_warning(self):
        git(self.root, "init", "-q")
        git(self.root, "config", "--local", "submodule.recurse", "true")
        with patch.object(project, "dependencies"):
            self.invoke(["--ui", "--skip-system-deps"])

        real_run = subprocess.run

        # Failing --unset submodule.recurse must exit non-zero and keep the marker intact.
        def fail_unset_recurse(cmd, *args, **kwargs):
            if cmd == ["git", "config", "--worktree", "--unset", "submodule.recurse"]:
                return subprocess.CompletedProcess(cmd, 1, "", "locked")
            return real_run(cmd, *args, **kwargs)

        with (
            patch.object(project, "dependencies"),
            patch.object(project, "run"),
            patch.object(project, "prepare_ladybird_paths"),
            patch.object(project.subprocess, "run", side_effect=fail_unset_recurse),
            self.assertRaises(SystemExit),
        ):
            self.invoke(["--skip-system-deps"])
        self.assertEqual(
            git(self.root, "config", "--worktree", "--get", "elaris.submoduleRecurseManaged").stdout.strip(),
            "true",
        )

        # Failing --unset marker calls ui.warning() without raising AttributeError.
        def fail_unset_marker(cmd, *args, **kwargs):
            if cmd == ["git", "config", "--worktree", "--unset", "elaris.submoduleRecurseManaged"]:
                return subprocess.CompletedProcess(cmd, 1, "", "locked")
            return real_run(cmd, *args, **kwargs)

        with (
            patch.object(project, "dependencies"),
            patch.object(project, "run"),
            patch.object(project, "prepare_ladybird_paths"),
            patch.object(project.subprocess, "run", side_effect=fail_unset_marker),
            patch.object(project.ui, "warning") as warn,
        ):
            self.invoke(["--skip-system-deps"])
        warn.assert_called_once()

    def test_command_override_blocks_repair_until_recursion_is_disabled(self) -> None:
        git(self.root, "init", "-q")
        module = self.root / ".git/modules/vendor/ladybird"
        module.mkdir(parents=True)
        stub = self.root / "vendor/ladybird/.git"
        stub.parent.mkdir(parents=True)
        stub.write_text("gitdir: ../../.git/modules/vendor/ladybird\n")
        with patch.object(project, "dependencies"):
            with (
                patch.dict(
                    os.environ, GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="submodule.recurse", GIT_CONFIG_VALUE_0="true",
                ),
                self.assertRaisesRegex(SystemExit, "effective value is still overridden"),
            ):
                self.invoke(["--ui", "--skip-system-deps"])
            self.assertTrue(stub.is_file())
            self.assertTrue(module.is_dir())
            self.invoke(["--ui", "--skip-system-deps"])
            self.assertFalse(stub.exists())
            self.assertFalse(module.exists())

    def test_later_include_overriding_false_and_bad_boolean_fail(self):
        git(self.root, "init", "-q")
        git(self.root, "config", "--local", "extensions.worktreeConfig", "true")
        override = self.root / "override.gitconfig"
        override.write_text("[submodule]\n\trecurse = true\n")
        wt_cfg = self.root / ".git" / "config.worktree"
        wt_cfg.write_text(f"[submodule]\n\trecurse = false\n[include]\n\tpath = {override}\n")

        with (
            patch.object(project, "dependencies"),
            self.assertRaises(SystemExit) as exc,
        ):
            self.invoke(["--ui", "--skip-system-deps"])
        self.assertIn("override.gitconfig", str(exc.exception))

        # Bad boolean value fails instead of being treated as unset.
        wt_cfg.write_text("[submodule]\n\trecurse = notabool\n")
        with (
            patch.object(project, "dependencies"),
            self.assertRaises(SystemExit),
        ):
            self.invoke(["--ui", "--skip-system-deps"])

    def test_setup_run_repairs_broken_stub_before_engine_lookup(self):
        git(self.root, "init", "-q")
        mod_dir = self.root / ".git" / "modules" / "vendor" / "ladybird"
        mod_dir.mkdir(parents=True)
        (mod_dir / "config").write_text("[core]\n\trepositoryformatversion = 0\n")
        ladybird = self.root / "vendor" / "ladybird"
        ladybird.mkdir(parents=True)
        (ladybird / ".git").write_text(f"gitdir: {mod_dir}\n")

        order = []

        def fake_engine(_args):
            self.assertNotIn("GIT_DIR", os.environ)
            self.assertNotIn("GIT_INDEX_FILE", os.environ)
            order.append(("engine", (ladybird / ".git").exists()))
            return (Path("/tmp/fake"), False)

        with (
            patch.object(project, "dependencies"),
            patch.dict(os.environ, GIT_DIR=str(self.root / ".git"), GIT_INDEX_FILE=str(self.root / "other-index")),
            patch.object(project, "_development_engine", side_effect=fake_engine),
            patch.object(project, "launch"),
        ):
            self.invoke(["--run", "--skip-system-deps"])

        self.assertEqual(order, [("engine", False)])

    def test_ui_worktree_git_operations_survive_submodule_pin_changes(self):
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
