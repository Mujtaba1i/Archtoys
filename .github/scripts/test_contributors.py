"""contributors.py counts people's merged pull requests from a real git history."""
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import contributors as c  # noqa: E402

SUPPORTERS = """# Supporters

## Code contributors

Thank you to everyone whose pull request made Archtoys better.

<!-- New contributors are added below this line by each release (prepare-release.sh). -->

- **[@william7r](https://github.com/william7r)**: [#95](https://github.com/Mujtaba1i/Archtoys/pull/95) old line <!-- gh:william7r -->

## Thank you

<!-- New supporters are added below this line by the "Add a supporter" Action. -->
- Someone
"""


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def sh(*args, cwd):
    env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@x", GIT_COMMITTER_NAME="t",
               GIT_COMMITTER_EMAIL="t@x", GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull)
    return subprocess.run(["git", *args], cwd=cwd, env=env, check=True, capture_output=True, text=True).stdout


class History(unittest.TestCase):
    """A little repository: main, and pull requests merged with merge commits, as GitHub does."""

    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.old = os.getcwd()
        os.chdir(self.dir)
        self.addCleanup(os.chdir, self.old)
        os.environ.update(GITHUB_REPOSITORY_OWNER="Mujtaba1i", GITHUB_REPOSITORY="Mujtaba1i/Archtoys")
        sh("init", "-q", "-b", "main", cwd=self.dir)
        self.write("src/a.rs", "a\n")
        self.write(c.FILE, SUPPORTERS)
        sh("add", "-A", cwd=self.dir)
        sh("commit", "-qm", "start", cwd=self.dir)

    def write(self, path, text):
        os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
        with open(path, "w") as f:
            f.write(text)

    def pr(self, number, login, title, files, commits=1, tag=None):
        sh("checkout", "-qb", f"pr{number}", cwd=self.dir)
        for i in range(commits):  # "a fix for the fix": more commits, still one pull request
            for path, text in files.items():
                self.write(path, text + f"{i}\n")
            sh("add", "-A", cwd=self.dir)
            sh("commit", "-qm", f"work {i}", cwd=self.dir)
        sh("checkout", "-q", "main", cwd=self.dir)
        sh("merge", "-q", "--no-ff", f"pr{number}", "-m", f"Merge pull request #{number} from {login}/branch{number}",
           "-m", title, cwd=self.dir)
        if tag:
            sh("tag", tag, cwd=self.dir)

    def test_one_pull_request_counts_once_whatever_its_commits(self):
        self.pr(95, "william7r", "FIX: the frozen screen stays sharp", {"src/b.rs": "x\ny\n"}, commits=4, tag="v1.3.5")
        [p] = c.people(c.pull_requests())
        self.assertEqual((len(p["prs"]), p["fix"], p["feature"]), (1, 1, 0))
        self.assertEqual(p["added"], 3)  # the merge's lines, not each commit's

    def test_a_pull_request_merged_through_another_branch_counts(self):
        # sara's pull request goes into the owner's integration branch, that one into main
        sh("checkout", "-qb", "integration", cwd=self.dir)
        sh("checkout", "-qb", "pr70", cwd=self.dir)
        self.write("src/s.rs", "s\n")
        sh("add", "-A", cwd=self.dir)
        sh("commit", "-qm", "work", cwd=self.dir)
        sh("checkout", "-q", "integration", cwd=self.dir)
        sh("merge", "-q", "--no-ff", "pr70", "-m", "Merge pull request #70 from sara/docs", "-m", "FIX: a typo", cwd=self.dir)
        sh("checkout", "-q", "main", cwd=self.dir)
        sh("merge", "-q", "--no-ff", "integration", "-m", "Merge pull request #71 from Mujtaba1i/integration",
           "-m", "FEATURE: a batch", cwd=self.dir)
        [p] = c.people(c.pull_requests())
        self.assertEqual((p["login"], [x["number"] for x in p["prs"]], p["added"]), ("sara", [70], 1))

    def test_a_pull_request_inside_another_counts_its_lines_once(self):
        # tom's pull request is merged into sara's branch, then sara's into main
        sh("checkout", "-qb", "pr80", cwd=self.dir)
        sh("checkout", "-qb", "pr81", cwd=self.dir)
        self.write("src/t.rs", "t\nt\nt\n")
        sh("add", "-A", cwd=self.dir)
        sh("commit", "-qm", "tom", cwd=self.dir)
        sh("checkout", "-q", "pr80", cwd=self.dir)
        sh("merge", "-q", "--no-ff", "pr81", "-m", "Merge pull request #81 from tom/t", "-m", "FIX: t", cwd=self.dir)
        self.write("src/s.rs", "s\n")
        sh("add", "-A", cwd=self.dir)
        sh("commit", "-qm", "sara", cwd=self.dir)
        sh("checkout", "-q", "main", cwd=self.dir)
        sh("merge", "-q", "--no-ff", "pr80", "-m", "Merge pull request #80 from sara/s", "-m", "FEATURE: s", cwd=self.dir)
        people = {p["login"]: p["added"] for p in c.people(c.pull_requests())}
        self.assertEqual(people, {"tom": 3, "sara": 1})

    def test_lines_the_outer_pull_request_rewrote_still_count_for_it(self):
        # CodeRabbit's case: sara replaces tom's 3 lines with 1 and adds a 1-line file
        sh("checkout", "-qb", "pr80", cwd=self.dir)
        sh("checkout", "-qb", "pr81", cwd=self.dir)
        self.write("src/t.rs", "t\nt\nt\n")
        sh("add", "-A", cwd=self.dir)
        sh("commit", "-qm", "tom", cwd=self.dir)
        sh("checkout", "-q", "pr80", cwd=self.dir)
        sh("merge", "-q", "--no-ff", "pr81", "-m", "Merge pull request #81 from tom/t", "-m", "FIX: t", cwd=self.dir)
        self.write("src/t.rs", "one\n")
        self.write("src/s.rs", "s\n")
        sh("add", "-A", cwd=self.dir)
        sh("commit", "-qm", "sara", cwd=self.dir)
        sh("checkout", "-q", "main", cwd=self.dir)
        sh("merge", "-q", "--no-ff", "pr80", "-m", "Merge pull request #80 from sara/s", "-m", "FEATURE: s", cwd=self.dir)
        people = {p["login"]: (p["added"], p["removed"]) for p in c.people(c.pull_requests())}
        self.assertEqual(people, {"tom": (3, 0), "sara": (2, 3)})

    def test_since_is_the_earliest_release_of_any_of_their_pull_requests(self):
        self.assertEqual(c.earliest(["v1.1.0", "v1.0.0", ""]), "v1.0.0")
        self.assertEqual(c.earliest(["v1.10.0", "v1.9.2"]), "v1.9.2")
        self.assertEqual(c.earliest(["", ""]), "")

    def test_lock_files_and_generated_data_are_not_lines(self):
        self.pr(99, "william7r", "FIX: a thing", {"src/c.rs": "1\n", "Cargo.lock": "x\n" * 500,
                                                 "data/names-index.txt": "y\n" * 900, "docs/x.svg": "<svg/>\n"})
        [p] = c.people(c.pull_requests())
        self.assertEqual((p["added"], p["removed"]), (2, 0))

    def test_bots_dependabot_and_the_owner_are_not_counted(self):
        self.pr(96, "Mujtaba1i", "Bump: things", {"x": "1\n"})
        self.pr(97, "Mujtaba1i", "FEATURE: mine", {"y": "1\n"})
        self.pr(98, "renovate[bot]", "Bump", {"z": "1\n"})
        self.assertEqual(c.pull_requests(), [])

    def test_the_release_section_thanks_once_and_welcomes_first_timers(self):
        self.pr(95, "william7r", "FIX: sharp", {"src/b.rs": "x\n"}, tag="v1.3.5")
        self.pr(99, "william7r", "FIX: the AppImage too", {"src/k.rs": "y\n"})
        self.pr(101, "sara", "FEATURE (QRunner): a thing", {"src/q.rs": "z\n"})
        sh("tag", "v1.3.6", cwd=self.dir)
        text = c.release_section("v1.3.5..v1.3.6", "v1.3.6")
        self.assertIn("| @william7r | #99 | 1 | 0 | +2 / −0 |", text)
        self.assertIn("| @sara | #101 | 0 | 1 |", text)
        self.assertEqual(text.count("Thank you"), 1)
        self.assertIn("Welcome @sara", text)
        self.assertNotIn("Welcome @william7r", text)  # not their first
        self.assertIn("/Mujtaba1i/Archtoys/v1.3.6/docs/contributors.svg", text)

    def test_no_contributors_no_section(self):
        self.pr(96, "Mujtaba1i", "FIX: mine", {"x": "1\n"}, tag="v1")
        self.assertEqual(c.release_section("HEAD~1..HEAD", "v1"), "")

    def test_supporters_gets_the_all_time_table_and_the_chart(self):
        self.pr(95, "william7r", "FIX: sharp", {"src/b.rs": "x\n"}, tag="v1.3.5")
        self.pr(99, "william7r", "FIX: the AppImage too", {"src/k.rs": "y\n"})
        self.pr(101, "sara", "FEATURE: a thing", {"src/q.rs": "z\n"})
        self.assertEqual(c.supporters(), 0)
        text = read(c.FILE)
        self.assertNotIn("gh:william7r", text)  # v1.3.5's list is gone, the table took its place
        self.assertIn(c.START, text)
        self.assertLess(text.index("@william7r"), text.index("@sara"))  # most pull requests first
        self.assertIn("| 2 ([#95](https://github.com/Mujtaba1i/Archtoys/pull/95) [#99]", text)
        self.assertIn("| v1.3.5 |", text)
        self.assertIn("| next release |", text)  # sara's isn't in a release yet
        self.assertIn("## Thank you\n\n<!-- New supporters", text)  # the supporters below stay
        self.assertIn("- Someone", text)
        chart = read(c.SVG)
        self.assertIn("@william7r", chart)
        self.assertIn("#2da44e", chart)
        self.assertIn("prefers-color-scheme: dark", chart)
        # again: the same file (markers found, nothing doubled)
        self.assertEqual(c.supporters(), 0)
        self.assertEqual(read(c.FILE), text)

    def test_lost_markers_fail(self):
        self.write(c.FILE, "# Supporters\n")
        self.assertEqual(c.supporters(), 1)


class Pieces(unittest.TestCase):
    def test_names_in_the_chart_are_escaped(self):
        self.assertIn("&lt;", c.svg([{"login": "<x>", "added": 1, "removed": 0}]))

    def test_nobody_yet(self):
        self.assertIn("could be the first", c.supporters_table([], {}))
        self.assertIn("No pull requests", c.svg([]))


if __name__ == "__main__":
    unittest.main()
