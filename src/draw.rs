//! The strip's look: one column per account, two bars and two reset pills.
//! All positions are in pixels at 100% scaling. The canvas scales them.
use crate::{refresh::Snapshot, Reading};
use std::{ptr::null_mut, result::Result::Ok}; // GDI+ also defines an Ok.
use windows_sys::{core::w, Win32::Graphics::GdiPlus::*};

pub const HEIGHT: f32 = 42.;

/// ARGB colors.
const SURFACE: u32 = 0xff11171c;
const BORDER: u32 = 0xff2a323b;
const DEMO_BORDER: u32 = 0xffa86f1c;
const TRACK: u32 = 0xff28323b;
const LABEL: u32 = 0xfff2f4f6;
const MUTED: u32 = 0xffa3abb5;

/// Account colors for the five-hour bar, and a lighter tint for the weekly one.
pub const PALETTE: [(u32, u32); 4] = [
    (0xfff59e0b, 0xffffcc99),
    (0xff1d84ff, 0xff4c9fff),
    (0xffff453a, 0xffff7d72),
    (0xff6a63f6, 0xff8b86ff),
];

struct Tone {
    text: u32,
    fill: u32,
    border: u32,
}
const NEUTRAL: Tone = Tone {
    text: MUTED,
    fill: 0xff1b222a,
    border: 0xff303943,
};
const SOON: Tone = Tone {
    text: 0xffe9bd7c,
    fill: 0xff2d261b,
    border: 0xff5a4523,
};
const FULL: Tone = Tone {
    text: 0xffff7a70,
    fill: 0xff341b1d,
    border: 0xff6d2b2b,
};

pub struct Column {
    pub label: String,
    pub result: Snapshot,
    pub color: (u32, u32),
}

#[derive(Clone, Copy, PartialEq)]
enum Window {
    FiveHour,
    SevenDay,
}

fn status(e: &str) -> &str {
    match e {
        "expired" => "Expired",
        "auth" => "Login rejected",
        "missing" => "Missing file",
        "missing_token" | "missing_account" => "Not signed in",
        "limited" => "Rate limited",
        "loading" => "Checking…",
        "skipped (requires --allow-agy)" => "AGY off",
        "group" => "Group missing",
        "identity" => "ID mismatch",
        "cli_error" => "CLI error",
        _ => e,
    }
}

