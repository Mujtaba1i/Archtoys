"""The multi-monitor test's own checks (monitors_test.py): a wrong pick, a moved monitor or a run
with nothing checked must fail, so a broken checker can't pass Archtoys by mistake."""
import math
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import monitors_test as mt  # noqa: E402

GNOME_SCALES = {(1920, 1080): [1, 1.25, 4 / 3, 1.5, 5 / 3, 2],
                (2560, 1440): [1, 1.25, 4 / 3, 5 / 3, 2, 2.5, 8 / 3],
                (3840, 2160): [1, 1.25, 4 / 3, 1.5, 5 / 3, 2, 2.5, 8 / 3, 3, 10 / 3, 3.75, 4]}


def every_layout():
    for desktop, cases in (("KDE", mt.kde_cases()), ("GNOME", mt.gnome_cases())):
        for n, (_, layouts) in cases.items():
            for title, mons in layouts:
                yield desktop, n, title, mons


class Layouts(unittest.TestCase):
    def test_six_cases_each_and_every_case_has_layouts(self):
        self.assertEqual(sorted(mt.kde_cases()), [1, 2, 3, 4, 5, 6])
        self.assertEqual(sorted(mt.gnome_cases()), [1, 2, 3, 4, 5, 6])
        for desktop, n, title, mons in every_layout():
            self.assertIn(len(mons), (2, 3), title)
            self.assertEqual(sum(m.main for m in mons), 1, f"{desktop} {title}: one main monitor")
            self.assertEqual(len(mt.Mon.describe(mons[0]).split()), len(mt.Mon.describe(mons[0]).split()))

    def test_the_scales_asked_are_ones_the_desktop_has(self):
        for desktop, n, title, mons in every_layout():
            for m in mons:
                if desktop == "KDE":
                    self.assertAlmostEqual(m.scale * 120, round(m.scale * 120), 6, f"{title}: KWin steps are 1/120")
                    self.assertEqual(len({(k.w, k.h) for k in mons}), 1, f"{title}: KDE's virtual monitors have one size")
                else:
                    self.assertTrue(any(abs(m.scale - s) < 0.001 for s in GNOME_SCALES[(m.w, m.h)]), f"{title}: {m.scale}")

    def test_monitors_never_overlap_and_touch_a_neighbour(self):
        for desktop, n, title, mons in every_layout():
            for i, a in enumerate(mons):
                for b in mons[i + 1:]:
                    apart = a.x + a.lw <= b.x + 1e-6 or b.x + b.lw <= a.x + 1e-6 or a.y + a.lh <= b.y + 1e-6 or b.y + b.lh <= a.y + 1e-6
                    self.assertTrue(apart, f"{desktop} {title}: {a.describe()} overlaps {b.describe()}")
            self.assertGreaterEqual(len(mt.shared_edges(mons)), len(mons) - 1, f"{desktop} {title}: every monitor shares an edge")

    def test_the_cases_have_what_was_asked(self):
        rot = lambda mons: sum(1 for m in mons if m.rot)
        for cases in (mt.kde_cases(), mt.gnome_cases()):
            twos = [mons for n in (1, 2, 3, 4) for _, mons in cases[n][1]]
            threes = [mons for n in (5, 6) for _, mons in cases[n][1]]
            self.assertTrue(any(rot(m) == 1 for m in twos) and any(rot(m) == 2 for m in twos), "2 monitors: 1 and 2 portrait")
            self.assertTrue(any(rot(m) == 1 for m in threes) and any(rot(m) == 2 for m in threes), "3 monitors: 1 and 2 portrait")
            every = twos + threes
            self.assertTrue(any(not m[0].main for m in every), "a main monitor not on the left")
            self.assertTrue(any(len({k.y for k in m}) > 1 for m in every), "monitors not top-aligned")
        sizes = {(m.w, m.h) for _, mons in mt.gnome_cases()[6][1] for m in mons}
        self.assertEqual(sizes, {(1920, 1080), (2560, 1440), (3840, 2160)})


