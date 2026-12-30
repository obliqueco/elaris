# SPDX-License-Identifier: GPL-3.0-only

import argparse
import os
import unittest
from pathlib import Path
from unittest import mock

from elaris_cli import project, shots


def arguments(**overrides) -> argparse.Namespace:
    values = {"out": Path("out"), "only": None, "gallery": False, "baseline": None, "scale": None, "tolerance": None, "font": None}
    return argparse.Namespace(**{**values, **overrides})


class ShotsTests(unittest.TestCase):
    def test_defaults_set_only_the_output_folder(self) -> None:
        self.assertEqual(shots.shots_environment(arguments()), {"ELARIS_SETTINGS_SHOTS": str(Path("out").resolve())})

    def test_options_become_the_variables_the_capture_test_reads(self) -> None:
        environment = shots.shots_environment(
            arguments(only="tabs", baseline=Path("before"), scale=1.25, tolerance=0, font="IBM Plex Mono")
        )
        self.assertEqual(environment["ELARIS_SETTINGS_ONLY"], "tabs")
        self.assertEqual(environment["ELARIS_SHOTS_BASELINE"], str(Path("before").resolve()))
        self.assertEqual(environment["ELARIS_SETTINGS_SCALE"], "1.25")
        self.assertEqual(environment["ELARIS_SHOTS_TOLERANCE"], "0")
        self.assertEqual(environment["ELARIS_SETTINGS_FONT"], "IBM Plex Mono")

    def test_gallery_flag_selects_the_gallery_surfaces(self) -> None:
        self.assertEqual(shots.shots_environment(arguments(gallery=True))["ELARIS_SETTINGS_ONLY"], "gallery")

    def test_missing_baseline_folder_is_an_error(self) -> None:
        with self.assertRaises(SystemExit):
            shots.shots(arguments(baseline=Path("/nonexistent-baseline")))


class GalleryLaunchTests(unittest.TestCase):
    def test_gallery_is_refused_in_release_builds(self) -> None:
        with self.assertRaises(SystemExit):
            project.launch(argparse.Namespace(gallery=True, release=True))

    def test_gallery_runs_ui_only_with_the_gallery_variable(self) -> None:
        args = argparse.Namespace(gallery=True, release=False, ui=False, linux_ui=False, jobs=None, url=None, rune_args=[])
        with (
            mock.patch.dict(os.environ, {}, clear=False),
            mock.patch.object(project, "sync_workspace_lockfile"),
            mock.patch.object(project, "_run_artifacts_are_current", return_value=True),
            mock.patch.object(project, "run") as run,
        ):
            project.launch(args)
            self.assertEqual(os.environ["ELARIS_GALLERY"], "1")
            os.environ.pop("ELARIS_GALLERY")
        self.assertTrue(args.ui)
        run.assert_called_once()


if __name__ == "__main__":
    unittest.main()
