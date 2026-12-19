# SPDX-License-Identifier: GPL-3.0-only

import tempfile
import unittest
from pathlib import Path

from check_ui_source import external_ui_sources, stale_clippy_configs

FORK_SOURCE = "git+https://github.com/elarisbrowser/rune?rev=" + "a" * 40 + "#" + "a" * 40


class UiSourceTests(unittest.TestCase):
    def test_in_repo_and_registry_packages_pass(self):
        lock = {"package": [{"name": "elaris-ui"}, {"name": "serde", "source": "registry+https://github.com/rust-lang/crates.io-index"}]}
        self.assertEqual(external_ui_sources(lock), [])

    def test_fork_git_source_is_reported(self):
        lock = {"package": [{"name": "winit", "source": FORK_SOURCE}]}
        self.assertEqual(external_ui_sources(lock), [f"winit ({FORK_SOURCE})"])

    def test_other_git_sources_pass(self):
        lock = {"package": [{"name": "x", "source": "git+https://github.com/example/other?rev=1#1"}]}
        self.assertEqual(external_ui_sources(lock), [])

    def test_clippy_configs_must_match_the_reference(self):
        with tempfile.TemporaryDirectory() as tmp:
            crates = Path(tmp)
            for name, config in (("elaris-ui", "a"), ("elaris-ui-core", "a"), ("elaris-ui-gpu", "b"), ("elaris-ui-text", None)):
                (crates / name).mkdir()
                (crates / name / "Cargo.toml").write_text("")
                if config:
                    (crates / name / "clippy.toml").write_text(config)
            self.assertEqual(stale_clippy_configs(crates), ["elaris-ui-gpu", "elaris-ui-text"])


if __name__ == "__main__":
    unittest.main()