class Picture(unittest.TestCase):
    def setUp(self):
        self.mons = mt.row([mt.P1080(1), mt.P1080(1.225)], "bottom")
        for i, m in enumerate(self.mons):
            m.name = f"M{i}"
        self.pic = mt.Picture(self.mons)

    def test_a_color_says_which_pixel_it_is(self):
        for px, py in [(0, 0), (255, 256), (1919, 1079), (2000, 500), (3779, 1322)]:
            i = 0 if px < 1920 * self.pic.sx else 1
            self.assertEqual(self.pic.decode(self.pic.code(i, px, py), (px + 300, py - 200)), (i, px, py))

    def test_a_block_color_is_not_read_as_a_pixel(self):
        self.assertIsNone(self.pic.decode((0xE0, 0x40, 0x30 & 0x0F), (0, 0)))

    def test_the_right_pixel_passes_and_its_neighbour_fails(self):
        m = self.mons[1]  # 100 % beside 122.5 %: one own pixel is 1.225 picture pixels
        x0, x1, y0, y1 = self.pic.span(m, 10, 20)
        inside = (math.floor((x0 + x1) / 2), math.floor((y0 + y1) / 2))
        self.assertTrue(self.pic.holds(m, 10, 20, *inside))
        self.assertFalse(self.pic.holds(m, 10, 20, inside[0] + 3, inside[1]), "3 picture pixels right is another own pixel")
        self.assertFalse(self.pic.holds(m, 10, 20, inside[0], inside[1] - 3))
        # at 100 % (the top scale here is 122.5 %, so the left one is the lower one): one own pixel, 1 to 2 picture pixels
        a = self.mons[0]
        self.assertFalse(self.pic.holds(a, 0, 0, 5, 5))

    def test_the_pointer_in_a_pixels_middle_is_on_that_pixel(self):
        for m in self.mons:
            for n in (0, 7, m.own[0] - 1):
                self.assertEqual(self.pic.own_at(m, *self.pic.point(m, n, 3)), (n, 3))

    def test_the_pointers_little_step_stays_on_the_monitor(self):
        # a step over the edge (x + 1 at the last pixel) entered the next monitor's window last (found in v1.3.6)
        a, b = self.mons
        last = self.pic.point(a, a.own[0] - 1, 500)[0]
        self.assertLess(last + mt.step_side(a, last), a.x + a.lw)
        first = self.pic.point(b, 0, 500)[0]
        self.assertGreaterEqual(first + mt.step_side(b, first), b.x)

    def test_every_word_fits_its_box_on_every_monitor(self):
        # a portrait monitor's box cut ALPHA to ALPH (found in v1.3.6)
        try:
            import PIL  # noqa: F401
            path = mt.find_font()
        except (FileNotFoundError, ImportError):  # no fontconfig (a Mac) or no Pillow
            path = None
        if not path:
            self.skipTest("no DejaVu font here (the CI jobs have it)")
        for desktop, n, title, mons in every_layout():
            pic = mt.Picture(mons)
            for i, m in enumerate(mons):
                x, y, w, h = mt.word_rect(m)
                bw, bh = w * pic.top / m.scale, h * pic.top / m.scale
                font, size = mt.word_font(path, mt.WORDS[i], bw, bh)
                self.assertLessEqual(font.getlength(mt.WORDS[i]) + size // 3, bw, f"{desktop} {title} {i}")
                self.assertGreater(size, 14, f"{desktop} {title}: too small to read")

    def test_the_pointer_stays_on_its_monitor_at_a_fractional_edge(self):
        # 1535.6 rounded to 1536, the next monitor's first column, at 125% (found in v1.3.6)
        a, b = mt.row([mt.K(0, 1.25), mt.K(0, 1.25)])
        self.assertEqual(mt.whole_point(1535.6, 0.4, a), (1535, 0))
        self.assertEqual(mt.whole_point(1535.6, 0.4), (1536, 0))
        self.assertEqual(mt.whole_point(1535.6, 863.6, b), (1536, 863))

    def test_keys_go_to_the_window_on_the_monitor(self):
        # the windows come in any order: Return to wins[0] missed the box on the other monitor (found in v1.3.6)
        a, b = mt.row([mt.K(0, 1), mt.K(0, 1)])
        rects = [(1920, 0, 1920, 1080), (0, 0, 1920, 1080)]
        self.assertEqual(mt.window_on(["w1", "w0"], rects, a), "w0")
        self.assertEqual(mt.window_on(["w1", "w0"], rects, b), "w1")
        self.assertEqual(mt.window_on(["w1", "w0"], [None, None], a), "w1")

    def test_a_sub_pixel_short_window_is_a_kwin_limit_not_a_failure(self):
        # 175%: KWin's window 1234 of 1234.29 leaves the last screen row (found in v1.3.6)
        m = mt.Mon(3840, 2160, 1.75, 0, 1571, 1558)
        rects = [(1571, 1558, 2194, 1234)]
        self.assertEqual(mt.cover_problems(rects, [m]), [])
        self.assertEqual(len(mt.kwin_limits(rects, [m])), 1)
        self.assertEqual(mt.kwin_limits([(1571, 1558, 2195, 1235)], [m]), [])
        m.win = rects[0]
        self.assertEqual(mt.whole_point(1571, 2792.2, m), (1571, 2791))

    def test_a_monitor_across_a_sliver_is_a_neighbour(self):
        # 137.5% next to 122.5%: 0.65 logical px between them, the arrow keys cross it (found in v1.3.6)
        a = mt.Mon(1920, 1080, 1.225, 0, 1920, 99)
        b = mt.Mon(1920, 1080, 1.375, 0, 3488, 147)
        self.assertTrue(mt.neighbour_beyond([a, b], b, 3488.36, 147.36, -1, 0))
        self.assertFalse(mt.neighbour_beyond([a, b], b, 3488.36, 147.36, 0, -1))
        self.assertFalse(mt.neighbour_beyond([a, b], b, 4884.0, 147.36, 1, 0))

    def test_the_sharp_pictures(self):
        import tempfile
        try:
            from PIL import Image
        except ImportError:
            self.skipTest("no Pillow here (the monitors jobs have it and paint these pictures for real)")
        a, b = mt.row([mt.K(0, 1), mt.K(0, 1.225)])
        with tempfile.TemporaryDirectory() as d:
            own = os.path.join(d, "own.png")
            mt.paint_own(0, a, own)
            img = Image.open(own).convert("RGB")
            self.assertEqual(img.size, (1920, 1080))  # exactly its own pixels, or Archtoys ignores it
            for nx, ny in ((0, 0), (1919, 1079), (1000, 300), (257, 1025)):
                px = img.getpixel((nx, ny))
                self.assertEqual(px, mt.sharp_code(0, nx, ny))
                self.assertEqual(mt.sharp_decode(px, (nx, ny)), (0, nx, ny))
            # neighbours always differ (a resample shows), and a shared-picture color never decodes
            self.assertNotEqual(img.getpixel((10, 10)), img.getpixel((11, 10)))
            self.assertNotEqual(img.getpixel((10, 10)), img.getpixel((10, 11)))
            pic = mt.Picture([a, b])
            self.assertIsNone(mt.sharp_decode(pic.code(1, 5, 5), (5, 5)))
            self.assertIsNone(mt.sharp_decode(mt.SHARP_GREY, (5, 5)))
            shared, grey = os.path.join(d, "s.png"), os.path.join(d, "g.png")
            Image.new("RGB", (pic.W, pic.H), (1, 2, 3)).save(shared)
            mt.grey_shared(pic, shared, grey, [a])
            g = Image.open(grey).convert("RGB")
            x0, y0, x1, y1 = pic.region(a)
            self.assertEqual(g.getpixel((x0, y0)), mt.SHARP_GREY)
            self.assertEqual(g.getpixel((x1, y1)), mt.SHARP_GREY)
            bx0, by0, _, _ = pic.region(b)
            self.assertEqual(g.getpixel((bx0, by0)), (1, 2, 3))

    def test_regions_dont_overlap(self):
        a, b = (self.pic.region(m) for m in self.mons)
        self.assertLess(a[2], b[0])

    def test_the_ruler_may_round_either_way_only_when_it_isnt_whole(self):
        flat = mt.Picture(mt.row([mt.P1080(1), mt.P1080(1)]))
        self.assertEqual(mt.size_range(flat, flat.mons[0], 100, 200, "x"), {200})
        self.assertLessEqual(len(mt.size_range(self.pic, self.mons[0], 100, 203, "x")), 2)


class Reporting(unittest.TestCase):
    def setUp(self):
        mt.results.clear()
        self.env = os.environ.pop("GITHUB_STEP_SUMMARY", None)

    def tearDown(self):
        mt.results.clear()
        if self.env is not None:
            os.environ["GITHUB_STEP_SUMMARY"] = self.env

    def test_nothing_checked_fails(self):
        self.assertEqual(mt.report("KDE", 1, "t"), 1)

    def test_a_skip_fails(self):
        mt.record("L", "c", True)
        mt.record("L", "d", None, "why")
        self.assertEqual(mt.report("KDE", 1, "t"), 1)

    def test_a_failure_fails_and_all_passing_passes(self):
        mt.record("L", "c", False, "want #E04030, got #000000")
        self.assertEqual(mt.report("KDE", 1, "t"), 1)
        mt.results.clear()
        mt.record("L", "c", True)
        self.assertEqual(mt.report("KDE", 1, "t"), 0)

    def test_a_warning_passes_and_shows_in_the_summary(self):
        import tempfile
        with tempfile.NamedTemporaryFile("r", suffix=".md") as f:
            os.environ["GITHUB_STEP_SUMMARY"] = f.name
            mt.record("L", "c", True)
            mt.record("L", "KWin limit", "warn", "the last 2.00 screen px")
            self.assertEqual(mt.report("KDE", 1, "t"), 0)
            text = f.read()
        os.environ.pop("GITHUB_STEP_SUMMARY")
        self.assertIn("2 passed (1 with a warning)", text)
        self.assertIn("passed with a warning", text)

    def test_a_frozen_window_a_pixel_short_is_caught(self):
        # KWin 6.8 (headless), 2 portrait 1920x1080 at 137.5% and 100%: the first monitor is 785.45 logical
        # wide, its fullscreen window came 784 wide (Archtoys then took 784.73, 1079 screen pixels)
        mons = mt.row([mt.K(0, 1.375, 90), mt.K(0, 1, 90)], main=1)
        for i, m in enumerate(mons):
            m.name = f"Virtual-{i}"
        # that is 2 screen px at the right: KWin's whole-pixel limit, a named warning, not a failure
        self.assertEqual(mt.cover_problems([(0, 0, 784, 1396), (786, 0, 1080, 1920)], mons), [])
        self.assertIn("the last 2.00 screen px at the right", mt.kwin_limits([(0, 0, 784, 1396)], mons)[0])
        # 3.4 screen px, or a window a fraction of a pixel wide (not KWin's whole size), fails
        bad = mt.cover_problems([(0, 0, 783, 1396), (786, 0, 1080, 1920)], mons)
        self.assertEqual(len(bad), 1)
        self.assertIn("Virtual-0: its frozen window is 783x1396 but it is 785.45x1396.36", bad[0])
        self.assertEqual(len(mt.cover_problems([(0, 0, 784.2, 1396), (786, 0, 1080, 1920)], mons)), 1)
        # KWin's own rounding (up to the next whole pixel) is fine
        self.assertEqual(mt.cover_problems([(0, 0, 786, 1397), (786, 0, 1080, 1920)], mons), [])
        self.assertEqual(mt.cover_problems([(0, 0, 785, 1396), (786, 0, 1080, 1920)], mons), [])
        self.assertIn("1 frozen windows for 2 monitors", mt.cover_problems([(786, 0, 1080, 1920)], mons)[0])

    def test_a_desktop_that_moved_a_monitor_is_caught(self):
        mons = mt.row([mt.P1080(1), mt.P1080(1.25)])
        for i, m in enumerate(mons):
            m.name = f"M{i}"
        got = [{"x": m.x, "y": m.y, "w": math.ceil(m.lw), "h": math.ceil(m.lh), "scale": m.scale, "main": m.main} for m in mons]
        self.assertEqual(mt.layout_differs(mons, got), [])
        # the main monitor swapped, same places and scales: caught (CodeRabbit, PR #100)
        swapped = [dict(g, main=not g["main"]) for g in got]
        self.assertIn("M0: not the main monitor, asked main", mt.layout_differs(mons, swapped))
        # a desktop that doesn't say: caught too, not passed
        self.assertIn("M1: the desktop didn't say whether it is the main monitor",
                      mt.layout_differs(mons, [got[0], dict(got[1], main=None)]))
        got[1] = dict(got[1], x=got[1]["x"] + 10)
        self.assertIn("M1: at (1930, 0), asked (1920, 0)", mt.layout_differs(mons, got))
        got[1] = dict(got[1], x=1920, scale=1.0)
        self.assertTrue(any("scale" in d for d in mt.layout_differs(mons, got)))
        self.assertEqual(mt.layout_differs(mons, got[:1]), ["asked for 2 monitors, the desktop has 1"])


if __name__ == "__main__":
    unittest.main()
