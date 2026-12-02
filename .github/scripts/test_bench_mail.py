"""bench_mail.py: what the email says."""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import bench_mail  # noqa: E402


class BenchMail(unittest.TestCase):
    def test_the_mail_lists_each_warning_and_the_run(self):
        msg = bench_mail.message("me@example.com", ["Memory (RSS) went from 40 MB to 60 MB (+50%)"], "| table |",
                                 "https://x/run/1", "v0.9.4")
        self.assertEqual(msg["To"], "me@example.com")
        self.assertIn("v0.9.4", msg["Subject"])
        body = msg.get_content()
        self.assertIn("- Memory (RSS) went from 40 MB to 60 MB (+50%)", body)
        self.assertIn("https://x/run/1", body)


if __name__ == "__main__":
    unittest.main()
