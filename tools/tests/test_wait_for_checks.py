# SPDX-License-Identifier: GPL-3.0-only

import unittest
from pathlib import Path

from ci import wait_for_checks as w

WORKFLOWS = Path(__file__).resolve().parents[2] / ".github" / "workflows"


def check(name, status="completed", conclusion="success"):
    return {"name": name, "status": status, "conclusion": conclusion}


EXTERNAL = []


class ParseTests(unittest.TestCase):
    def workflow(self, file):
        return w.parse_workflow((WORKFLOWS / file).read_text())

    def test_unfiltered_and_filtered_triggers(self):
        self.assertIsNone(self.workflow("ci.yml").paths)
        bridge = self.workflow("ladybird-bridge-linux.yml")
        self.assertFalse(self.workflow("ladybird-bridge-macos.yml").triggered_by_pull_request)
        self.assertIn("bridge/**", bridge.paths)
        self.assertTrue(bridge.triggered_by_pull_request)
        self.assertFalse(self.workflow("release.yml").triggered_by_pull_request)

    def test_path_globs(self):
        self.assertTrue(w.glob_matches("bridge/**", "bridge/src/a.cpp"))
        self.assertTrue(w.glob_matches("crates/elaris-ui*/**", "crates/elaris-ui-gpu/src/lib.rs"))
        self.assertFalse(w.glob_matches("bridge/**", "src/bridge.rs"))
        self.assertTrue(w.glob_matches("Cargo.lock", "Cargo.lock"))

    def test_expected_depends_on_changed_files(self):
        flows = [self.workflow(p.name) for p in sorted(WORKFLOWS.glob("*.yml"))]
        docs = w.expected_workflows(flows, ["docs/README.md"])
        self.assertIn("CI", docs)
        self.assertNotIn("macOS validation", docs)
        self.assertNotIn("macOS validation", w.expected_workflows(flows, ["bridge/src/bridge.cpp"]))

    def test_bridge_docs_do_not_require_a_native_run_unless_sources_also_changed(self):
        bridge = self.workflow("ladybird-bridge-linux.yml")
        docs = ["bridge/README.md", "bridge/tests/notes.md"]
        self.assertEqual(w.expected_workflows([bridge], docs), [])
        self.assertEqual(w.expected_workflows([bridge], docs + ["bridge/src/bridge.cpp"]), [bridge.name])
        self.assertTrue(w.path_included(("bridge/**", "!bridge/**/*.md", "bridge/README.md"), docs[0]))



class ParseEdgeTests(unittest.TestCase):
    def test_inline_trigger_still_counts_and_always_runs(self):
        flow = w.parse_workflow("name: CI\non: [pull_request]\njobs: {}\n")
        self.assertTrue(flow.triggered_by_pull_request)
        self.assertIsNone(flow.paths)
        self.assertFalse(w.parse_workflow("name: R\non: [push]\n").triggered_by_pull_request)

    def test_a_comment_inside_paths_does_not_truncate_the_list(self):
        text = (
            "name: B\non:\n  pull_request:\n    paths:\n      - 'bridge/**'  # engine\n"
            "      # the vendored tree\n      - vendor/ladybird\n  push:\n"
        )
        flow = w.parse_workflow(text)
        self.assertEqual(flow.paths, ("bridge/**", "vendor/ladybird"))

    def test_an_unreadable_paths_shape_runs_for_every_change(self):
        flow = w.parse_workflow("name: B\non:\n  pull_request:\n    paths: [a, b]\n")
        self.assertIsNone(flow.paths)


class VerdictTests(unittest.TestCase):
    expected = ["CI", "Ladybird bridge (macOS)"]

    def run_workflows(self, *names, status="completed", conclusion="success"):
        return {name: {"status": status, "conclusion": conclusion} for name in names}

    def test_cheap_checks_passing_is_not_green_while_a_workflow_is_unregistered(self):
        checks = [check("Check (macos-15)"), *EXTERNAL]
        verdict = w.evaluate(self.expected, checks, self.run_workflows("CI"))
        self.assertEqual(verdict.state, "waiting")
        self.assertIn("Ladybird bridge (macOS)", verdict.detail)

    def test_codeql_is_ignored_whether_absent_running_or_failed(self):
        runs = self.run_workflows("CI", "Ladybird bridge (macOS)")
        checks = [check("Check (macos-15)"), check("Analyze (rust)", "in_progress", None), check("CodeQL", conclusion="failure")]
        self.assertEqual(w.evaluate(self.expected, checks, runs).state, "green")

    def test_running_check_waits_and_failure_fails(self):
        runs = self.run_workflows("CI", "Ladybird bridge (macOS)")
        running = [check("macOS bridge integration", "in_progress", None), *EXTERNAL]
        self.assertEqual(w.evaluate(self.expected, running, runs).state, "waiting")
        failed = [check("x", conclusion="failure"), *running]
        self.assertEqual(w.evaluate(self.expected, failed, runs).state, "failed")

    def test_a_registered_workflow_still_running_is_not_green(self):
        runs = {**self.run_workflows("CI"), "Ladybird bridge (macOS)": {"status": "in_progress", "conclusion": None}}
        checks = [check("Check (macos-15)"), *EXTERNAL]
        verdict = w.evaluate(self.expected, checks, runs)
        self.assertEqual(verdict.state, "waiting")
        self.assertIn("Ladybird bridge (macOS)", verdict.detail)

    def test_all_registered_and_passed_is_green(self):
        runs = self.run_workflows("CI", "Ladybird bridge (macOS)")
        checks = [check("Check (macos-15)"), check("CodeQL", conclusion="skipped"), *EXTERNAL]
        self.assertEqual(w.evaluate(self.expected, checks, runs).state, "green")


if __name__ == "__main__":
    unittest.main()
