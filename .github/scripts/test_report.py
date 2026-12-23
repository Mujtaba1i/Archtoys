"""Tests for report.py: what the failure issue says in each situation."""
import os
import re
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import report  # noqa: E402

TAG, URL = "v0.3.1", "https://github.com/x/y/actions/runs/1"
# a release.yml run (publish.yml has its own jobs)
ALL_OK = {j: "success" for j, _, _ in report.JOBS if j not in report.PUBLISH_JOBS}


def results(**over):
    r = dict(ALL_OK)
    r.update({k.replace("_", "-"): v for k, v in over.items()})
    return r


def failure(name, step, errors="boom"):
    return {"name": name, "step": step, "url": "https://job", "errors": errors, "tail": "last lines"}


DEB = "Build + test the .deb (optional)"


class Report(unittest.TestCase):
    def test_everything_fine_means_no_issue_and_a_note_about_the_watcher(self):
        title, body, summary, code = report.build_report(TAG, URL, ALL_OK, [])
        self.assertEqual((title, body, code), (None, None, 0))
        self.assertIn("| Kind |", summary)
        self.assertIn("COPR watcher runs on its own", summary)

    def test_failing_before_the_bump_changes_nothing(self):
        r = results(prepare="failure", build_tarball="skipped", build_appimage="skipped", build_deb="skipped",
                    publish_release="skipped", attach_deb="skipped", trigger_copr="skipped", aur_bin="skipped",
                    aur_source="skipped", copr_watch="skipped")
        title, body, _, code = report.build_report(TAG, URL, r, [failure("Bump version + changelog", "Run prepare")])
        self.assertTrue(title.startswith("❌ Release v0.3.1 failed at: Bump version"))
        self.assertIn("version was **not** bumped", body)
        self.assertIn("git tag -d v0.3.1", body)
        self.assertEqual(code, 1)

    def test_build_failure_after_the_bump_says_to_pull_first(self):
        r = results(build_tarball="failure", publish_release="skipped", attach_deb="skipped", trigger_copr="success",
                    aur_bin="skipped", aur_source="skipped", copr_watch="skipped")
        _, body, _, _ = report.build_report(TAG, URL, r, [failure("Test + build binary tarball", "Run tests")])
        self.assertIn("git fetch --tags --force", body)
        self.assertIn("won't bump them again", body)

    def test_published_release_never_reuses_the_tag(self):
        r = results(aur_bin="failure")
        title, body, _, _ = report.build_report(TAG, URL, r, [failure("Deploy archtoys-bin to AUR", "Deploy")])
        self.assertIn("Re-run failed jobs", body)
        self.assertIn("git tag v0.3.2", body)
        self.assertNotIn("git tag -d", body)

    def test_only_the_deb_failing_says_the_release_is_published(self):
        r = results(build_deb="failure", attach_deb="skipped")
        title, body, summary, code = report.build_report(TAG, URL, r, [failure(DEB, "Create the .deb", "asset not found")])
        self.assertTrue(title.startswith("⚠️ Release v0.3.1 is published, but the .deb failed at"), title)
        self.assertIn("**The release is published. Only the .deb is missing.**", body)
        self.assertIn("Likely cause", body)                    # the per-step explanation
        self.assertIn("[package.metadata.deb]", body)
        self.assertIn("git tag v0.3.2", body)
        self.assertEqual(code, 1)                              # the run still turns red

    def test_every_deb_step_has_an_explanation(self):
        for step in report.STEP_ADVICE:
            _, body, _, _ = report.build_report(TAG, URL, results(build_deb="failure", attach_deb="skipped"),
                                                [failure(DEB, step)])
            self.assertIn("**Try:**", body, step)

    def test_attach_deb_failure_is_optional_too(self):
        r = results(attach_deb="failure")
        title, _, _, _ = report.build_report(TAG, URL, r, [failure("Attach the .deb to the release (optional)", "Attach to the release")])
        self.assertTrue(title.startswith("⚠️"))

    def test_required_and_optional_failing_together_counts_as_a_failed_release(self):
        r = results(aur_source="failure", build_deb="failure", attach_deb="skipped")
        title, body, _, _ = report.build_report(TAG, URL, r, [
            failure("Deploy archtoys to AUR", "Deploy"), failure(DEB, "Create the .deb")])
        self.assertTrue(title.startswith("❌ Release v0.3.1 failed at: Deploy archtoys to AUR"), title)
        self.assertIn("The optional part also failed", body)

    def test_watcher_start_failure_tells_how_to_start_it_by_hand(self):
        _, body, _, _ = report.build_report(TAG, URL, results(copr_watch="failure"),
                                            [failure("Start the COPR watcher", "Start the watcher")])
        self.assertIn("Actions → COPR watcher → Run workflow", body)

    def test_every_release_job_is_reported(self):
        # a job missing here fails without an issue
        seen = set()
        for name in ("release.yml", "publish.yml"):
            with open(os.path.join(os.path.dirname(__file__), "..", "workflows", name)) as f:
                yml = f.read()
            report_job = yml.split("\n  report:\n", 1)[1]
            needs = re.search(r"needs: \[(.*?)\]", report_job).group(1)
            seen |= {n.strip() for n in needs.split(",")}
            # every job of the workflow is in its report's needs
            jobs = set(re.findall(r"^  ([a-z][a-z-]*):\n", yml.split("\njobs:\n", 1)[1], re.M)) - {"report"}
            self.assertEqual({n.strip() for n in needs.split(",")}, jobs, name)
        self.assertEqual(seen, {j for j, _, _ in report.JOBS})
        self.assertEqual(report.PUBLISH_JOBS, {n.strip() for n in needs.split(",")})

    def test_publish_runs_report_only_their_jobs_and_say_the_release_is_a_draft(self):
        only = {j: "success" for j in report.PUBLISH_JOBS}
        _, _, summary, code = report.build_report(TAG, URL, only, [])
        self.assertEqual(code, 0)
        self.assertNotIn("Wait for CI", summary)
        self.assertIn("The release is public", summary)
        title, body, _, _ = report.build_report(TAG, URL, dict(only, publish="failure", **{"aur-bin": "skipped"}),
                                                [failure("Make the GitHub release public", "Publish it")])
        self.assertTrue(title.startswith("❌ Release v0.3.1 failed at: Make the GitHub release public"), title)
        self.assertIn("still a **draft**", body)
        self.assertIn("Actions → Publish release → Run workflow", body)
        title, body, _, _ = report.build_report(TAG, URL, dict(only, **{"apt-repo": "failure"}),
                                                [failure("Update the APT repository (optional)", "Publish it")])
        self.assertIn("is public, but an optional part failed", title)
        self.assertNotIn(".deb is missing", body)

    def test_next_version(self):
        self.assertEqual(report.next_version("v0.3.9"), "v0.3.10")
        self.assertEqual(report.next_version("weird"), "weird")



