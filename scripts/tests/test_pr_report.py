import importlib.util
import os
from pathlib import Path
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("report", Path(__file__).parents[1] / "pr_report.py")
report = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(report)

HEAD = "a" * 40
RUN = {"id": 70, "conclusion": "success", "head_sha": HEAD, "head_branch": "update/topic",
       "head_repository": {"id": 81, "full_name": "contributor/project"}}
PR = {"number": 42, "base": {"ref": "main", "sha": "b" * 40}, "head": {"sha": HEAD, "ref": "update/topic", "repo": {"id": 81}},
      "changed_files": 1, "state": "open", "additions": 4, "deletions": 1}
FILE = {"filename": "crates/sync/src/git.rs", "changes": 5, "status": "modified",
        "patch": "@@ -11,2 +11,5 @@\n context\n-old\n+first\n+second\n+third\n+last"}


@patch.dict(os.environ, GITHUB_REPOSITORY="example/project")
class ReportTest(unittest.TestCase):
    def test_only_added_lines_and_correct_new_line_number(self):
        patch_text = "@@ -3,2 +7,2 @@\n-\u202eold\n context\n+new\n@@ -13 +23,2 @@\n any\n+\u202ehidden"
        self.assertEqual(report.signals(dict(FILE, patch=patch_text)), {"Directional control": 24})
        self.assertFalse(report.signals(dict(FILE, patch="@@ -1 +0,0 @@\n-\u202eremoved")))

    def test_signals_do_not_echo_patch_or_markdown(self):
        text = "A" * 2048
        file = dict(FILE, filename="bad\x60@maintainer\n\u202e.exe", patch="@@ -0,0 +1 @@\n+" + text)
        body = report.render(PR, [file], "Passed")
        for token in ("@maintainer", "\u202e", text):
            self.assertNotIn(token, body)
        for cue in ("Directional control", "Compiled file", "encoded-looking", "minified", "Passed"):
            self.assertIn(cue, body)

    def test_review_notes_include_sensitive_renames_and_incomplete_coverage(self):
        file = dict(FILE, previous_filename=".github/workflows/release.yml", patch=None)
        body = report.render(dict(PR, changed_files=1001), [file], "Passed")
        for cue in ("Partial diff", "CI and releases", "Credentials and sync", "Large change"):
            self.assertIn(cue, body)

    def test_binary_addition_with_zero_text_lines_marks_coverage_partial(self):
        file = {"filename": "art.png", "changes": 0, "status": "added"}
        body = report.render(PR, [file], "Passed")
        self.assertIn("Partial diff", body)
        self.assertIn("without a text patch · 1", body)
        self.assertNotIn("No additional review signals", body)

    def test_large_doc_change_only_reports_size(self):
        body = report.render(dict(PR, additions=1200), [dict(FILE, filename="intro.md")], "Passed")
        self.assertIn("Large change", body)
        self.assertNotIn("No additional review signals", body)

    def test_failed_job_is_not_reported_as_a_confirmed_finding(self):
        self.assertIn("job error", report.review_status(dict(RUN, conclusion="failure")))
        self.assertNotIn("Passed", report.review_status(dict(RUN, conclusion="timed_out")))
        self.assertIn("/actions/runs/70", report.review_status(RUN))

    def test_comment_is_updated_once_and_only_when_changed(self):
        comments = [{"body": report.MARKER, "user": {"login": "someone-else"}, "id": 1}]
        writes = []

        def fake(path, method="GET", body=None):
            if method != "GET":
                writes.append((method, path))
                if method == "POST":
                    comments.append({"user": {"login": "github-actions[bot]"}, "id": 17})
                comments[-1]["body"] = body
            elif path.startswith("pulls?"):
                self.assertIn("head=contributor%3Aupdate%2Ftopic", path)
                return [PR]
            elif path == "pulls/42":
                return PR
            elif "/files?" in path:
                return [FILE]
            elif "/comments?" in path:
                return comments
            else:
                self.fail(path)

        with patch.object(report, "api", side_effect=fake):
            report.main({"workflow_run": dict(RUN, pull_requests=[])})
            report.main({"workflow_run": RUN})
            comments[-1]["body"] = report.MARKER + "\nold"
            report.main({"workflow_run": dict(RUN, pull_requests=[{"number": 42}])})
        self.assertEqual(writes, [("POST", "issues/42/comments"), ("PATCH", "issues/comments/17")])
        self.assertEqual(comments[0]["id"], 1)

    def test_ignore_old_push_closed_or_retargeted_pr(self):
        for pr in (dict(PR, state="closed"), dict(PR, base={"ref": "next"}),
                   dict(PR, head=dict(PR["head"], repo={"id": 99})),
                   dict(PR, head={"sha": "c" * 40})):
            with patch.object(report, "api", return_value=pr) as api:
                report.publish(42, RUN)
                api.assert_called_once_with("pulls/42")

    def test_new_push_while_rendering_never_posts_the_old_report(self):
        with patch.object(report, "api", side_effect=[
                PR, [FILE], [], dict(PR, head={"sha": "c" * 40})]) as api:
            report.publish(42, RUN)
            self.assertEqual(api.call_count, 4)

    def test_reads_more_than_one_page_of_files(self):
        with patch.object(report, "api", side_effect=[[FILE] * 100, [FILE]]) as api:
            self.assertEqual(len(list(report.pages("pulls/42/files", 10))), 101)
            api.assert_called_with("pulls/42/files?per_page=100&page=2")
