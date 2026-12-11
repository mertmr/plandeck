//! A small PDF writer for exported reports (text, rects, lines, milestone diamonds). Embeds Inter
//! as compressed Type0/CIDFontType2 (Identity-H + ToUnicode) and maps top-left points to PDF coords.

use std::{collections::BTreeMap, fmt::Write as _, io::Write as _, sync::OnceLock};
use ttf_parser::{Face, GlyphId};

/// Bundled Inter fonts: full on desktop, subsetted in `assets/fonts/web` on wasm32 (`pyftsubset`
/// with `--no-hinting --desubroutinize --layout-features='kern,liga,calt,tnum,case'`).
macro_rules! font {
    ($name:literal) => {{
        #[cfg(not(target_arch = "wasm32"))] let b: &[u8] = include_bytes!(concat!("../assets/fonts/", $name));
        #[cfg(target_arch = "wasm32")] let b: &[u8] = include_bytes!(concat!("../assets/fonts/web/", $name));
        b
    }};
}

/// The fonts behind `Weight::Regular` and `Weight::Bold`, plus interface weights.
pub const REGULAR_TTF: &[u8] = font!("Inter-Regular.ttf");
pub const BOLD_TTF: &[u8] = font!("Inter-SemiBold.ttf");
pub const MEDIUM_TTF: &[u8] = font!("Inter-Medium.ttf");
pub const DISPLAY_TTF: &[u8] = font!("InterDisplay-SemiBold.ttf");

/// Font weight (`Bold` uses Inter SemiBold).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weight { Regular, Bold }

/// An RGB colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Color(pub u8, pub u8, pub u8);
impl Color {
    fn ops(self, op: &str) -> String { format!("{} {} {} {op}", num(self.0 as f32 / 255.0), num(self.1 as f32 / 255.0), num(self.2 as f32 / 255.0)) }
}

struct Font { face: Face<'static>, data: &'static [u8], name: &'static str, upem: f32, stem_v: u32 }

fn font(w: Weight) -> &'static Font {
    static FONTS: OnceLock<[Font; 2]> = OnceLock::new();
    let load = |data: &'static [u8], name, stem_v| {
        let face = Face::parse(data, 0).expect("the bundled Inter font parses");
        Font { upem: face.units_per_em().max(1) as f32, face, data, name, stem_v }
    };
    &FONTS.get_or_init(|| [load(REGULAR_TTF, "Inter-Regular", 80), load(BOLD_TTF, "Inter-SemiBold", 120)])[w as usize]
}

impl Font {
    fn glyph(&self, c: char) -> GlyphId { self.face.glyph_index(c).or_else(|| self.face.glyph_index('?')).unwrap_or(GlyphId(0)) }
    fn advance(&self, g: GlyphId) -> f32 { self.face.glyph_hor_advance(g).unwrap_or(0) as f32 * 1000.0 / self.upem }
    fn scale(&self, v: i16) -> i32 { (v as f32 * 1000.0 / self.upem).round() as i32 }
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
    if s.trim().is_empty() { return out; }
    let fits = |t: &str| text_width(t, size, w) <= max_w;
    for para in s.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let joined = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if fits(&joined) { line = joined; continue; }
            if !line.is_empty() { out.push(std::mem::take(&mut line)); }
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
    if text_width(s, size, w) <= max_w { return s.to_string(); }
    s.char_indices().rev().map(|(i, _)| format!("{}…", s[..i].trim_end())).find(|c| text_width(c, size, w) <= max_w).unwrap_or_default()
}

/// A number as PDF wants it: at most two decimals, no trailing zeros.
fn num(v: f32) -> String {
    let s = format!("{:.2}", if v.is_finite() { v } else { 0.0 });
    match s.trim_end_matches('0').trim_end_matches('.') { "-0" => "0", s => s }.into()
}

/// One page: its drawing operators and the glyphs its text uses (for ToUnicode), per weight.
pub struct Page { height: f32, ops: String, used: [BTreeMap<u16, char>; 2] }

impl Page {
    fn pt(&self, x: f32, y: f32) -> String { format!("{} {}", num(x), num(self.height - y)) }

    /// Draws `s` with its left end at `x` and its baseline at `y_baseline`.
    pub fn text(&mut self, x: f32, y_baseline: f32, size: f32, w: Weight, c: Color, s: &str) {
        if s.is_empty() { return; }
        let (f, mut hex) = (font(w), String::with_capacity(s.len() * 4));
        for ch in s.chars() {
            let g = f.glyph(ch);
            let shown = if f.face.glyph_index(ch).is_some() { ch } else if g.0 == 0 { '\u{FFFD}' } else { '?' };
            self.used[w as usize].entry(g.0).or_insert(shown);
            let _ = write!(hex, "{:04X}", g.0);
        }
        let _ = writeln!(self.ops, "BT /F{} {} Tf {} {} Td <{hex}> Tj ET", w as usize + 1, num(size), c.ops("rg"), self.pt(x, y_baseline));
    }

