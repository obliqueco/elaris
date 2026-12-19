"""Tests for the Sparkle bundle-version allocator."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "packaging/macos"))
from sparkle import build_version


class SparkleVersionTests(unittest.TestCase):
    def test_versions_increase_across_channels_and_core_versions(self):
        ordered = [
            "0.1.0-alpha.5", "0.1.0-alpha.6", "0.1.0-alpha.10", "0.1.0-beta.1",
            "0.1.0", "0.1.1-alpha.1", "0.2.0-alpha.1", "1.0.0-alpha.1",
        ]
        mapped = [tuple(map(int, build_version(version).split("."))) for version in ordered]
        self.assertEqual(mapped, sorted(set(mapped)))

    def test_invalid_or_exhausted_version_components_are_rejected(self):
        for version in ("0.1.0-nightly.1", "0.1.0-alpha.0", "0.1.0-beta.40", "0.100.0", "99.99.0", "0.1.0+local"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                build_version(version)
