"""Tests for release_notes.py: what goes in the release notes, and where."""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import release_notes  # noqa: E402

LOG = [
    "Mujtaba1i\tThe color picker no longer freezes\n",
    "github-actions[bot]\tAdd supporter: Sara\n",
    "dependabot[bot]\tBump zbus from 5.1.0 to 5.1.2\n",
    "Mujtaba1i\tRelease v0.7.2\n",
    "dependabot[bot]\tBump actions/checkout from 4.4.0 to 4.5.0\n",
    "Mujtaba1i\tThe color picker no longer freezes\n",
    "Mujtaba1i\t   \n",
]


class ReleaseNotes(unittest.TestCase):
    def test_users_read_only_real_changes_once(self):
        changes, _ = release_notes.split(LOG)
        self.assertEqual(changes, ["The color picker no longer freezes"])

    def test_dependabot_goes_to_the_technical_panel(self):
        _, technical = release_notes.split(LOG)
        self.assertEqual(technical, ["Bump zbus from 5.1.0 to 5.1.2", "Bump actions/checkout from 4.4.0 to 4.5.0"])

    def test_supporter_commits_are_left_out_entirely(self):
        changes, technical = release_notes.split(LOG)
        self.assertFalse(any("supporter" in c for c in changes + technical))


    def test_each_subject_goes_to_its_section_without_its_word(self):
        self.assertEqual(release_notes.section("FEATURE (Color Picker): Compare with any color"), ("Features", "Color Picker: Compare with any color"))
        self.assertEqual(release_notes.section("FIX: the window keeps its size"), ("Fixes", "the window keeps its size"))
        self.assertEqual(release_notes.section("BUG (Awake): the tray window stays put"), ("Fixes", "Awake: the tray window stays put"))
        self.assertEqual(release_notes.section("CI: steadier checks"), ("CI and tests", "CI: steadier checks"))
        self.assertEqual(release_notes.section("DEPS: blocking stays on 1.6.2"), ("Dependencies", "blocking stays on 1.6.2"))
        self.assertEqual(release_notes.section("README: the roadmap"), ("Docs", "README: the roadmap"))
        # no known word: as it is, in Other changes
        self.assertEqual(release_notes.section("Color Picker: faster search"), ("Other changes", "Color Picker: faster search"))

    def test_the_body_shows_only_sections_with_something_in_them_in_order(self):
        body = release_notes.body(["CI: faster", "FIX: no freeze", "FEATURE: new toy"], prs=["#7 Better docs (by sara)"])
        self.assertEqual(body, "### Features\n\n- new toy\n\n### Fixes\n\n- no freeze\n\n### Pull requests\n\n"
                               "- #7 Better docs (by sara)\n\n### CI and tests\n\n- CI: faster")
        self.assertNotIn("Docs", body)
        self.assertEqual(release_notes.body([]), "")

    def test_each_extra_m_is_a_sub_point_of_its_commit(self):
        log = ("Mujtaba1i\tFIX: 20 bugs\x1fbug A\n\n- bug B\n\nSigned-off-by: M <m@x>\n\x1e"
               "\nMujtaba1i\tCI: faster\x1f\x1e\ndependabot[bot]\tBump x\x1fsome body\n\x1e\n")
        details = {}
        changes, technical = release_notes.split(log.split("\x1e"), details)
        self.assertEqual((changes, technical), (["FIX: 20 bugs", "CI: faster"], ["Bump x"]))
        self.assertEqual(release_notes.body(changes, details=details),
                         "### Fixes\n\n- 20 bugs\n  - bug A\n  - bug B\n\n### CI and tests\n\n- CI: faster")

    def test_only_peoples_pull_requests_are_listed(self):
        merges = ("Merge pull request #66 from Mujtaba1i/dependabot/cargo/rust-libraries\x1fBump: things\x1e"
                  "Merge pull request #70 from sara/docs\x1f\nFIX: a typo in the wiki\n\x1e"
                  "Merge branch 'main'\x1f\x1e")
        self.assertEqual(release_notes.pull_requests(merges, owner="Mujtaba1i"),
                         ["#70 a typo in the wiki, by @sara"])

    def test_the_owners_own_pull_requests_are_like_a_push_to_main(self):
        # their commits are in the sections already: no "Pull requests" line, no thanks
        merges = "Merge pull request #82 from Mujtaba1i/color-names-update\x1fFEATURE (Color Picker): names\x1e"
        self.assertEqual(release_notes.pull_requests(merges, owner="mujtaba1i"), [])

    def test_the_contributor_actions_commits_are_left_out(self):
        changes, _ = release_notes.split(["bot\tAdd contributor: sara", "me\tFIX: a bug"])
        self.assertEqual(changes, ["FIX: a bug"])


if __name__ == "__main__":
    unittest.main()