class CoprNote(unittest.TestCase):
    """v1.2.0: the report says when COPR compiled from source (the token)."""

    def test_from_source_is_said(self):
        note = report.copr_note({"trigger-copr": {"result": "success",
                                                  "outputs": {"from_source": "The COPR token expired on 2027-01-01"}}})
        self.assertIn("from source", note)
        self.assertIn("expired on 2027-01-01", note)

    def test_nothing_when_the_binary_went(self):
        self.assertEqual(report.copr_note({"trigger-copr": {"result": "success", "outputs": {}}}), "")
        self.assertEqual(report.copr_note({}), "")

if __name__ == "__main__":
    unittest.main()


class LogExcerpt(unittest.TestCase):
    """Every failure issue had an empty "Last 60 log lines": the fetch's error was lost."""

    def setUp(self):
        self.calls, self.answers = [], []
        self._run_gh, report.run_gh = report.run_gh, self.fake
        self._sleep, report.time.sleep = report.time.sleep, lambda s: None

    def tearDown(self):
        report.run_gh, report.time.sleep = self._run_gh, self._sleep

    def fake(self, *args):
        self.calls.append(args[0])
        code, out, err = self.answers.pop(0) if self.answers else (1, "", "HTTP 404: Not Found")
        return report.subprocess.CompletedProcess(args, code, out, err)

    def test_a_log_that_isnt_ready_yet_is_fetched_again(self):
        self.answers = [(1, "", "HTTP 404"), (1, "", "no log"), (0, "2026-11-08T10:00:00.1Z step\n2026-11-08T10:00:01.1Z ##[error]boom\n", "")]
        errors, tail = report.log_excerpt("o/r", 5)
        self.assertIn("##[error]boom", errors)
        self.assertIn("step", tail)

    def test_the_second_way_strips_job_and_step_names(self):
        self.answers = [(1, "", "HTTP 404"), (0, "Wait\tWait for CI\t2026-11-08T10:00:00.1Z ::error::CI failed\n", "")]
        errors, tail = report.log_excerpt("o/r", 5)
        self.assertEqual(errors, "::error::CI failed")
        self.assertNotIn("Wait for CI\t", tail)

    def test_the_log_comes_without_its_colors(self):
        self.answers = [(0, "2026-11-12T17:22:32.1Z \x1b[36;1mstep\x1b[0m\n2026-11-12T17:22:33.1Z \x1b[31m##[error]boom\x1b[0m\n", "")]
        errors, tail = report.log_excerpt("o/r", 5)
        self.assertEqual(errors, "##[error]boom")
        self.assertNotIn("\x1b", tail)

    def test_no_log_says_why_instead_of_an_empty_box(self):
        errors, tail = report.log_excerpt("o/r", 5)
        self.assertEqual(errors, "")
        self.assertIn("couldn't fetch this job's log", tail)
        self.assertIn("HTTP 404: Not Found", tail)
        self.assertIn("link above", tail)
        self.assertEqual(len(self.calls), 6)  # 3 tries, 2 ways each
