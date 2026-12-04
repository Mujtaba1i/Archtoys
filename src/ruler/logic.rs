//! The Screen Ruler's arithmetic, kept apart from the windows so it can be
//! tested: how far a color reaches (the edges), the sizes as text, which pick
//! is bright enough for the lines, the icon's teeth and the preview drawing.

use crate::color::Rgb;

/// The four modes, in the toolbar's order (Ctrl+1 to Ctrl+4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Bounds,
    Spacing,
    Horizontal,
    Vertical,
}

impl Mode {
    pub(crate) const ALL: [Mode; 4] = [Mode::Bounds, Mode::Spacing, Mode::Horizontal, Mode::Vertical];

    pub(crate) fn index(self) -> i32 {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(1) as i32
    }

    pub(crate) fn from_index(i: i32) -> Mode {
        Self::ALL.get(i.max(0) as usize).copied().unwrap_or(Mode::Spacing)
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Mode::Bounds => "Bounds",
            Mode::Spacing => "Spacing",
            Mode::Horizontal => "Horizontal",
            Mode::Vertical => "Vertical",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Mode> {
        Self::ALL.iter().copied().find(|m| m.name().eq_ignore_ascii_case(name))
    }
}

/// One measured shape, in screen pixels (a line has the other side 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Size {
    pub w: u32,
    pub h: u32,
}

/// The tolerance: how much a color may differ (on any of red, green, blue)
/// and still count as the same surface (30 by default, config.rs).
pub(crate) const TOLERANCE_STEP: i32 = 5;
pub(crate) const TOLERANCE_MAX: i32 = 255;

/// The most shapes kept on the screen at once (Bounds, Shift-click).
pub(crate) const MAX_SHAPES: usize = 3;

/// Shift-click may keep the box being drawn: there is room for it and the next one.
pub(crate) fn room_to_keep(kept: usize) -> bool {
    kept + 1 < MAX_SHAPES
}

fn similar(a: &[u8], b: &[u8], tolerance: i32) -> bool {
    (0..3).all(|c| (i32::from(a[c]) - i32::from(b[c])).abs() <= tolerance)
}

/// From pixel (x, y) of an RGBA image, the last pixel in each direction that
/// still looks like (x, y) and is `inside` (the screen it may measure on):
/// (left, right, top, bottom), inclusive.
pub(crate) fn reach(
    rgba: &[u8],
    width: u32,
    height: u32,
    (x, y): (i32, i32),
    tolerance: i32,
    inside: impl Fn(i32, i32) -> bool,
) -> (i32, i32, i32, i32) {
    let (w, h) = (width as i32, height as i32);
    let x = x.clamp(0, w - 1);
    let y = y.clamp(0, h - 1);
    let at = |px: i32, py: i32| {
        let i = ((py * w + px) * 4) as usize;
        &rgba[i..i + 4]
    };
    let start = at(x, y);
    let (mut left, mut right, mut top, mut bottom) = (x, x, y, y);
    while left > 0 && inside(left - 1, y) && similar(at(left - 1, y), start, tolerance) {
        left -= 1;
    }
    while right < w - 1 && inside(right + 1, y) && similar(at(right + 1, y), start, tolerance) {
        right += 1;
    }
    while top > 0 && inside(x, top - 1) && similar(at(x, top - 1), start, tolerance) {
        top -= 1;
    }
    while bottom < h - 1 && inside(x, bottom + 1) && similar(at(x, bottom + 1), start, tolerance) {
        bottom += 1;
    }
    (left, right, top, bottom)
}

/// The biggest a measure may be, in screen pixels: its own screen's size, or
/// with `cross` every screen's added up, across and down (side by side or
/// stacked, either way).
pub(crate) fn most(screens: &[(u32, u32)], i: usize, cross: bool) -> (u32, u32) {
    if cross {
        screens.iter().fold((0u32, 0u32), |(w, h), s| (w.saturating_add(s.0), h.saturating_add(s.1)))
    } else {
        screens.get(i).copied().unwrap_or((u32::MAX, u32::MAX))
    }
}

/// A size no bigger than `most` (rounding never makes it a pixel over).
pub(crate) fn capped(s: Size, most: (u32, u32)) -> Size {
    Size { w: s.w.min(most.0), h: s.h.min(most.1) }
}

/// Screenshot pixels → screen pixels (the screenshot can have more pixels than the screen).
pub(crate) fn screen_px(image_px: i32, step: i32) -> u32 {
    (image_px.max(0) as f32 / step.max(1) as f32).round() as u32
}