    /// Fills the rectangle whose top-left corner is (`x`, `y`).
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Color) {
        let _ = writeln!(self.ops, "{} {} {} {} re f", fill.ops("rg"), self.pt(x, y + h), num(w), num(h));
    }

    /// Fills a rectangle with corners rounded by `r` (limited to half the shorter side).
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: Color) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        if r <= 0.0 { return self.rect(x, y, w, h, fill); }
        let (x0, y0, x1, y1, m) = (x, y, x + w, y + h, r * (1.0 - 0.552_284_8));
        let _ = write!(self.ops, "{} {} m ", fill.ops("rg"), self.pt(x0 + r, y1));
        for (cx, cy, ix, iy, ox, oy) in [(x1, y1, 1., 0., 0., -1.), (x1, y0, 0., -1., -1., 0.), (x0, y0, -1., 0., 0., 1.), (x0, y1, 0., 1., 1., 0.)] {
            let _ = write!(self.ops, "{} l {} {} {} c ", self.pt(cx - ix * r, cy - iy * r), self.pt(cx - ix * m, cy - iy * m), self.pt(cx + ox * m, cy + oy * m), self.pt(cx + ox * r, cy + oy * r));
        }
        self.ops.push_str("h f\n");
    }

    /// Strokes a straight line `width` points thick.
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, c: Color) {
        let _ = writeln!(self.ops, "{} w {} {} m {} l S", num(width), c.ops("RG"), self.pt(x1, y1), self.pt(x2, y2));
    }

    /// Fills a diamond (a milestone marker) centred on (`cx`, `cy`), `r` from centre to each tip.
    pub fn diamond(&mut self, cx: f32, cy: f32, r: f32, fill: Color) {
        let _ = writeln!(self.ops, "{} {} m {} l {} l {} l h f", fill.ops("rg"), self.pt(cx, cy - r), self.pt(cx + r, cy), self.pt(cx, cy + r), self.pt(cx - r, cy));
    }
}

/// A document of equally sized pages.
pub struct Doc { width: f32, height: f32, title: Option<String>, pages: Vec<Page> }