/// Two units at most, and hours alone once minutes stop mattering.
fn countdown(seconds: u64) -> String {
    let m = seconds.div_ceil(60);
    match (m / 1440, m % 1440 / 60, m % 60) {
        (0, 0, m) => format!("{m}m"),
        (0, h, m) if h < 10 => format!("{h}h {m}m"),
        (0, h, _) => format!("{h}h"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

struct Row {
    percent: String,
    fraction: f32,
    pill: Option<String>,
    tone: &'static Tone,
}

fn row(reading: Option<&Reading>, window: Window, now: u64) -> Row {
    let unknown = |pill| Row {
        percent: "—".into(),
        fraction: 0.,
        pill,
        tone: &NEUTRAL,
    };
    let Some(r) = reading.filter(|r| (0.0..=100.0).contains(&r.remaining)) else {
        return unknown(None);
    };
    let left = match r.reset {
        // The window ended, so the last percentage no longer applies.
        Some(end) if end <= now => return unknown(Some("due".into())),
        Some(end) => Some(end - now),
        None => None,
    };
    let soon = match window {
        Window::FiveHour => 3600,
        Window::SevenDay => 86400,
    };
    Row {
        percent: format!("{:.0}%", r.used()),
        fraction: (r.used() / 100.) as f32,
        pill: left.map(countdown),
        tone: if r.used() >= 99.5 {
            &FULL
        } else if left.is_some_and(|s| s <= soon) {
            &SOON
        } else {
            &NEUTRAL
        },
    }
}

pub fn start() -> bool {
    let input = GdiplusStartupInput {
        GdiplusVersion: 1,
        ..Default::default()
    };
    let mut token = 0;
    unsafe { GdiplusStartup(&mut token, &input, null_mut()) == 0 }
}

struct Canvas {
    image: *mut GpBitmap,
    graphics: *mut GpGraphics,
    label: *mut GpFont,
    small: *mut GpFont,
    pill: *mut GpFont,
    format: *mut GpStringFormat,
}

impl Canvas {
    /// Draws into premultiplied 32-bit pixels, which must outlive the canvas.
    unsafe fn new(pixels: *mut u8, width: i32, height: i32, scale: f32) -> Self {
        const PREMULTIPLIED_ARGB: i32 = 0xE200B;
        let mut image = null_mut();
        GdipCreateBitmapFromScan0(
            width,
            height,
            width * 4,
            PREMULTIPLIED_ARGB,
            pixels,
            &mut image,
        );
        let mut graphics = null_mut();
        GdipGetImageGraphicsContext(image as *mut GpImage, &mut graphics);
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
        GdipScaleWorldTransform(graphics, scale, scale, 0);
        let mut generic = null_mut();
        GdipStringFormatGetGenericTypographic(&mut generic);
        let mut format = null_mut();
        GdipCloneStringFormat(generic, &mut format);
        GdipSetStringFormatFlags(format, StringFormatFlagsNoWrap);
        GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);
        GdipSetStringFormatLineAlign(format, StringAlignmentCenter);
        Canvas {
            image,
            graphics,
            label: font(w!("Segoe UI Semibold"), 13.),
            small: font(w!("Segoe UI"), 11.),
            pill: font(w!("Segoe UI"), 10.5),
            format,
        }
    }

    unsafe fn rounded(&self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: u32, border: u32) {
        let d = (2. * r).min(h).min(w);
        let mut path = null_mut();
        GdipCreatePath(FillModeAlternate, &mut path);
        GdipAddPathArc(path, x, y, d, d, 180., 90.);
        GdipAddPathArc(path, x + w - d, y, d, d, 270., 90.);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0., 90.);
        GdipAddPathArc(path, x, y + h - d, d, d, 90., 90.);
        GdipClosePathFigure(path);
        with_brush(fill, |brush| {
            GdipFillPath(self.graphics, brush, path);
        });
        if border != 0 {
            with_pen(border, 1., |pen| {
                GdipDrawPath(self.graphics, pen, path);
            });
        }
        GdipDeletePath(path);
    }

    unsafe fn dot(&self, x: f32, y: f32, r: f32, color: u32) {
        with_brush(color, |brush| {
            GdipFillEllipse(self.graphics, brush, x - r, y - r, 2. * r, 2. * r);
        });
    }

    unsafe fn line(&self, from: (f32, f32), to: (f32, f32), color: u32) {
        with_pen(color, 1., |pen| {
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapFlat);
            GdipDrawLine(self.graphics, pen, from.0, from.1, to.0, to.1);
        });
    }

    unsafe fn clock(&self, x: f32, y: f32, color: u32) {
        with_pen(color, 1., |pen| {
            GdipDrawEllipse(self.graphics, pen, x - 3.5, y - 3.5, 7., 7.);
        });
        self.line((x, y - 1.8), (x, y), color);
        self.line((x, y), (x + 1.4, y + 0.6), color);
    }

    unsafe fn measure(&self, font: *mut GpFont, s: &str) -> f32 {
        let chars: Vec<u16> = s.encode_utf16().collect();
        let room = RectF {
            Width: 1000.,
            Height: 100.,
            ..Default::default()
        };
        let mut used = RectF::default();
        GdipSetStringFormatAlign(self.format, StringAlignmentNear);
        GdipMeasureString(
            self.graphics,
            chars.as_ptr(),
            chars.len() as i32,
            font,
            &room,
            self.format,
            &mut used,
            null_mut(),
            null_mut(),
        );
        used.Width.ceil()
    }

    /// Text centered on the line y, in a box from x to x + w.
    #[allow(clippy::too_many_arguments)]
    unsafe fn text(
        &self,
        font: *mut GpFont,
        x: f32,
        y: f32,
        w: f32,
        align: StringAlignment,
        color: u32,
        s: &str,
    ) {
        let chars: Vec<u16> = s.encode_utf16().collect();
        let area = RectF {
            X: x,
            Y: y - 10.,
            Width: w,
            Height: 20.,
        };
        GdipSetStringFormatAlign(self.format, align);
        with_brush(color, |brush| {
            GdipDrawString(
                self.graphics,
                chars.as_ptr(),
                chars.len() as i32,
                font,
                &area,
                self.format,
                brush,
            );
        });
    }

    unsafe fn label_width(&self, s: &str) -> f32 {
        (self.measure(self.label, s) + 1.).min(84.)
    }

    /// Room for the widest usual countdown, so columns do not move each minute.
    unsafe fn pill_room(&self) -> f32 {
        self.measure(self.pill, "4h 44m") + PILL_PADDING
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            for font in [self.label, self.small, self.pill] {
                GdipDeleteFont(font);
            }
            GdipDeleteStringFormat(self.format);
            GdipDeleteGraphics(self.graphics);
            GdipDisposeImage(self.image as *mut GpImage);
        }
    }
}

