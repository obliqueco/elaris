"""Tests that routine browser builds skip bridge test executables."""

import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from cli import parser
from elaris_cli import engine


class EngineBuildTargetTests(unittest.TestCase):
    def build_targets(self, include_tests: bool, *, observe=None) -> tuple[str, ...]:
        with tempfile.TemporaryDirectory() as directory:
            engine_dir = Path(directory) / "ladybird"
            (engine_dir / ".git").mkdir(parents=True)
            with (
                patch.object(engine, "ENGINE", engine_dir),
                patch.object(engine, "dependencies_are_current", return_value=True),
                patch.object(engine.patches, "ensure_patches_apply"),
                patch.object(engine, "prepare_ladybird_paths"),
                patch.object(engine, "require"),
                patch.object(engine.cpp, "cpp_configure"),
                patch.object(engine.subprocess, "run"),
                patch.object(engine, "run_step", side_effect=observe) as run_step,
            ):
                engine.build_for_elaris("6", include_tests=include_tests)

        arguments = run_step.call_args.args
        target_index = arguments.index("--target")
        return arguments[target_index + 1 :]

    def test_ccache_dispatch_is_scoped_to_native_build(self):
        for hosts, prefix in (("", None), ("localhost", "distcc")):
            with self.subTest(hosts=hosts), patch.dict(os.environ, {"DISTCC_HOSTS": hosts}, clear=True):
                def observe(*_):
                    self.assertEqual(os.environ["CCACHE_BASEDIR"], str(engine.ROOT))
                    self.assertEqual(os.environ.get("CCACHE_PREFIX"), prefix)

                self.build_targets(False, observe=observe)
                self.assertEqual(dict(os.environ), {"DISTCC_HOSTS": hosts})

    def test_default_build_only_builds_browser_runtime_targets(self) -> None:
        targets = self.build_targets(include_tests=False)
        self.assertEqual(targets, engine.RUNTIME_TARGETS)
        self.assertFalse(set(targets) & set(engine.TEST_TARGETS))

    def test_test_executables_are_opt_in(self) -> None:
        targets = self.build_targets(include_tests=True)
        self.assertEqual(targets, (*engine.RUNTIME_TARGETS, *engine.TEST_TARGETS))

    def test_engine_build_cli_parses_test_opt_in(self) -> None:
        ordinary = parser().parse_args(["engine", "build"])
        with_tests = parser().parse_args(["engine", "build", "--tests"])
        self.assertFalse(ordinary.tests)
        self.assertTrue(with_tests.tests)


if __name__ == "__main__":
    unittest.main()
