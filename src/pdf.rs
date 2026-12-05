//! A small PDF writer for exported reports: pages of text, filled rectangles, lines and
//! milestone diamonds, nothing more.
//!
//! Text uses the app's own Inter fonts, embedded whole (compressed) as Type0 / CIDFontType2 fonts
//! with Identity-H encoding, so any character Inter has prints, and a ToUnicode map keeps the
//! text copyable and searchable. A font is embedded only when some text uses it.
//!
//! Callers work in PDF points with the origin at the top-left of the page; the writer turns that
//! into PDF's bottom-left coordinates.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;
use ttf_parser::{Face, GlyphId};

/// The app's fonts, picked by [`fonts!`]: in full on the desktop, and on the web cut down to the
/// Latin, Greek and Cyrillic letters and the symbols in use (assets/fonts/web), which saves about
/// a megabyte of download. Remake the web copies after updating a font with:
/// `pyftsubset <font>.ttf --output-file=web/<font>.ttf --no-hinting --desubroutinize
/// --layout-features='kern,liga,calt,tnum,case' --unicodes="U+0000-024F,U+0259,U+02B0-036F,
/// U+0370-04FF,U+1E00-1EFF,U+2000-23FF,U+2460-27BF,U+FB00-FB06,U+FEFF,U+FFFD"`
macro_rules! font {
    ($name:literal) => {{
        #[cfg(not(target_arch = "wasm32"))]
        let bytes: &[u8] = include_bytes!(concat!("../assets/fonts/", $name));
        #[cfg(target_arch = "wasm32")]
        let bytes: &[u8] = include_bytes!(concat!("../assets/fonts/web/", $name));
        bytes
    }};
}

/// The fonts behind `Weight::Regular` and `Weight::Bold`.
pub const REGULAR_TTF: &[u8] = font!("Inter-Regular.ttf");
pub const BOLD_TTF: &[u8] = font!("Inter-SemiBold.ttf");
/// The other weights the interface uses.
pub const MEDIUM_TTF: &[u8] = font!("Inter-Medium.ttf");
pub const DISPLAY_TTF: &[u8] = font!("InterDisplay-SemiBold.ttf");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weight {
    Regular,
    /// Inter SemiBold.
    Bold,
}

impl Weight {
    fn index(self) -> usize {
        match self {
            Weight::Regular => 0,
            Weight::Bold => 1,
        }
    }
}

/// An RGB colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    fn ops(self, op: &str) -> String {
        let c = |v: u8| num(v as f32 / 255.0);
        format!("{} {} {} {op}", c(self.0), c(self.1), c(self.2))
    }
}

/// One of the two embedded fonts, parsed once.
struct Font {
    face: Face<'static>,
    data: &'static [u8],
    name: &'static str,
    upem: f32,
    stem_v: u32,
}

fn font(w: Weight) -> &'static Font {
    static FONTS: OnceLock<[Font; 2]> = OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        let load = |data: &'static [u8], name, stem_v| {
            let face = Face::parse(data, 0).expect("the bundled Inter font parses");
            let upem = face.units_per_em().max(1) as f32;
            Font {
                face,
                data,
                name,
                upem,
                stem_v,
            }
        };
        [
            load(REGULAR_TTF, "Inter-Regular", 80),
            load(BOLD_TTF, "Inter-SemiBold", 120),
        ]
    });
    &fonts[w.index()]
}

impl Font {
    /// The glyph for `c`, falling back to '?' and then to the missing glyph.
    fn glyph(&self, c: char) -> GlyphId {
        self.face
            .glyph_index(c)
            .or_else(|| self.face.glyph_index('?'))
            .unwrap_or(GlyphId(0))
    }

    /// Advance of `g` in thousandths of the font size, as PDF widths are given.
    fn advance(&self, g: GlyphId) -> f32 {
        self.face.glyph_hor_advance(g).unwrap_or(0) as f32 * 1000.0 / self.upem
    }

    fn scale(&self, v: i16) -> i32 {
        (v as f32 * 1000.0 / self.upem).round() as i32
    }
}

/// Width of `s` in points when set at `size`.
pub fn text_width(s: &str, size: f32, w: Weight) -> f32 {
    let f = font(w);
    s.chars().map(|c| f.advance(f.glyph(c))).sum::<f32>() * size / 1000.0
}

