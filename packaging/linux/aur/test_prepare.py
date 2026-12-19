#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only

import unittest

from prepare import RELEASE_URL, recipe


def release(tag):
    name = f"Elaris-{tag[1:]}-linux-x86_64.tar.gz"
    return {
        "draft": False,
        "prerelease": "-beta." in tag,
        "immutable": True,
        "tag_name": tag,
        "assets": [{
            "name": name,
            "state": "uploaded",
            "browser_download_url": f"{RELEASE_URL}/{tag}/{name}",
            "digest": "sha256:" + "a" * 64,
        }],
    }


class AurRecipeTests(unittest.TestCase):
    def test_stable_recipe_pins_archive_and_hash(self):
        data = release("v0.1.0")
        result = recipe(data["tag_name"], [[data]], False)
        self.assertIn("pkgver=0.1.0", result)
        self.assertIn(data["assets"][0]["browser_download_url"], result)
        self.assertIn("a" * 64, result)
        self.assertNotIn("SKIP", result)

    def test_initial_beta_requires_explicit_opt_in(self):
        data = release("v0.1.0-beta.10")
        with self.assertRaisesRegex(ValueError, "before the first stable"):
            recipe(data["tag_name"], [[data]], False)
        self.assertIn("pkgver=0.1.0beta.10", recipe(data["tag_name"], [[data]], True))

    def test_beta_after_stable_denied_even_on_another_page(self):
        beta = release("v0.2.0-beta.1")
        with self.assertRaisesRegex(ValueError, "before the first stable"):
            recipe(beta["tag_name"], [[beta], [release("v0.1.0")]], True)

    def test_draft_mutable_and_mislabeled_releases_denied(self):
        for bad in [{"draft": True}, {"immutable": False}, {"prerelease": True}]:
            data = release("v0.1.0") | bad
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                recipe(data["tag_name"], [[data]], False)

    def test_invalid_and_off_channel_tags_denied(self):
        for tag in ("v0.1.0-alpha.6", "v0.1.0-canary", "v0.1.0-beta.01", "v0.1.0\n"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                recipe(tag, [], True)

    def test_missing_or_bad_asset_denied(self):
        for bad in ({"name": "other.tar.gz"}, {"digest": None},
                    {"browser_download_url": "https://example.org/other"}, {"state": "new"}):
            data = release("v0.1.0")
            data["assets"][0].update(bad)
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                recipe(data["tag_name"], [[data]], False)


if __name__ == "__main__":
    unittest.main()
