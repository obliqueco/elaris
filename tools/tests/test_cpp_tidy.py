# SPDX-License-Identifier: GPL-3.0-only

import io
import subprocess
import unittest
from contextlib import redirect_stdout
from unittest import mock

from elaris_cli import cpp
from elaris_cli.common import ROOT


def finished(source, code):
    return subprocess.CompletedProcess(source, code, stdout=f"checked {source[-1]}\n", stderr="")


class TidySourcesTests(unittest.TestCase):
    sources = [ROOT / "bridge" / "src" / name for name in ("a.cpp", "b.cpp", "c.cpp")]

    def run_tidy(self, failing=()):
        def fake(command, **_):
            return finished(command, 1 if command[-1].endswith(tuple(failing)) else 0)

        output = io.StringIO()
        with (
            mock.patch.object(cpp, "command_path", return_value="clang-tidy"),
            mock.patch.object(cpp.subprocess, "run", side_effect=fake) as run,
            redirect_stdout(output),
        ):
            try:
                cpp.tidy_sources(self.sources)
                error = None
            except SystemExit as exit:
                error = str(exit)
        return run, output.getvalue(), error

    def test_each_file_gets_its_own_invocation_and_output_stays_in_order(self):
        run, output, error = self.run_tidy()
        self.assertIsNone(error)
        self.assertEqual(run.call_count, len(self.sources))
        self.assertEqual(
            [line for line in output.splitlines() if line.startswith("== ")],
            [f"== bridge/src/{name}" for name in ("a.cpp", "b.cpp", "c.cpp")],
        )

    def test_one_failing_file_fails_the_run_and_is_named(self):
        _, _, error = self.run_tidy(failing=("b.cpp",))
        self.assertIn("1 file(s)", error)
        self.assertIn("bridge/src/b.cpp", error)
        self.assertNotIn("a.cpp", error)


if __name__ == "__main__":
    unittest.main()