/// Breaks `s` into lines no wider than `max_w`, at spaces where it can and inside words that are
/// too long for a line of their own. Line breaks in `s` are kept; blank input gives no lines.
pub fn wrap(s: &str, size: f32, w: Weight, max_w: f32) -> Vec<String> {
    let mut out = Vec::new();
    if s.trim().is_empty() {
        return out;
    }
    let fits = |t: &str| text_width(t, size, w) <= max_w;
    for para in s.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let joined = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if fits(&joined) {
                line = joined;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // The word starts a new line; split it wherever it overflows.
            for c in word.chars() {
                line.push(c);
                if !fits(&line) && line.chars().count() > 1 {
                    line.pop();
                    out.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        out.push(line);
    }
    out
}

/// `s` shortened with "…" to fit in `max_w`, or `s` itself when it already fits.
pub fn ellipsize(s: &str, size: f32, w: Weight, max_w: f32) -> String {
    if text_width(s, size, w) <= max_w {
        return s.to_string();
    }
    let mut t: Vec<char> = s.chars().collect();
    while !t.is_empty() {
        t.pop();
        let cut = format!("{}…", t.iter().collect::<String>().trim_end());
        if text_width(&cut, size, w) <= max_w {
            return cut;
        }
    }
    String::new()
}

/// A number as PDF wants it: at most two decimals, no trailing zeros.
fn num(v: f32) -> String {
    let s = format!("{:.2}", if v.is_finite() { v } else { 0.0 });
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// One page: its drawing operators and the glyphs its text uses (glyph id → the character it
/// shows, for the ToUnicode map), per weight.
pub struct Page {
    height: f32,
    ops: String,
    used: [BTreeMap<u16, char>; 2],
}

impl Page {
    /// Draws `s` with its left end at `x` and its baseline at `y_baseline`.
    pub fn text(&mut self, x: f32, y_baseline: f32, size: f32, w: Weight, c: Color, s: &str) {
        if s.is_empty() {
            return;
        }
        let f = font(w);
        let mut hex = String::with_capacity(s.len() * 4);
        for ch in s.chars() {
            let g = f.glyph(ch);
            let shown = if f.face.glyph_index(ch).is_some() {
                ch
            } else if g.0 == 0 {
                '\u{FFFD}'
            } else {
                '?'
            };
            self.used[w.index()].entry(g.0).or_insert(shown);
            let _ = write!(hex, "{:04X}", g.0);
        }
        let _ = writeln!(
            self.ops,
            "BT /F{} {} Tf {} {} {} Td <{hex}> Tj ET",
            w.index() + 1,
            num(size),
            c.ops("rg"),
            num(x),
            num(self.height - y_baseline)
        );
    }

    /// Fills the rectangle whose top-left corner is (`x`, `y`).
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Color) {
        let _ = writeln!(
            self.ops,
            "{} {} {} {} {} re f",
            fill.ops("rg"),
            num(x),
            num(self.height - y - h),
            num(w),
            num(h)
        );
    }

    /// Fills a rectangle with corners rounded by `r` (limited to half the shorter side).
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: Color) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        if r <= 0.0 {
            return self.rect(x, y, w, h, fill);
        }
        // Bottom-left origin from here on; k places the Bézier handles of a quarter circle.
        let (x0, y0, x1, y1) = (x, self.height - y - h, x + w, self.height - y);
        let k = r * 0.552_284_8;
        let p = |a: f32, b: f32| format!("{} {}", num(a), num(b));
        let mut o = format!("{} {} m ", fill.ops("rg"), p(x0 + r, y0));
        let _ = write!(
            o,
            "{} l {} {} {} c ",
            p(x1 - r, y0),
            p(x1 - r + k, y0),
            p(x1, y0 + r - k),
            p(x1, y0 + r)
        );
        let _ = write!(
            o,
            "{} l {} {} {} c ",
            p(x1, y1 - r),
            p(x1, y1 - r + k),
            p(x1 - r + k, y1),
            p(x1 - r, y1)
        );
        let _ = write!(
            o,
            "{} l {} {} {} c ",
            p(x0 + r, y1),
            p(x0 + r - k, y1),
            p(x0, y1 - r + k),
            p(x0, y1 - r)
        );
        let _ = write!(
            o,
            "{} l {} {} {} c h f",
            p(x0, y0 + r),
            p(x0, y0 + r - k),
            p(x0 + r - k, y0),
            p(x0 + r, y0)
        );
        self.ops.push_str(&o);
        self.ops.push('\n');
    }

    /// Strokes a straight line `width` points thick.
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, c: Color) {
        let (ya, yb) = (self.height - y1, self.height - y2);
        let _ = writeln!(
            self.ops,
            "{} w {} {} {} m {} {} l S",
            num(width),
            c.ops("RG"),
            num(x1),
            num(ya),
            num(x2),
            num(yb)
        );
    }

    /// Fills a diamond (a milestone marker) centred on (`cx`, `cy`), `r` from centre to each tip.
    pub fn diamond(&mut self, cx: f32, cy: f32, r: f32, fill: Color) {
        let cy = self.height - cy;
        let _ = writeln!(
            self.ops,
            "{} {} {} m {} {} l {} {} l {} {} l h f",
            fill.ops("rg"),
            num(cx),
            num(cy + r),
            num(cx + r),
            num(cy),
            num(cx),
            num(cy - r),
            num(cx - r),
            num(cy)
        );
    }
}