impl Doc {
    /// A document whose pages are `width` × `height` points (A4 is 595 × 842).
    pub fn new(width: f32, height: f32) -> Doc { Doc { width, height, title: None, pages: Vec::new() } }
    /// The title viewers show for the document.
    pub fn set_title(&mut self, title: &str) { self.title = Some(title.to_string()); }
    /// Starts a new page and returns it.
    pub fn page(&mut self) -> &mut Page {
        self.pages.push(Page { height: self.height, ops: String::new(), used: Default::default() });
        self.pages.last_mut().unwrap()
    }
    /// The last page, starting the first one if there is none yet.
    pub fn current(&mut self) -> &mut Page { if self.pages.is_empty() { self.page() } else { self.pages.last_mut().unwrap() } }
    /// The finished PDF file.
    pub fn finish(mut self) -> Vec<u8> {
        if self.pages.is_empty() { self.page(); }
        let mut used: [BTreeMap<u16, char>; 2] = Default::default();
        for p in &self.pages {
            for (all, mine) in used.iter_mut().zip(&p.used) {
                for (&g, &c) in mine { all.entry(g).or_insert(c); }
            }
        }
        // Objects: 1 catalog, 2 page tree, 3 info, then 5 per embedded font, then 2 per page.
        let (mut w, mut next, mut font_refs) = (Writer::default(), 4, String::new());
        for (i, (weight, glyphs)) in [Weight::Regular, Weight::Bold].into_iter().zip(&used).enumerate() {
            if glyphs.is_empty() { continue; }
            let _ = write!(font_refs, "/F{} {} 0 R ", i + 1, next);
            write_font(&mut w, next, font(weight), glyphs);
            next += 5;
        }
        let mut kids = String::new();
        for p in &self.pages {
            let (page_obj, content_obj) = (next, next + 1);
            next += 2;
            let _ = write!(kids, "{page_obj} 0 R ");
            w.obj(page_obj, format_args!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << {font_refs}>> >> /Contents {content_obj} 0 R >>", num(self.width), num(self.height)));
            w.stream(content_obj, "", p.ops.as_bytes());
        }
        w.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
        w.obj(2, format_args!("<< /Type /Pages /Kids [{kids}] /Count {} >>", self.pages.len()));
        let title = self.title.as_deref().map(|t| format!(" /Title {}", utf16_hex(t))).unwrap_or_default();
        w.obj(3, format_args!("<< /Producer (PlanDeck){title} >>"));
        w.finish(next)
    }
}

/// Writes the five objects of an embedded font at `n`: Type0, CIDFont, descriptor, font file, ToUnicode.
fn write_font(w: &mut Writer, n: usize, f: &Font, glyphs: &BTreeMap<u16, char>) {
    let face = &f.face;
    w.obj(n, format_args!("<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>", f.name, n + 1, n + 4));
    let (mut widths, mut prev) = (String::new(), None::<u16>);
    for &g in glyphs.keys() {
        let adv = f.advance(GlyphId(g)).round() as i32;
        let _ = match prev { Some(p) if p + 1 == g => write!(widths, " {adv}"), Some(_) => write!(widths, "] {g} [{adv}"), None => write!(widths, "{g} [{adv}") };
        prev = Some(g);
    }
    widths.push(']');
    w.obj(n + 1, format_args!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /CIDToGIDMap /Identity /W [{widths}] >>", f.name, n + 2));
    let (bb, cap) = (face.global_bounding_box(), face.capital_height().unwrap_or(face.ascender()));
    w.obj(n + 2, format_args!("<< /Type /FontDescriptor /FontName /{} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {} 0 R >>", f.name, f.scale(bb.x_min), f.scale(bb.y_min), f.scale(bb.x_max), f.scale(bb.y_max), num(face.italic_angle()), f.scale(face.ascender()), f.scale(face.descender()), f.scale(cap), f.stem_v, n + 3));
    w.stream(n + 3, format_args!("/Length1 {} ", f.data.len()), f.data);
    w.stream(n + 4, "", to_unicode(glyphs).as_bytes());
}

fn to_unicode(glyphs: &BTreeMap<u16, char>) -> String {
    let mut s = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let all: Vec<_> = glyphs.iter().collect();
    for chunk in all.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (&g, &c) in chunk {
            let _ = write!(s, "<{g:04X}> <");
            for u in c.encode_utf16(&mut [0; 2]) { let _ = write!(s, "{u:04X}"); }
            s.push_str(">\n");
        }
        s.push_str("endbfchar\n");
    }
    s + "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
}

fn utf16_hex(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() { let _ = write!(out, "{u:04X}"); }
    out + ">"
}

#[derive(Default)]
struct Writer { buf: Vec<u8>, offsets: BTreeMap<usize, usize> }

impl Writer {
    fn start(&mut self, n: usize) {
        if self.buf.is_empty() { self.buf.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n"); }
        self.offsets.insert(n, self.buf.len());
        let _ = writeln!(self.buf, "{n} 0 obj");
    }
    fn obj(&mut self, n: usize, body: impl std::fmt::Display) { self.start(n); let _ = writeln!(self.buf, "{body}\nendobj"); }
    fn stream(&mut self, n: usize, extra: impl std::fmt::Display, data: &[u8]) {
        let z = miniz_oxide::deflate::compress_to_vec_zlib(data, 9);
        self.start(n);
        let _ = write!(self.buf, "<< {extra}/Length {} /Filter /FlateDecode >>\nstream\n", z.len());
        self.buf.extend_from_slice(&z);
        self.buf.extend_from_slice(b"\nendstream\nendobj\n");
    }
    fn finish(mut self, size: usize) -> Vec<u8> {
        let xref = self.buf.len();
        let _ = write!(self.buf, "xref\n0 {size}\n0000000000 65535 f \n");
        for n in 1..size {
            let _ = match self.offsets.get(&n) {
                Some(off) => writeln!(self.buf, "{off:010} 00000 n "),
                None => self.buf.write_all(b"0000000000 65535 f \n"),
            };
        }
        let _ = write!(self.buf, "trailer\n<< /Size {size} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n");
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_and_xref() {
        let (black, mut d) = (Color(0, 0, 0), Doc::new(595.0, 842.0));
        d.set_title("Durum raporu — Q3");
        let p = d.page();
        p.text(40.0, 60.0, 14.0, Weight::Regular, black, "Çağrı Şükrü İğde ı € — 100");
        p.rect(40.0, 80.0, 100.0, 10.0, Color(200, 30, 30));
        p.round_rect(40.0, 100.0, 100.0, 20.0, 4.0, Color(30, 200, 30));
        p.line(40.0, 130.0, 300.0, 130.0, 0.5, black);
        p.diamond(50.0, 150.0, 6.0, Color(0, 0, 200));
        d.page().text(40.0, 60.0, 12.0, Weight::Regular, black, "Page two");
        let pdf = d.finish();
        assert!(pdf.starts_with(b"%PDF-1.") && pdf.ends_with(b"%%EOF\n"));
        let sx = pdf.windows(10).rposition(|w| w == b"startxref\n").unwrap();
        let xref: usize = std::str::from_utf8(&pdf[sx + 10..]).unwrap().lines().next().unwrap().parse().unwrap();
        let table = std::str::from_utf8(&pdf[xref..]).unwrap();
        assert!(table.starts_with("xref\n"));
        let size: usize = table.lines().nth(1).unwrap().split(' ').nth(1).unwrap().parse().unwrap();
        for (n, line) in table.lines().skip(2).take(size).enumerate() {
            assert_eq!(line.len() + 1, 20, "xref entries are 20 bytes");
            if n == 0 { continue; }
            let off: usize = line[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{n} 0 obj").as_bytes()), "object {n}");
        }
        assert!(pdf.windows(8).any(|w| w == b"/Count 2"));
    }
}
