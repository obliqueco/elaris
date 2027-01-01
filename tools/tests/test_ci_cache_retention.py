# SPDX-License-Identifier: GPL-3.0-only
import io
import json
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

from tools import ci_cache_retention as retention

PREFIX = "v0-rust-check-Linux-x64-cbfba9f0-"
OLD = {"id": 10, "version": "archive", "ref": "refs/heads/main", "key": PREFIX + "90c88d35",
       "created_at": "2027-01-01T01:00:00Z", "last_accessed_at": "2027-01-01T01:30:00Z", "size_in_bytes": 512 * 1024**2}
NEW = {**OLD, "id": 11, "key": PREFIX + "357d0329", "created_at": "2027-01-01T02:00:00Z",
       "last_accessed_at": "2027-01-01T03:00:15.223Z"}
JOB = {"id": 20, "name": "Check (ubuntu-26.04)", "started_at": "2027-01-01T03:00:00Z", "conclusion": "success"}
RUN = {"event": "push", "conclusion": "success", "head_branch": "main", "run_attempt": 1,
       "head_repository": {"full_name": "obliqueco/elaris"}, "path": ".github/workflows/ci.yml"}
HIT = f'2027-01-01T03:00:15.223Z Restored from cache key "{NEW["key"]}" full match: true.\r\n'.encode()


