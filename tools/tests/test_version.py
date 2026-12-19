import unittest
from unittest.mock import patch

from tools.elaris_cli.version import fixture_versions


class FixtureVersionTests(unittest.TestCase):
    def test_adjacent_versions_follow_the_manifest_channel(self):
        for current, expected in [
            ("0.1.0-alpha.8", ("alpha", "0.1.0-alpha.7", "0.1.0-alpha.8")),
            ("0.1.0-beta.1", ("beta", "0.1.0-beta.1", "0.1.0-beta.2")),
            ("1.2.0", ("stable", "1.2.0", "1.2.1")),
            ("1.2.4", ("stable", "1.2.3", "1.2.4")),
        ]:
            with self.subTest(current=current), patch(
                "tools.elaris_cli.version.application_version", return_value=current
            ):
                self.assertEqual(fixture_versions(), expected)