/// "360 × 94", "100" (a line), without the unit.
pub(crate) fn numbers(mode: Mode, s: Size) -> String {
    match mode {
        Mode::Horizontal => format!("{}", s.w),
        Mode::Vertical => format!("{}", s.h),
        _ => format!("{} × {}", s.w, s.h),
    }
}

/// The units the measurements are shown and copied in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Px,
    Cm,
    In,
}

impl Unit {
    pub(crate) fn from_index(i: i32) -> Unit {
        match i {
            1 => Unit::Cm,
            2 => Unit::In,
            _ => Unit::Px,
        }
    }
}

fn physical(px: u32, mm_per_px: f32, unit: Unit) -> String {
    let mm = px as f32 * mm_per_px;
    match unit {
        Unit::In => format!("{:.2}", mm / 25.4),
        _ => format!("{:.1}", mm / 10.0),
    }
}

/// The size as it is copied and shown: "360 × 94 px", or in cm or inches when
/// the screen reports its size (`mm_per_px`), else in px.
pub(crate) fn text(mode: Mode, s: Size, unit: Unit, mm_per_px: Option<f32>) -> String {
    let Some(k) = mm_per_px.filter(|_| unit != Unit::Px) else {
        return format!("{} px", numbers(mode, s));
    };
    let u = if unit == Unit::In { "in" } else { "cm" };
    match mode {
        Mode::Horizontal => format!("{} {u}", physical(s.w, k, unit)),
        Mode::Vertical => format!("{} {u}", physical(s.h, k, unit)),
        _ => format!("{} × {} {u}", physical(s.w, k, unit), physical(s.h, k, unit)),
    }
}

/// Several shapes on one line, the unit once: "300 × 150, 200 × 200 px".
pub(crate) fn text_all(mode: Mode, shapes: &[Size], unit: Unit, mm_per_px: Option<f32>) -> String {
    let each: Vec<String> = shapes.iter().map(|s| text(mode, *s, unit, mm_per_px)).collect();
    let unit_word = each.first().and_then(|t| t.rsplit(' ').next()).unwrap_or("px").to_string();
    let bare: Vec<String> = each.iter().map(|t| t.trim_end_matches(&unit_word).trim_end().to_string()).collect();
    format!("{} {unit_word}", bare.join(", "))
}

/// "≈ 9.5 × 2.5 cm on this screen" under the big px size (when the screen reports its size).
pub(crate) fn physical_line(mode: Mode, s: Size, mm_per_px: Option<f32>) -> String {
    match mm_per_px {
        Some(k) => format!("≈ {} on this screen", text(mode, s, Unit::Cm, Some(k))),
        None => String::new(),
    }
}

/// A pick the lines can take (the easter egg): colorful enough, and neither
/// too dark nor too light to show on the screen. OKLCH chroma and lightness.
pub(crate) fn is_bright(rgb: Rgb) -> bool {
    let [l, a, b] = crate::color::rgb_to_oklab(rgb);
    let chroma = (a * a + b * b).sqrt();
    chroma >= 0.1 && (0.45..=0.85).contains(&l)
}

/// Archtoys orange: the lines' color before any bright pick.
pub(crate) const DEFAULT_LINE: Rgb = (0xFC, 0x4C, 0x02);

/// The lines' color: the newest bright color in the history, else orange.
pub(crate) fn line_color(history_newest_first: &[Rgb]) -> Rgb {
    history_newest_first.iter().copied().find(|c| is_bright(*c)).unwrap_or(DEFAULT_LINE)
}

/// The ruler icon's teeth (the other easter egg): one per cm of the last
/// measurement's longest side, at least 4 (the icon as drawn) and at most 7.
pub(crate) fn teeth(longest_px: u32, mm_per_px: Option<f32>) -> u32 {
    // without the screen's size: about 38 px per cm at 100% (96 dots per inch)
    let mm = longest_px as f32 * mm_per_px.unwrap_or(25.4 / 96.0);
    ((mm / 10.0).round() as u32).clamp(4, 7)
}

