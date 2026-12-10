"""bot_issue.py: one issue per automation, reopened instead of opened again."""
import json
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import bot_issue  # noqa: E402


class FakeGh:
    def __init__(self, issues):
        self.issues, self.calls = issues, []

    def __call__(self, args):
        self.calls.append(args)
        if args[:2] == ["issue", "list"]:
            return json.dumps(self.issues)
        if args[:2] == ["issue", "create"]:
            return "https://github.com/o/r/issues/9\n"
        return ""


class Issues(unittest.TestCase):
    def test_the_first_failure_opens_the_issue(self):
        gh = FakeGh([{"number": 3, "state": "CLOSED", "title": "Other"}])
        self.assertEqual(bot_issue.failed(gh, "CI failed on main", "body"), "opened https://github.com/o/r/issues/9")

    def test_a_later_failure_reopens_the_newest_closed_one(self):
        gh = FakeGh([{"number": 4, "state": "CLOSED", "title": "CI failed on main"},
                     {"number": 7, "state": "CLOSED", "title": "CI failed on main"}])
        self.assertEqual(bot_issue.failed(gh, "CI failed on main", "body", "still"), "reopened issue #7")
        self.assertIn(["issue", "reopen", "7"], gh.calls)
        self.assertIn(["issue", "comment", "7", "--body", "body"], gh.calls)
        self.assertFalse(any(c[:2] == ["issue", "create"] for c in gh.calls))

    def test_an_open_one_gets_a_comment(self):
        gh = FakeGh([{"number": 7, "state": "CLOSED", "title": "T"}, {"number": 5, "state": "OPEN", "title": "T"}])
        self.assertEqual(bot_issue.failed(gh, "T", "body", "still"), "commented on issue #5")
        self.assertEqual(gh.calls[-1], ["issue", "comment", "5", "--body", "still"])

    def test_a_pass_closes_only_an_open_one(self):
        gh = FakeGh([{"number": 5, "state": "OPEN", "title": "T"}])
        self.assertEqual(bot_issue.passed(gh, "T", "ok"), "closed issue #5")
        gh = FakeGh([{"number": 5, "state": "CLOSED", "title": "T"}])
        self.assertEqual(bot_issue.passed(gh, "T", "ok"), "")
        self.assertEqual(len(gh.calls), 1)


if __name__ == "__main__":
    unittest.main()