class CacheRetentionTests(unittest.TestCase):
    def test_workspace_pruning_requires_a_verified_hit_and_preserves_recent_builds(self) -> None:
        prefix = "rust-path-v2-check-Linux-X64-0123456789abcdef-"
        old = {**OLD, "id": 21, "key": prefix + "1" * 64}
        recent = {**old, "id": 22, "key": prefix + "2" * 64, "last_accessed_at": "2027-01-01T02:50:00Z"}
        previous = {**old, "id": 23, "key": prefix + "3" * 64, "created_at": "2027-01-01T01:20:00Z"}
        newest = {**NEW, "id": 24, "key": prefix + "4" * 64}
        hit = f'2027-01-01T03:00:15Z Restored Rust path dependencies from {newest["key"]}\r\n'.encode()
        caches = [old, recent, previous, newest,
                  {**old, "id": 25, "key": old["key"].replace("X64", "ARM64")},
                  {**old, "id": 26, "key": old["key"].replace("0123", "abcd")},
                  {**old, "id": 27, "version": "other"},
                  {**old, "id": 28, "ref": "refs/pull/2/merge"},
                  {**old, "id": 29, "key": "rust-path-v1-" + "5" * 64}]
        with patch.object(retention, "api", return_value=hit + HIT) as api:
            self.assertEqual(retention.candidates(caches, JOB), [(old, newest)])
            api.assert_called_once()
            self.assertEqual(retention.candidates([OLD, NEW, *caches], JOB), [(OLD, NEW), (old, newest)])
            self.assertEqual(retention.candidates(caches, {**JOB, "name": "Browser tests"}), [])
            self.assertEqual(retention.candidates([old, newest], JOB), [])
        for log in (HIT, hit * 2, hit + b"Not reusing Rust path dependencies: mismatch",
                    hit.replace(newest["key"].encode(), previous["key"].encode())):
            with patch.object(retention, "api", return_value=log):
                self.assertEqual(retention.candidates(caches, JOB), [])
        changed = {**old, "last_accessed_at": JOB["started_at"]}
        self.assertEqual(retention.candidates([changed, previous, newest], JOB, restored_key=newest["key"]), [])

    def test_each_platform_prunes_only_its_own_verified_dependencies(self) -> None:
        for job, family in (("windows / Windows x64", "windows-x64-windows-Windows_NT-x64"),
                            ("macos / macOS validation", "bridge-macos-macos-Darwin-arm64")):
            prefix = f"v0-rust-{family}-12345678-"
            old = {**OLD, "key": prefix + "00000000"}
            new = {**NEW, "key": prefix + "11111111"}
            caches = [old, new, {**OLD, "id": 15}, {**NEW, "id": 16}]
            with patch.object(retention, "api", return_value=HIT.replace(NEW["key"].encode(), new["key"].encode())):
                self.assertEqual(retention.candidates(caches, {**JOB, "name": job}), [(old, new)])
                self.assertEqual(retention.candidates(caches, {**JOB, "name": "windows-native / Windows x64"}), [])
                self.assertEqual(retention.candidates(caches, JOB), [])

    def test_only_older_matching_main_entries_are_candidates(self) -> None:
        others = [
            {**OLD, "id": 12, "version": "other"},
            {**OLD, "id": 13, "ref": "refs/pull/8/merge"},
            {**OLD, "id": 14, "key": PREFIX + "aaaaaaaa", "last_accessed_at": JOB["started_at"]},
        ]
        for number, key in enumerate((
            "v0-rust-check-Linux-x64-aaaabbbb-90c88d35",
            "v0-rust-check-Linux-arm64-cbfba9f0-90c88d35",
            "v0-rust-browser-tests-Linux-x64-cbfba9f0-90c88d35",
            "v0-rust-bridge-linux-2026.11.12-linux-bridge-Linux-x64-36c4dcae-357d0329",
            "v0-rust-windows-x64-windows-Windows_NT-x64-e5e14161-39e1bf27",
            "rust-path-v1-b5ffae58", "windows-vcpkg-x64-windows-llvm22", PREFIX + "90c88d35-extra",
        ), 15):
            others.append({**OLD, "id": number, "key": key})
        with patch.object(retention, "api", return_value=HIT):
            self.assertEqual(retention.candidates([NEW, *others, OLD], JOB), [(OLD, NEW)])

    def test_require_unambiguous_exact_restore_of_newest_existing_cache(self) -> None:
        for log in (b"", HIT.replace(b"true", b"false"), HIT * 2, HIT.replace(b"357d0329", b"90c88d35")):
            with self.subTest(log=log), patch.object(retention, "api", return_value=log):
                self.assertEqual(retention.candidates([OLD, NEW], JOB), [])
        with patch.object(retention, "api", return_value=HIT):
            for entries in ([OLD], [OLD, NEW, {**NEW, "id": 12, "version": "other"}],
                            [OLD, {**NEW, "created_at": JOB["started_at"]}]):
                self.assertEqual(retention.candidates(entries, JOB), [])
            for result in ("skipped", "cancelled", "failure"):
                self.assertEqual(retention.candidates([OLD, NEW], {**JOB, "conclusion": result}), [])

    def test_reject_incomplete_or_overlapping_pages(self) -> None:
        page = {"total_count": 2, "actions_caches": [OLD]}
        for pages in ([], [page], [page, page], [page, {"total_count": 1, "actions_caches": [NEW]}],
                      [{"actions_caches": []}], [{"total_count": False, "actions_caches": []}],
                      [{"total_count": 0, "actions_caches": {}}], [{"message": "Unavailable"}]):
            with self.subTest(pages=pages), patch.object(retention, "api", return_value=json.dumps(pages)), \
                    self.assertRaises(ValueError):
                retention.inventory()

    def test_reject_invalid_cache_ids_and_sizes(self) -> None:
        for cache in ({"id": 1}, {"size_in_bytes": 1}, {**OLD, "id": True},
                      *({**OLD, "size_in_bytes": size} for size in (None, True, "1", 1.0, -1))):
            pages = [{"total_count": 1, "actions_caches": [cache]}]
            with self.subTest(cache=cache), patch.object(retention, "api", return_value=json.dumps(pages)), \
                    self.assertRaises(ValueError):
                retention.inventory()

    def test_reject_untrusted_or_unsuccessful_runs_before_reading_jobs(self) -> None:
        for changes in ({"event": "pull_request"}, {"head_branch": "other"}, {"conclusion": "failure"}, {"run_attempt": 2},
                        {"path": ".github/workflows/release.yml"}, {"head_repository": {"full_name": "fork/elaris"}}):
            with patch.object(sys, "argv", ["report", "1"]), patch.object(
                retention, "api", return_value=json.dumps({**RUN, **changes})
            ) as api, self.assertRaises(ValueError):
                retention.main()
            self.assertEqual(api.call_count, 1)

    def test_pruning_rechecks_newest_and_unambiguous_restore_after_log_lookup(self) -> None:
        def request(endpoint: str, *options: str, repository: str = retention.REPOSITORY) -> bytes:
            self.assertEqual(repository, retention.REPOSITORY)
            self.assertNotIn("DELETE", options)
            if endpoint == "jobs/20/logs":
                caches.append(extra)
                return HIT
            responses = {
                "runs/1": RUN,
                "runs/1/jobs?per_page=100": {"jobs": [JOB]},
                "caches?per_page=100": [{"total_count": len(caches), "actions_caches": caches}],
            }
            return json.dumps(responses[endpoint]).encode()

        for extra in (
            {**NEW, "id": 12, "key": PREFIX + "aaaaaaaa", "created_at": "2027-01-01T03:00:10Z"},
            {**NEW, "id": 12, "version": "other"},
        ):
            caches = [OLD, NEW]
            with self.subTest(extra=extra), patch.object(sys, "argv", ["report", "1", "--prune", "10:11"]), \
                    patch.object(retention, "api", side_effect=request), redirect_stdout(io.StringIO()):
                retention.main()
                self.assertEqual(caches, [OLD, NEW, extra])

    def test_pruning_skips_second_delete_when_shared_replacement_disappears(self) -> None:
        second = {**OLD, "id": 12, "key": PREFIX + "aaaaaaaa"}
        caches = [OLD, second, NEW]
        deleted = []

        def request(endpoint: str, *options: str, repository: str = retention.REPOSITORY) -> bytes:
            self.assertEqual(repository, retention.REPOSITORY)
            if options == ("--method", "DELETE"):
                deleted.append(endpoint)
                caches[:] = [second]
                return b""
            if endpoint == "jobs/20/logs":
                return HIT
            responses = {
                "runs/1": RUN,
                "runs/1/jobs?per_page=100": {"jobs": [JOB]},
                "caches?per_page=100": [{"total_count": len(caches), "actions_caches": caches}],
            }
            return json.dumps(responses[endpoint]).encode()

        with patch.object(sys, "argv", ["report", "1", "--prune", "10:11 12:11"]), \
                patch.object(retention, "api", side_effect=request), redirect_stdout(io.StringIO()):
            retention.main()
        self.assertEqual(deleted, ["caches/10"])

    def test_report_is_read_only_and_pruning_rechecks_both_ids(self) -> None:
        deleted = []
        other = {**OLD, "id": 42, "key": "windows-vcpkg-x64-windows-llvm22", "size_in_bytes": 7 * retention.GIB}
        caches = [OLD, NEW, other]
        evict_during_lookup = False

        def request(endpoint: str, *options: str, repository: str = retention.REPOSITORY) -> bytes:
            self.assertEqual(repository, retention.REPOSITORY)
            if options == ("--method", "DELETE"):
                deleted.append(endpoint)
                return b""
            if endpoint == "jobs/20/logs":
                if evict_during_lookup:
                    caches.remove(NEW)
                return HIT
            responses = {
                "runs/1": RUN,
                "runs/1/jobs?per_page=100": {"jobs": [JOB]},
                "caches?per_page=100": [{"total_count": len(caches), "actions_caches": [c]} for c in caches],
            }
            return json.dumps(responses[endpoint]).encode()

        with tempfile.TemporaryDirectory() as folder, patch.object(retention, "api", side_effect=request):
            output = Path(folder) / "output"
            summary = io.StringIO()
            with patch.dict(os.environ, GITHUB_OUTPUT=str(output)), patch.object(sys, "argv", ["report", "1"]), \
                    redirect_stdout(summary):
                retention.main()
            self.assertIn("::warning::", summary.getvalue())
            self.assertIn("Would remove", summary.getvalue())
            self.assertEqual(output.read_text(), "candidates=10:11\n")
            self.assertEqual(deleted, [])
            with patch.object(sys, "argv", ["report", "1", "--prune", "10:11 42:11"]), redirect_stdout(summary):
                for replacement in ({**NEW, "id": 15}, {**NEW, "created_at": JOB["started_at"]}):
                    caches[1] = replacement
                    retention.main()
                caches[1] = NEW
                caches[0] = {**OLD, "last_accessed_at": JOB["started_at"]}
                retention.main()
                caches[0] = OLD
                evict_during_lookup = True
                retention.main()
                self.assertEqual(deleted, [])
                evict_during_lookup = False
                caches.append(NEW)
                retention.main()
            self.assertEqual(deleted, ["caches/10"])