/// The icon itself: the ruler's outline and its teeth, big and small in turn
/// starting with a big one, spread evenly (an 18-unit square like the other icons).
pub(crate) fn icon_svg(teeth: u32, stroke: f32) -> String {
    // the mockups' ruler (v1.0.0): 4 teeth from 6.5 to 18.5, 3 and 4 long
    let n = teeth.max(1);
    let mut path = String::new();
    for i in 1..=n {
        let x = 2.5 + 16.0 * i as f32 / n as f32;
        let len = if i % 2 == 1 { 3.0 } else { 4.0 };
        path.push_str(&format!("M{x:.2} 8v{len}"));
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" width=\"24\" height=\"24\" fill=\"none\" stroke=\"#000\" \
         stroke-width=\"{stroke}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"2.5\" y=\"8\" width=\"19\" height=\"8\" rx=\"1.5\"/><path d=\"{path}\"/></svg>"
    )
}

/// A straight piece of line, in some drawing's own units (a bar, an end cap,
/// one dash of an outline).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bar {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The outline of a box as dashes, `thick` wide.
pub(crate) fn dashes(x: f32, y: f32, w: f32, h: f32, thick: f32, dash: f32, gap: f32) -> Vec<Bar> {
    let mut out = Vec::new();
    // a step that never moves on, or a side that never ends, would never stop
    if dash + gap <= 0.0 || !(w.is_finite() && h.is_finite()) {
        return out;
    }
    let mut run = |len: f32, mut put: Box<dyn FnMut(f32, f32) -> Bar>| {
        let mut at = 0.0;
        while at < len {
            let d = dash.min(len - at);
            out.push(put(at, d));
            at += dash + gap;
        }
    };
    run(w, Box::new(move |at, d| Bar { x: x + at, y, w: d, h: thick }));
    run(w, Box::new(move |at, d| Bar { x: x + at, y: y + h - thick, w: d, h: thick }));
    run(h, Box::new(move |at, d| Bar { x, y: y + at, w: thick, h: d }));
    run(h, Box::new(move |at, d| Bar { x: x + w - thick, y: y + at, w: thick, h: d }));
    out
}

/// How the n-th of `count` shapes is drawn: the newest is always solid; with
/// two the first is dashed; with three the first is dashed and see-through,
/// the second dashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Solid,
    Dashed,
    Faint,
}

pub(crate) fn style(index: usize, count: usize) -> Style {
    if index + 1 >= count {
        Style::Solid
    } else if count >= 3 && index == 0 {
        Style::Faint
    } else {
        Style::Dashed
    }
}

/// One box of the drawing on the ruler's page when a measurement has several
/// shapes (mockup 13b), in the drawing's pixels: the box, and its size in a
/// pill to its right (the pill's left and top).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewBox {
    pub frame: Bar,
    pub label: String,
    pub label_x: f32,
    pub label_y: f32,
}

/// The middle line the boxes sit on (the page's drawing is 420 high) and the
/// most the tallest takes (mockup 13b).
const BOXES_MID: f32 = 186.0;
const BOXES_TALLEST: f32 = 272.0;

/// Several shapes at one scale (never bigger than they are, the tallest at
/// most 272 high), in columns as in mockup 13b: the next one goes under the
/// last while the column stays within 272, else in a new column. Each size is
/// in a pill to its box's right, or above the first box of a column of several
/// when the box is wider than the pill. Very thin or tiny shapes keep a
/// smallest visible size. Returns the drawing's width, the scale and the boxes.
pub(crate) fn boxes(mode: Mode, shapes: &[Size]) -> (f32, f32, Vec<PreviewBox>) {
    // between the boxes of a column, after a column's pills, a pill above its box
    const DOWN: f32 = 60.0;
    const ACROSS: f32 = 24.0;
    const ABOVE: f32 = 30.0;
    // a pill's width: mono 13 (7.8 px a character) and 8 px at each side
    let pill = |label: &str| label.chars().count() as f32 * 7.8 + 16.0;
    let tallest = shapes.iter().map(|s| s.h).max().unwrap_or(0).max(1) as f32;
    let scale = (BOXES_TALLEST / tallest).min(1.0);
    // the columns, each a list of (shape, drawn w, drawn h)
    let mut columns: Vec<Vec<(Size, f32, f32)>> = Vec::new();
    for s in shapes {
        let (w, h) = ((s.w as f32 * scale).max(6.0), (s.h as f32 * scale).max(6.0));
        match columns.last_mut() {
            Some(col) if col.iter().map(|c| c.2 + DOWN).sum::<f32>() + h <= BOXES_TALLEST => col.push((*s, w, h)),
            _ => columns.push(vec![(*s, w, h)]),
        }
    }
    let mut x = 56.0;
    let mut out = Vec::new();
    for col in columns {
        let first = numbers(mode, col[0].0);
        let above = if col.len() > 1 && col[0].1 > pill(&first) { ABOVE } else { 0.0 };
        let height = above + col.iter().map(|c| c.2).sum::<f32>() + DOWN * (col.len() - 1) as f32;
        let (mut y, mut right) = (BOXES_MID - height / 2.0 + above, x);
        for (i, (s, w, h)) in col.into_iter().enumerate() {
            let label = numbers(mode, s);
            let (label_x, label_y) =
                if i == 0 && above > 0.0 { (x + (w - pill(&label)) / 2.0, y - ABOVE) } else { (x + w + 10.0, y + h / 2.0 - 12.0) };
            right = right.max(x + w).max(label_x + pill(&label));
            out.push(PreviewBox { frame: Bar { x, y, w, h }, label, label_x, label_y });
            y += h + DOWN;
        }
        x = right + ACROSS;
    }
    (x - ACROSS + 16.0, scale, out)
}