unsafe fn font(name: *const u16, size: f32) -> *mut GpFont {
    let mut family = null_mut();
    let mut result = null_mut();
    if GdipCreateFontFamilyFromName(name, null_mut(), &mut family) == 0 {
        GdipCreateFont(family, size, FontStyleRegular, UnitWorld, &mut result);
        GdipDeleteFontFamily(family);
    }
    if result.is_null() {
        // Shared by GDI+, so it must not be deleted.
        let mut generic = null_mut();
        GdipGetGenericFontFamilySansSerif(&mut generic);
        GdipCreateFont(generic, size, FontStyleRegular, UnitWorld, &mut result);
    }
    result
}

unsafe fn with_brush(color: u32, draw: impl FnOnce(*mut GpBrush)) {
    let mut brush = null_mut();
    GdipCreateSolidFill(color, &mut brush);
    draw(brush as *mut GpBrush);
    GdipDeleteBrush(brush as *mut GpBrush);
}

unsafe fn with_pen(color: u32, width: f32, draw: impl FnOnce(*mut GpPen)) {
    let mut pen = null_mut();
    GdipCreatePen1(color, width, UnitWorld, &mut pen);
    draw(pen);
    GdipDeletePen(pen);
}

const EDGE: f32 = 11.;
const DOT: f32 = 13.;
const LABEL_GAP: f32 = 7.;
const BAR: f32 = 30.;
const PERCENT: f32 = 31.;
const PILL_GAP: f32 = 5.;
const PILL_PADDING: f32 = 20.;
const BETWEEN: f32 = 17.;

/// Width of the whole strip. It depends on labels only, never on readings.
pub fn width(columns: &[Column]) -> f32 {
    let mut pixel = [0u8; 4];
    unsafe {
        let canvas = Canvas::new(pixel.as_mut_ptr(), 1, 1, 1.);
        let fixed = DOT + LABEL_GAP + BAR + PERCENT + PILL_GAP + canvas.pill_room();
        let labels: f32 = columns.iter().map(|c| canvas.label_width(&c.label)).sum();
        let n = columns.len() as f32;
        (2. * EDGE + labels + n * fixed + (n - 1.) * BETWEEN).ceil()
    }
}