/// A document of equally sized pages.
pub struct Doc {
    width: f32,
    height: f32,
    title: Option<String>,
    pages: Vec<Page>,
}

impl Doc {
    /// A document whose pages are `width` × `height` points (A4 is 595 × 842).
    pub fn new(width: f32, height: f32) -> Doc {
        Doc {
            width,
            height,
            title: None,
            pages: Vec::new(),
        }
    }

    /// The title viewers show for the document.
    pub fn set_title(&mut self, title: &str) {
        self.title = Some(title.to_string());
    }

    /// Starts a new page and returns it.
    pub fn page(&mut self) -> &mut Page {
        self.pages.push(Page {
            height: self.height,
            ops: String::new(),
            used: Default::default(),
        });
        let last = self.pages.len() - 1;
        &mut self.pages[last]
    }

    /// The last page, starting the first one if there is none yet.
    pub fn current(&mut self) -> &mut Page {
        if self.pages.is_empty() {
            return self.page();
        }
        let last = self.pages.len() - 1;
        &mut self.pages[last]
    }

    /// The finished PDF file.
    pub fn finish(mut self) -> Vec<u8> {
        if self.pages.is_empty() {
            self.page();
        }
        // Glyphs used anywhere, per weight.
        let mut used: [BTreeMap<u16, char>; 2] = Default::default();
        for p in &self.pages {
            for (all, mine) in used.iter_mut().zip(&p.used) {
                for (&g, &c) in mine {
                    all.entry(g).or_insert(c);
                }
            }
        }
        // Objects: 1 catalog, 2 page tree, 3 info, then five per embedded font, then two per page.
        let mut w = Writer::default();
        let mut next = 4;
        let mut font_refs = String::new();
        for (i, glyphs) in used.iter().enumerate() {
            if glyphs.is_empty() {
                continue;
            }
            let f = font(if i == 0 {
                Weight::Regular
            } else {
                Weight::Bold
            });
            let _ = write!(font_refs, "/F{} {} 0 R ", i + 1, next);
            write_font(&mut w, next, f, glyphs);
            next += 5;
        }
        let mut kids = String::new();
        for p in &self.pages {
            let (page_obj, content_obj) = (next, next + 1);
            next += 2;
            let _ = write!(kids, "{page_obj} 0 R ");
            w.obj(
                page_obj,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << {font_refs}>> >> /Contents {content_obj} 0 R >>",
                    num(self.width),
                    num(self.height)
                ),
            );
            w.stream(content_obj, "", p.ops.as_bytes());
        }
        w.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
        w.obj(
            2,
            &format!(
                "<< /Type /Pages /Kids [{kids}] /Count {} >>",
                self.pages.len()
            ),
        );
        let title = self
            .title
            .as_deref()
            .map(|t| format!(" /Title {}", utf16_hex(t)))
            .unwrap_or_default();
        w.obj(3, &format!("<< /Producer (PlanDeck){title} >>"));
        w.finish(next)
    }
}

/// Writes the five objects of one embedded font starting at object `n`: the Type0 font, its
/// CIDFont, the font descriptor, the font file and the ToUnicode map.
fn write_font(w: &mut Writer, n: usize, f: &Font, glyphs: &BTreeMap<u16, char>) {
    let face = &f.face;
    w.obj(
        n,
        &format!("<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>", f.name, n + 1, n + 4),
    );
    // Widths, consecutive glyph ids grouped: `first [w w w]`.
    let mut widths = String::new();
    let mut prev: Option<u16> = None;
    for &g in glyphs.keys() {
        let adv = f.advance(GlyphId(g)).round() as i32;
        match prev {
            Some(p) if p + 1 == g => {
                let _ = write!(widths, " {adv}");
            }
            Some(_) => {
                let _ = write!(widths, "] {g} [{adv}");
            }
            None => {
                let _ = write!(widths, "{g} [{adv}");
            }
        }
        prev = Some(g);
    }
    widths.push(']');
    w.obj(
        n + 1,
        &format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /CIDToGIDMap /Identity /W [{widths}] >>",
            f.name,
            n + 2
        ),
    );
    let bb = face.global_bounding_box();
    let cap = face.capital_height().unwrap_or(face.ascender());
    // Flags: 32 = nonsymbolic.
    w.obj(
        n + 2,
        &format!(
            "<< /Type /FontDescriptor /FontName /{} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {} 0 R >>",
            f.name,
            f.scale(bb.x_min),
            f.scale(bb.y_min),
            f.scale(bb.x_max),
            f.scale(bb.y_max),
            num(face.italic_angle()),
            f.scale(face.ascender()),
            f.scale(face.descender()),
            f.scale(cap),
            f.stem_v,
            n + 3
        ),
    );
    w.stream(n + 3, &format!("/Length1 {} ", f.data.len()), f.data);
    w.stream(n + 4, "", to_unicode(glyphs).as_bytes());
}

