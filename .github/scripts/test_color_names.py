"""Tests for color_names.py, with no network.

Run:  python3 -m unittest discover -v -s .github/scripts -p 'test_*.py'
"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import color_names as cn  # noqa: E402

LICENSE = "come from https://github.com/meodai/color-names\n(commit e47b4d8, downloaded 2026-10-02). They are\n"


def upstream(rows):
    return "name,hex,good name\n" + "".join(f"{r}\n" for r in rows)


MANY = [f"Color {i},#{i:06x}," for i in range(1001)]


class Convert(unittest.TestCase):
    def test_keeps_our_format(self):
        text = upstream(["100 Mph,#c93f38,x", "Ash,#BEBAA7,"] + MANY)
        self.assertEqual(cn.convert(text), text)

    def test_crlf_and_blank_lines(self):
        text = upstream(["Ash,#bebaa7,"] + MANY).replace("\n", "\r\n") + "\r\n"
        self.assertEqual(cn.convert(text), upstream(["Ash,#bebaa7,"] + MANY))

    def test_rejects_what_build_cant_read(self):
        for bad in ['"Red, Dark",#ff0000,', "Red,#ff00,", "Red,#ff0000,yes", "Red,#ff0000", ",#ff0000,",
                    "x" * 256 + ",#ff0000,"]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                cn.convert(upstream([bad] + MANY))

    def test_rejects_a_changed_header(self):
        with self.assertRaises(ValueError):
            cn.convert("name,hex\n" + "".join(f"{r}\n" for r in MANY))

    def test_rejects_too_few_or_too_many(self):
        with self.assertRaises(ValueError):
            cn.convert(upstream(MANY[:10]))
        with self.assertRaises(ValueError):
            cn.convert(upstream([f"C{i},#000000," for i in range(cn.MAX_ROWS + 1)]))


class Versions(unittest.TestCase):
    def test_a_commit_is_always_older(self):
        self.assertTrue(cn.newer("v14.89.0", LICENSE))

    def test_compares_numbers_not_text(self):
        lic = cn.set_recorded(LICENSE, "v14.89.0", "2026-12-23")
        self.assertIn("(release v14.89.0, downloaded 2026-12-23)", lic)
        self.assertFalse(cn.newer("v14.89.0", lic))
        self.assertFalse(cn.newer("v9.99.0", lic))
        self.assertTrue(cn.newer("v14.100.0", lic))
        self.assertTrue(cn.newer("v15.0.0", lic))

    def test_rejects_a_strange_tag(self):
        for tag in ["14.89.0", "v14.89", "v14.89.0-rc1", "v1.0.0; rm -rf /"]:
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                cn.newer(tag, LICENSE)

    def test_set_recorded_needs_the_line(self):
        with self.assertRaises(ValueError):
            cn.set_recorded("no line here", "v1.0.0", "2026-12-23")


class Diff(unittest.TestCase):
    def test_counts(self):
        old = upstream(["A,#000000,", "B,#111111,", "C,#222222,"])
        new = upstream(["A,#000000,", "B,#111112,", "D,#333333,x", "E,#444444,"])
        self.assertEqual(cn.diff(old, new), (2, 1, 1))


if __name__ == "__main__":
    unittest.main()
