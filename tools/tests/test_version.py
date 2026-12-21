import unittest
from unittest.mock import patch

from tools.elaris_cli.packaging import macos_release_channel
from tools.elaris_cli.release_channel import release_channel
from tools.elaris_cli.version import fixture_versions


class FixtureVersionTests(unittest.TestCase):
    def test_adjacent_versions_follow_the_manifest_channel(self):
        for current, expected in [
            ("0.1.0-alpha.8", ("alpha", "0.1.0-alpha.7", "0.1.0-alpha.8")),
            ("0.1.0-beta.1", ("beta", "0.1.0-beta.1", "0.1.0-beta.2")),
            ("0.1.0", ("beta", "0.1.0", "0.1.1")),
            ("1.2.0", ("stable", "1.2.0", "1.2.1")),
            ("1.2.4", ("stable", "1.2.3", "1.2.4")),
        ]:
            with self.subTest(current=current), patch(
                "tools.elaris_cli.version.application_version", return_value=current
            ):
                self.assertEqual(fixture_versions(), expected)

    def test_release_bundle_channel_matches_updater_policy(self):
        for version, expected in [
            ("0.1.0-alpha.7", "alpha"),
            ("0.1.0-beta.1", "beta"),
            ("0.1.0", "beta"),
            ("1.0.0", "stable"),
        ]:
            with self.subTest(version=version), patch(
                "tools.elaris_cli.packaging.application_version", return_value=version
            ):
                self.assertEqual(macos_release_channel(), expected)
                self.assertEqual(macos_release_channel(canary=True), "canary")

    def test_release_channel_classification(self):
        for version, channel in [
            ("0.1.0-alpha.7", "alpha"),
            ("0.1.0-beta.10", "beta"),
            ("0.1.0", "beta"),
            ("0.9.12", "beta"),
            ("1.0.0-beta.1", "beta"),
            ("1.0.0", "stable"),
        ]:
            with self.subTest(version=version):
                self.assertEqual(release_channel(version), channel)
        for version in ("v0.1.0", "0.01.0", "0.1.0-beta.0", "0.1.0-rc.1", "0.1.0\n"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                release_channel(version)