/// Draws the strip into cleared top-down 32-bit pixels.
///
/// # Safety
/// `pixels` must hold `size.0 * size.1` pixels.
pub unsafe fn paint(
    pixels: *mut u8,
    size: (i32, i32),
    scale: f32,
    columns: &[Column],
    demo: bool,
    now: u64,
) {
    let c = Canvas::new(pixels, size.0, size.1, scale);
    let (w, h) = (size.0 as f32 / scale, size.1 as f32 / scale);
    let border = if demo { DEMO_BORDER } else { BORDER };
    c.rounded(0.5, 0.5, w - 1., h - 1., 11., SURFACE, border);
    let middle = h / 2.;
    let pill_room = c.pill_room();
    let mut x = EDGE;
    for (i, column) in columns.iter().enumerate() {
        if i > 0 {
            let line = x - BETWEEN / 2.;
            c.line((line, middle - 9.), (line, middle + 9.), 0xff2f3841);
        }
        let (strong, light) = column.color;
        // A soft glow, as stacked translucent circles.
        for (r, alpha) in [(7., 0x12), (5.8, 0x1c), (4.7, 0x2c)] {
            c.dot(x + 4., middle, r, strong & 0x00ff_ffff | alpha << 24);
        }
        c.dot(x + 4., middle, 3.6, strong);
        x += DOT;
        let label = c.label_width(&column.label);
        c.text(
            c.label,
            x,
            middle,
            label,
            StringAlignmentNear,
            LABEL,
            &column.label,
        );
        x += label + LABEL_GAP;
        let end = x + BAR + PERCENT + PILL_GAP + pill_room;
        match &column.result {
            Err(e) => c.text(
                c.small,
                x,
                middle,
                end - x,
                StringAlignmentNear,
                MUTED,
                status(e),
            ),
            Ok(report) => {
                for (y, reading, window, color) in [
                    (middle - 9., &report.five_hour, Window::FiveHour, strong),
                    (middle + 9., &report.seven_day, Window::SevenDay, light),
                ] {
                    let row = row(reading.as_ref(), window, now);
                    c.rounded(x, y - 2.5, BAR, 5., 2.5, TRACK, 0);
                    if row.fraction > 0. {
                        let fill = (BAR * row.fraction).max(2.);
                        c.rounded(x, y - 2.5, fill, 5., 2.5, color, 0);
                    }
                    c.text(
                        c.small,
                        x + BAR,
                        y,
                        PERCENT,
                        StringAlignmentFar,
                        row.tone.text,
                        &row.percent,
                    );
                    if let Some(pill) = &row.pill {
                        let text = c.measure(c.pill, pill);
                        let left = end - text - PILL_PADDING;
                        c.rounded(
                            left + 0.5,
                            y - 7.5,
                            text + PILL_PADDING - 1.,
                            15.,
                            7.5,
                            row.tone.fill,
                            row.tone.border,
                        );
                        c.clock(left + 8.5, y, row.tone.text);
                        c.text(
                            c.pill,
                            left + 15.,
                            y,
                            text + 4.,
                            StringAlignmentNear,
                            row.tone.text,
                            pill,
                        );
                    }
                }
            }
        }
        x = end + BETWEEN;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(used: f64, reset: Option<u64>, window: Window) -> (String, Option<String>, u32) {
        let reading = Reading {
            remaining: 100. - used,
            reset,
        };
        let row = row(Some(&reading), window, 1000);
        (row.percent, row.pill, row.tone.text)
    }

    #[test]
    fn countdowns_stay_compact() {
        for (seconds, expected) in [
            (1, "1m"),
            (13 * 60, "13m"),
            (3600, "1h 0m"),
            (16_380, "4h 33m"),
            (13 * 3600 + 300, "13h"),
            (3 * 86_400 + 18 * 3600, "3d 18h"),
        ] {
            assert_eq!(countdown(seconds), expected);
        }
    }

    #[test]
    fn reset_and_missing_are_distinct() {
        use Window::*;
        assert_eq!(
            at(100., Some(1000), FiveHour),
            ("—".into(), Some("due".into()), NEUTRAL.text)
        );
        assert_eq!(at(21., None, FiveHour), ("21%".into(), None, NEUTRAL.text));
        assert_eq!(at(0., None, SevenDay).0, "0%");
        assert_eq!(at(101., None, SevenDay).0, "—");
        let missing = row(None, FiveHour, 0);
        assert_eq!((missing.percent.as_str(), missing.pill), ("—", None));
    }

    #[test]
    fn colors_mark_full_quotas_and_nearby_resets() {
        use Window::*;
        let tone = |used, seconds: u64, window| at(used, Some(1000 + seconds), window).2;
        assert_eq!(tone(0., 13 * 60, FiveHour), SOON.text);
        assert_eq!(tone(3., 16_380, FiveHour), NEUTRAL.text);
        // The same time left is soon for a week, not for five hours.
        assert_eq!(tone(21., 13 * 3600, SevenDay), SOON.text);
        assert_eq!(tone(38., 4 * 86_400, SevenDay), NEUTRAL.text);
        assert_eq!(tone(100., 60, FiveHour), FULL.text);
        assert_eq!(tone(99.6, 9000, SevenDay), FULL.text);
    }
}
