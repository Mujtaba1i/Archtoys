"""Tests for add_contributor.py: who is thanked for a pull request, and how."""
import os
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import add_contributor as c  # noqa: E402

BASE = ("# Supporters\n\n## Code contributors\n\nThanks.\n\n" + c.MARK + " by the release. -->\n\n"
        "## Thank you\n\n<!-- New supporters are added below this line -->\n- **Jo**\n")


def add(content, number, login, title):
    return c.add(content, number, login, title, "Mujtaba1i/Archtoys", "Mujtaba1i")


class AddContributor(unittest.TestCase):
    def test_a_contributor_is_thanked_above_the_supporters(self):
        new, note = add(BASE, "95", "william7r", "FIX: the frozen screen stays sharp")
        line = ("- **[@william7r](https://github.com/william7r)**: "
                "[#95](https://github.com/Mujtaba1i/Archtoys/pull/95) the frozen screen stays sharp <!-- gh:william7r -->")
        self.assertIn(line + "\n\n## Thank you", new)
        self.assertTrue(new.endswith("- **Jo**\n"), "the supporters' list stays last, where their Action adds")
        self.assertIn("Thank you, william7r", note)

    def test_a_second_pull_request_joins_their_line(self):
        new, _ = add(BASE, "95", "william7r", "FIX: one")
        new, _ = add(new, "99", "william7r", "FIX: two")
        self.assertEqual(new.count("gh:william7r"), 1)
        self.assertIn("pull/95) one · [#99](https://github.com/Mujtaba1i/Archtoys/pull/99) two <!-- gh:william7r -->", new)
        again, note = add(new, "99", "william7r", "FIX: two")
        self.assertIsNone(again)
        self.assertIn("already listed", note)

    def test_two_people_keep_the_order_they_came_in(self):
        new, _ = add(BASE, "95", "william7r", "one")
        new, _ = add(new, "96", "sara", "two")
        self.assertLess(new.index("gh:william7r"), new.index("gh:sara"))
        self.assertIn("gh:sara -->\n\n## Thank you", new)

    def test_the_owner_and_bots_are_not_thanked(self):
        self.assertIsNone(add(BASE, "82", "mujtaba1i", "FEATURE: names")[0])
        self.assertIsNone(add(BASE, "85", "dependabot[bot]", "Bump x")[0])

    def test_a_title_shows_as_typed(self):
        new, _ = add(BASE, "97", "sara", "FIX: <img src=x> [click](http://evil)\nsecond line")
        self.assertIn(r"\<img src=x\> \[click\]\(http://evil\) second line", new)
        self.assertNotIn(" <img", new)

    def test_odd_names_are_refused(self):
        self.assertIsNone(add(BASE, "98", "bad name](http://x)", "t")[0])
        self.assertIsNone(add(BASE, "x", "sara", "t")[0])

    def test_a_lost_marker_is_reported(self):
        new, note = add("# Supporters\n", "95", "william7r", "t")
        self.assertIsNone(new)
        self.assertIn("lost its marker", note)

    def test_the_release_feeds_it_merge_commits(self):
        here = os.path.dirname(os.path.abspath(__file__))
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, c.FILE), "w") as f:
                f.write(BASE)
            merges = ("Merge pull request #95 from william7r/mixed-scaling\x1f\nFIX: sharp frozen screen\n\x1e"
                      "Merge pull request #85 from Mujtaba1i/dependabot/cargo/x\x1fBump: x\x1e")
            env = dict(os.environ, GITHUB_REPOSITORY="Mujtaba1i/Archtoys", GITHUB_REPOSITORY_OWNER="Mujtaba1i")
            subprocess.run([sys.executable, os.path.join(here, "add_contributor.py")], input=merges, text=True,
                           cwd=d, env=env, check=True, capture_output=True)
            with open(os.path.join(d, c.FILE)) as f:
                out = f.read()
        self.assertIn("[#95](https://github.com/Mujtaba1i/Archtoys/pull/95) sharp frozen screen", out)
        self.assertNotIn("#85", out)


if __name__ == "__main__":
    unittest.main()