/// The ToUnicode CMap: each glyph id to the character it was drawn for.
fn to_unicode(glyphs: &BTreeMap<u16, char>) -> String {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let all: Vec<_> = glyphs.iter().collect();
    for chunk in all.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (&g, &c) in chunk {
            let mut buf = [0u16; 2];
            let hex: String = c
                .encode_utf16(&mut buf)
                .iter()
                .map(|u| format!("{u:04X}"))
                .collect();
            let _ = writeln!(s, "<{g:04X}> <{hex}>");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s
}

/// A PDF text string for any text: UTF-16BE with a byte order mark, in hex.
fn utf16_hex(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(out, "{u:04X}");
    }
    out.push('>');
    out
}

/// The file being written and where each object starts in it.
#[derive(Default)]
struct Writer {
    buf: Vec<u8>,
    offsets: BTreeMap<usize, usize>,
}

impl Writer {
    fn start(&mut self, n: usize) {
        if self.buf.is_empty() {
            // The binary comment marks the file as binary for transfer tools.
            self.buf.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
        }
        self.offsets.insert(n, self.buf.len());
        self.buf
            .extend_from_slice(format!("{n} 0 obj\n").as_bytes());
    }

    fn obj(&mut self, n: usize, body: &str) {
        self.start(n);
        self.buf.extend_from_slice(body.as_bytes());
        self.buf.extend_from_slice(b"\nendobj\n");
    }

    /// A Flate-compressed stream; `extra` adds dictionary entries.
    fn stream(&mut self, n: usize, extra: &str, data: &[u8]) {
        let z = miniz_oxide::deflate::compress_to_vec_zlib(data, 9);
        self.start(n);
        self.buf.extend_from_slice(
            format!(
                "<< {extra}/Length {} /Filter /FlateDecode >>\nstream\n",
                z.len()
            )
            .as_bytes(),
        );
        self.buf.extend_from_slice(&z);
        self.buf.extend_from_slice(b"\nendstream\nendobj\n");
    }

