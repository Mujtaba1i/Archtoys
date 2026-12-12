"""Tests for bench.sh: drop_outliers (which runs are left out of the table) and
hand_over (a start that would never end is ended)."""
import os
import re
import subprocess
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
FUNC = re.search(r"^drop_outliers\(\) \{.*?^\}", open(os.path.join(HERE, "bench.sh")).read(), re.S | re.M).group(0)


def dropped(times):
    """The times drop_outliers leaves out of `times` (one run per line)."""
    with tempfile.TemporaryDirectory() as out:
        runs = os.path.join(out, "x.runs")
        with open(runs, "w") as f:
            f.write("".join(f"{t} 1 2\n" for t in times))
        subprocess.run(["bash", "-c", f'{FUNC}\nOUT="$1"; drop_outliers "$1/x.runs" x', "_", out], check=True)
        kept = [int(line.split()[0]) for line in open(runs)]
        return sorted(set(times) - set(kept)) if len(kept) < len(times) else []


class Outliers(unittest.TestCase):
    def test_a_far_run_goes(self):
        # v1.0.1's benchmark: a 375 ms pick among ~69 ms ones
        self.assertEqual(dropped([66, 68, 69, 69, 70, 71, 72, 375]), [375])

    def test_runs_close_to_the_median_stay_even_when_the_others_bunch_up(self):
        # v1.0.1's cold starts: 219 and 266 ms with the rest at 247-252 were dropped
        self.assertEqual(dropped([219, 247, 248, 249, 249, 250, 251, 252, 266]), [])

    def test_too_few_runs_to_tell(self):
        self.assertEqual(dropped([60, 61, 500]), [])

    def test_failed_runs_are_kept_as_they_are(self):
        self.assertEqual(dropped([-1, 60, 61, 62, 63]), [])


HAND_OVER = re.search(r"^hand_over\(\) \{.*?\}$", open(os.path.join(HERE, "bench.sh")).read(), re.M).group(0)


class HandOver(unittest.TestCase):
    def test_a_start_that_never_ends_is_ended(self):
        # v1.0.2: with no copy running, a second start became the running copy
        # and the benchmark waited on it for hours
        t0 = time.time()
        code = subprocess.run(["bash", "-c", f"{HAND_OVER}\nhand_over sleep 60"]).returncode
        self.assertEqual(code, 124)
        self.assertLess(time.time() - t0, 15)

    def test_a_normal_start_returns_at_once(self):
        t0 = time.time()
        self.assertEqual(subprocess.run(["bash", "-c", f"{HAND_OVER}\nhand_over true"]).returncode, 0)
        self.assertLess(time.time() - t0, 2)


if __name__ == "__main__":
    unittest.main()