/// `archtoys --ruler-speed` (the release benchmark, v1.0.0): how long
/// finding the edges takes on a 3840 x 2160 screen, the median of 7 runs at
/// each point. A wide flat area is the slow case (the search runs from edge to
/// edge), a busy one (a little noise in every pixel) the usual one. Returns
/// (what, ms) and the slowest.
pub fn speed_report() -> (Vec<(String, f64)>, f64) {
    let (w, h) = (3840u32, 2160u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut seed = 0x2545_f491_u32;
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            // the left half one flat gray, the right half gray with noise (a photo, text)
            let v = if x < w / 2 {
                90
            } else {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                90 + (seed % 40) as u8
            };
            rgba[i..i + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    let points = [("a flat area (edge to edge)", (960, 1080)), ("a busy area", (2880, 1080))];
    let mut lines = vec![];
    let mut worst = 0.0f64;
    for (what, point) in points {
        let mut times: Vec<f64> = (0..7)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(reach(&rgba, w, h, point, 30, |_, _| true));
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        let took = times[times.len() / 2];
        worst = worst.max(took);
        lines.push((what.to_string(), took));
    }
    (lines, worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image of `w` x `h` filled with `bg`, with a rectangle of `fg`.
    fn image(w: u32, h: u32, bg: Rgb, rect: (u32, u32, u32, u32), fg: Rgb) -> Vec<u8> {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = x >= rect.0 && x < rect.0 + rect.2 && y >= rect.1 && y < rect.1 + rect.3;
                let c = if inside { fg } else { bg };
                px.extend([c.0, c.1, c.2, 255]);
            }
        }
        px
    }

    #[test]
    fn the_edges_are_where_the_color_changes() {
        // a 100 x 40 gray box at (50, 30) on white
        let img = image(300, 200, (255, 255, 255), (50, 30, 100, 40), (128, 128, 128));
        assert_eq!(reach(&img, 300, 200, (80, 45), 30, all), (50, 149, 30, 69));
        // from the white around it: up to the box, and the image's edges
        assert_eq!(reach(&img, 300, 200, (10, 45), 30, all), (0, 49, 0, 199));
        // a color close enough counts as the same surface (tolerance), until it doesn't
        let soft = image(300, 200, (200, 200, 200), (100, 0, 50, 200), (215, 200, 200));
        assert_eq!(reach(&soft, 300, 200, (10, 10), 30, all).1, 299);
        assert_eq!(reach(&soft, 300, 200, (10, 10), 10, all).1, 99);
    }

    fn all(_: i32, _: i32) -> bool {
        true
    }

    #[test]
    fn a_measure_stays_on_its_screen() {
        // two screens side by side, 100 and 200 wide, all white: the lines stop at the screen's edge
        let img = image(300, 200, (255, 255, 255), (0, 0, 0, 0), (0, 0, 0));
        let left = |x: i32, _: i32| x < 100;
        let right = |x: i32, _: i32| x >= 100;
        assert_eq!(reach(&img, 300, 200, (50, 50), 30, left), (0, 99, 0, 199));
        assert_eq!(reach(&img, 300, 200, (150, 50), 30, right), (100, 299, 0, 199));
        // across screens: on to the other one
        assert_eq!(reach(&img, 300, 200, (50, 50), 30, all), (0, 299, 0, 199));
        // a gap between screens of different sizes isn't a screen: it stops there
        // (the left screen is only 150 high, so below it is a gap)
        let not_gap = |x: i32, y: i32| x >= 100 || y < 150;
        assert_eq!(reach(&img, 300, 200, (150, 180), 30, not_gap).0, 100);
    }

    #[test]
    fn three_shapes_at_most() {
        // 2 kept and the one being drawn: a 3rd Shift-click is refused ("3 is the most")
        assert!(room_to_keep(0));
        assert!(room_to_keep(1));
        assert!(!room_to_keep(2));
    }

    #[test]
    fn a_measure_is_never_bigger_than_the_screens() {
        let screens = [(1920, 1080), (3840, 2160)];
        assert_eq!(most(&screens, 0, false), (1920, 1080));
        assert_eq!(most(&screens, 1, false), (3840, 2160));
        // across screens: never more than both added up, either way (side by side or stacked)
        assert_eq!(most(&screens, 0, true), (5760, 3240));
        assert_eq!(capped(Size { w: 1921, h: 1081 }, most(&screens, 0, false)), Size { w: 1920, h: 1080 });
        assert_eq!(capped(Size { w: 2500, h: 1500 }, most(&screens, 0, true)), Size { w: 2500, h: 1500 });
        assert_eq!(capped(Size { w: 6000, h: 4000 }, most(&screens, 1, true)), Size { w: 5760, h: 3240 });
    }

    #[test]
    fn sizes_as_text_in_every_unit() {
        let s = Size { w: 360, h: 94 };
        assert_eq!(text(Mode::Spacing, s, Unit::Px, None), "360 × 94 px");
        assert_eq!(text(Mode::Horizontal, s, Unit::Px, None), "360 px");
        assert_eq!(text(Mode::Vertical, s, Unit::Px, None), "94 px");
        // a screen without its size: px whatever the setting
        assert_eq!(text(Mode::Spacing, s, Unit::Cm, None), "360 × 94 px");
        // 0.264 mm per pixel (a 96 dpi screen)
        assert_eq!(text(Mode::Spacing, s, Unit::Cm, Some(0.264)), "9.5 × 2.5 cm");
        assert_eq!(text(Mode::Spacing, s, Unit::In, Some(0.264)), "3.74 × 0.98 in");
        assert_eq!(physical_line(Mode::Spacing, s, Some(0.264)), "≈ 9.5 × 2.5 cm on this screen");
        assert_eq!(physical_line(Mode::Spacing, s, None), "");
        let shapes = [Size { w: 300, h: 150 }, Size { w: 200, h: 200 }, Size { w: 120, h: 60 }];
        assert_eq!(text_all(Mode::Bounds, &shapes, Unit::Px, None), "300 × 150, 200 × 200, 120 × 60 px");
        assert_eq!(text_all(Mode::Bounds, &shapes[..1], Unit::Cm, Some(0.264)), "7.9 × 4.0 cm");
    }

    #[test]
    fn the_lines_take_the_last_bright_pick() {
        // the examples on the mock-up
        assert!(is_bright((0xE0, 0x40, 0x30)));
        assert!(is_bright((0x20, 0xA0, 0x60)));
        assert!(!is_bright((0x1F, 0x23, 0x28)));
        assert!(!is_bright((0xEE, 0xF1, 0xF4)));
        assert_eq!(line_color(&[(0x1F, 0x23, 0x28), (0x20, 0xA0, 0x60), (0xE0, 0x40, 0x30)]), (0x20, 0xA0, 0x60));
        assert_eq!(line_color(&[(0x1F, 0x23, 0x28)]), DEFAULT_LINE);
    }

    #[test]
    fn the_icon_has_a_tooth_per_cm_between_4_and_7() {
        // estimated at 96 dpi: 38 px is about 1 cm
        assert_eq!(teeth(30, None), 4);
        assert_eq!(teeth(190, None), 5);
        assert_eq!(teeth(227, None), 6);
        assert_eq!(teeth(265, None), 7);
        assert_eq!(teeth(950, None), 7);
        // a screen that reports its size: 0.5 mm per pixel, 120 px = 6 cm
        assert_eq!(teeth(120, Some(0.5)), 6);
        // short, long, short... : 4 teeth is the icon as drawn (3, 4, 3, 4 long)
        let svg = icon_svg(4, 1.4);
        assert!(svg.contains("M6.50 8v3M10.50 8v4M14.50 8v3M18.50 8v4"), "{svg}");
    }

    #[test]
    fn several_shapes_are_drawn_in_order() {
        assert_eq!(style(0, 1), Style::Solid);
        assert_eq!((style(0, 2), style(1, 2)), (Style::Dashed, Style::Solid));
        assert_eq!((style(0, 3), style(1, 3), style(2, 3)), (Style::Faint, Style::Dashed, Style::Solid));
        // several: one scale, the tallest 272 high, each pill right of its box
        let (w, scale, three) = boxes(Mode::Bounds, &[Size { w: 120, h: 340 }, Size { w: 220, h: 140 }, Size { w: 64, h: 64 }]);
        assert_eq!(three.len(), 3);
        assert!((scale - 0.8).abs() < 0.001, "{scale}");
        assert!((three[0].frame.h - 272.0).abs() < 0.01 && (three[1].frame.w - 176.0).abs() < 0.01);
        // the tall one alone, the other two under each other in a second column
        assert!(three[1].frame.x > three[0].label_x && three[2].frame.x == three[1].frame.x);
        assert!(three[2].frame.y >= three[1].frame.y + three[1].frame.h + 60.0);
        // the wide one's pill above it, the small one's beside it
        assert!(three[1].label_y < three[1].frame.y && three[2].label_x > three[2].frame.x + three[2].frame.w);
        assert!(w < 500.0, "fits the page's drawing as it is: {w}");
        assert!(w > three[2].label_x);
        assert_eq!(three[0].label, "120 × 340");
        // small ones aren't blown up, a 3 x 400 px line still shows
        assert_eq!(boxes(Mode::Bounds, &[Size { w: 30, h: 20 }, Size { w: 10, h: 10 }]).1, 1.0);
        assert!(boxes(Mode::Bounds, &[Size { w: 3, h: 400 }, Size { w: 3, h: 3 }]).2[0].frame.w >= 6.0);
    }

    #[test]
    fn dashes_go_round_the_box() {
        let d = dashes(0.0, 0.0, 20.0, 10.0, 2.0, 6.0, 4.0);
        // top and bottom: 20 / (6 + 4) = 2 each, the sides: 1 each... rounded up
        assert_eq!(d.iter().filter(|b| b.h == 2.0).count(), 4);
        assert!(d.iter().all(|b| b.x >= 0.0 && b.x + b.w <= 20.0 && b.y >= 0.0 && b.y + b.h <= 10.0));
    }
}

#[cfg(test)]
mod hunt_tests {
    use super::*;

    #[test]
    fn measuring_survives_odd_screens_and_sizes() {
        let mut rng = crate::hunt::Rng::new(11);
        // a screenshot of every odd size, and a point inside, on the edge and far outside
        for (w, h) in [(1u32, 1u32), (2, 1), (1, 2), (5, 5), (300, 2)] {
            let rgba = rng.bytes((w * h * 4) as usize);
            for p in [(0, 0), (-5, -5), (w as i32, h as i32), (i32::MAX, i32::MIN), (1, 0)] {
                for tolerance in [-1, 0, 255, i32::MAX] {
                    let _ = reach(&rgba, w, h, p, tolerance, |_, _| true);
                }
            }
        }
        let sizes = [Size { w: 0, h: 0 }, Size { w: 1, h: 1 }, Size { w: u32::MAX, h: u32::MAX }, Size { w: 0, h: 40_000 }];
        for mode in [Mode::Bounds, Mode::Spacing, Mode::Horizontal, Mode::Vertical] {
            for s in sizes {
                for unit in [Unit::Px, Unit::Cm, Unit::In] {
                    for mm in [None, Some(0.0), Some(-1.0), Some(f32::NAN), Some(f32::INFINITY), Some(1e30)] {
                        let _ = (text(mode, s, unit, mm), physical_line(mode, s, mm));
                    }
                }
            }
            let _ = boxes(mode, &sizes);
            let _ = boxes(mode, &[]);
        }
        for mm in [None, Some(0.0), Some(-1.0), Some(f32::NAN), Some(f32::INFINITY)] {
            let _ = teeth(u32::MAX, mm);
        }
        let _ = (most(&[], 3, true), most(&[], 0, false), most(&[(u32::MAX, u32::MAX), (u32::MAX, 1)], 9, true));
        let _ = (screen_px(i32::MIN, 0), screen_px(i32::MAX, -1));
        let _ = dashes(0.0, 0.0, 10.0, 10.0, 2.0, 0.0, 0.0);
        for side in [f32::NAN, f32::INFINITY, -50.0, 0.0, 100_000.0] {
            let _ = dashes(0.0, 0.0, side, side, 2.0, 5.0, 3.0);
        }
    }
}
