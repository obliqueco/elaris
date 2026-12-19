# SPDX-License-Identifier: GPL-3.0-only

import unittest
from unittest.mock import patch

from elaris_cli import doctor


def missing():
    raise SystemExit("elaris: cmake not found")


class DoctorTests(unittest.TestCase):
    def test_passing_check_reports_its_detail(self):
        finding = doctor.attempt("x", lambda: "1.2", "fix it")
        self.assertEqual((finding.status, finding.detail), ("ok", "1.2"))

    def test_required_failure_keeps_the_reason_and_fix(self):
        finding = doctor.attempt("cmake", missing, "install cmake")
        self.assertEqual((finding.status, finding.detail, finding.fix), ("fail", "cmake not found", "install cmake"))

    def test_optional_failure_only_warns(self):
        self.assertEqual(doctor.attempt("cmake", missing, "install cmake", required=False).status, "warn")

    def test_ui_only_skips_the_engine_checks(self):
        with patch.object(doctor, "attempt", side_effect=lambda name, *_, **__: doctor.Finding(name, "ok")):
            names = {finding.name for finding in doctor.findings(ui_only=True)}
        self.assertNotIn("Ladybird checkout", names)

    def test_missing_required_tool_fails_the_command(self):
        failing = [doctor.Finding("git", "fail", "git not found", "install Git")]
        with patch.object(doctor, "findings", return_value=failing), self.assertRaises(SystemExit) as raised:
            doctor.doctor(type("Args", (), {"ui": True})())
        self.assertIn("1 required", raised.exception.code)


if __name__ == "__main__":
    unittest.main()