    /// Adds the cross-reference table and trailer; `size` is one past the highest object number.
    fn finish(mut self, size: usize) -> Vec<u8> {
        let xref = self.buf.len();
        let mut t = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for n in 1..size {
            match self.offsets.get(&n) {
                Some(off) => {
                    let _ = writeln!(t, "{off:010} 00000 n ");
                }
                None => t.push_str("0000000000 65535 f \n"),
            }
        }
        let _ = write!(
            t,
            "trailer\n<< /Size {size} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        );
        self.buf.extend_from_slice(t.as_bytes());
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Color = Color(0, 0, 0);

    fn sample() -> Vec<u8> {
        let mut d = Doc::new(595.0, 842.0);
        d.set_title("Durum raporu — Q3");
        let p = d.page();
        p.text(
            40.0,
            60.0,
            14.0,
            Weight::Regular,
            BLACK,
            "Çağrı Şükrü İğde ı € — 100",
        );
        p.rect(40.0, 80.0, 100.0, 10.0, Color(200, 30, 30));
        p.round_rect(40.0, 100.0, 100.0, 20.0, 4.0, Color(30, 200, 30));
        p.line(40.0, 130.0, 300.0, 130.0, 0.5, BLACK);
        p.diamond(50.0, 150.0, 6.0, Color(0, 0, 200));
        d.page()
            .text(40.0, 60.0, 12.0, Weight::Regular, BLACK, "Page two");
        d.finish()
    }

    fn contains(hay: &[u8], needle: &str) -> bool {
        hay.windows(needle.len()).any(|w| w == needle.as_bytes())
    }

    fn inflate_all(pdf: &[u8]) -> String {
        // Every stream, decompressed and joined, for looking into.
        let mut out = String::new();
        let mut i = 0;
        while let Some(at) = pdf[i..].windows(7).position(|w| w == b"stream\n") {
            let start = i + at + 7;
            let Some(len) = pdf[start..].windows(10).position(|w| w == b"\nendstream") else {
                break;
            };
            if let Ok(raw) = miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[start..start + len])
            {
                out.push_str(&String::from_utf8_lossy(&raw));
            }
            i = start + len + 10;
        }
        out
    }

    #[test]
    fn structure_and_xref() {
        let pdf = sample();
        assert!(pdf.starts_with(b"%PDF-1."));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let sx = pdf.windows(10).rposition(|w| w == b"startxref\n").unwrap();
        let xref: usize = std::str::from_utf8(&pdf[sx + 10..])
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let table = std::str::from_utf8(&pdf[xref..]).unwrap();
        assert!(table.starts_with("xref\n"));
        let size: usize = table
            .lines()
            .nth(1)
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        for (n, line) in table.lines().skip(2).take(size).enumerate() {
            assert_eq!(line.len() + 1, 20, "xref entries are 20 bytes");
            if n == 0 {
                continue;
            }
            let off: usize = line[..10].parse().unwrap();
            assert!(
                pdf[off..].starts_with(format!("{n} 0 obj").as_bytes()),
                "object {n}"
            );
        }
        assert!(contains(&pdf, "/Count 2"));
    }

    #[test]
    fn widths() {
        let a = text_width("Plan", 12.0, Weight::Regular);
        let b = text_width("Planning", 12.0, Weight::Regular);
        assert!(a > 0.0 && b > a);
        assert!(text_width("Planning", 24.0, Weight::Regular) > b * 1.9);
        assert!(text_width("Planning", 12.0, Weight::Bold) >= b * 0.98);
        assert_eq!(text_width("", 12.0, Weight::Regular), 0.0);
    }

    #[test]
    fn wrapping() {
        let s = "The quick brown fox jumps over the lazy dog and keeps running across the field";
        let lines = wrap(s, 10.0, Weight::Regular, 100.0);
        assert!(lines.len() > 2);
        assert!(lines
            .iter()
            .all(|l| text_width(l, 10.0, Weight::Regular) <= 100.0));
        assert_eq!(lines.join(" "), s);
        let long = wrap(
            "Supercalifragilisticexpialidocious",
            10.0,
            Weight::Bold,
            40.0,
        );
        assert!(long.len() > 1);
        assert!(long
            .iter()
            .all(|l| text_width(l, 10.0, Weight::Bold) <= 40.0));
        assert_eq!(long.concat(), "Supercalifragilisticexpialidocious");
        assert_eq!(
            wrap("a\n\nb", 10.0, Weight::Regular, 100.0),
            vec!["a", "", "b"]
        );
        assert!(wrap("  ", 10.0, Weight::Regular, 100.0).is_empty());
    }

    #[test]
    fn ellipsizing() {
        assert_eq!(ellipsize("Short", 10.0, Weight::Regular, 200.0), "Short");
        let e = ellipsize(
            "A rather long task name that will not fit",
            10.0,
            Weight::Regular,
            80.0,
        );
        assert!(e.ends_with('…'));
        assert!(text_width(&e, 10.0, Weight::Regular) <= 80.0);
    }

    #[test]
    fn turkish_text_maps_back_to_unicode() {
        let pdf = sample();
        let streams = inflate_all(&pdf);
        for c in ['Ç', 'ğ', 'ı', 'Ş', 'ü', 'İ', '€', '—'] {
            let code = format!("{:04X}>", c as u32);
            let g = font(Weight::Regular).face.glyph_index(c).unwrap().0;
            assert!(
                streams.contains(&format!("<{g:04X}> <{code}")),
                "{c} in ToUnicode"
            );
        }
        assert!(contains(&pdf, "/Producer (PlanDeck)"));
        assert!(contains(&pdf, "/Title <FEFF0044"));
    }

    #[test]
    fn unused_font_left_out() {
        let pdf = sample();
        assert!(contains(&pdf, "/BaseFont /Inter-Regular"));
        assert!(!contains(&pdf, "Inter-SemiBold"));
        let mut d = Doc::new(595.0, 842.0);
        d.current()
            .text(10.0, 20.0, 10.0, Weight::Bold, BLACK, "Bold");
        let pdf = d.finish();
        assert!(contains(&pdf, "/BaseFont /Inter-SemiBold"));
        assert!(!contains(&pdf, "Inter-Regular"));
    }

    #[test]
    fn empty_doc_has_a_page() {
        let pdf = Doc::new(595.0, 842.0).finish();
        assert!(contains(&pdf, "/Count 1"));
        assert!(!contains(&pdf, "/FontFile2"));
    }
}
