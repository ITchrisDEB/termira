//! Rich clipboard copy: turns styled terminal cells into an HTML fragment (`<pre>` with inline-styled
//! `<span>`s). Pure functions only, so they are testable without a terminal or a clipboard.

use crate::term::cell::Flags;
use crate::vte::ansi::{Color, NamedColor};

/// One character cell (a wide character is a single cell here) with its attributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledCell {
    pub text: String,
    pub fg: Color,
    pub bg: Color,
    pub flags: Flags,
}

/// One copied line; `newline` is false when the line is soft-wrapped into the next one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StyledRow {
    pub cells: Vec<StyledCell>,
    pub newline: bool,
}

/// Escape text for an HTML text node (also safe inside double-quoted attributes).
pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Inline CSS for a cell, or `None` when it uses the default look. `resolve(colour, bold)` gives the
/// theme colour of a terminal colour.
fn style_of(cell: &StyledCell, resolve: &dyn Fn(Color, bool) -> [u8; 3]) -> Option<String> {
    let bold = cell.flags.contains(Flags::BOLD);
    let (mut fg, mut bg) = (cell.fg, cell.bg);
    if cell.flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
    }
    let inverse = cell.flags.contains(Flags::INVERSE);
    let mut css = String::new();
    if inverse || fg != Color::Named(NamedColor::Foreground) {
        css += &format!("color:{};", hex(resolve(fg, bold)));
    }
    if inverse || bg != Color::Named(NamedColor::Background) {
        css += &format!("background-color:{};", hex(resolve(bg, false)));
    }
    if bold {
        css += "font-weight:bold;";
    }
    if cell.flags.contains(Flags::ITALIC) {
        css += "font-style:italic;";
    }
    if cell.flags.contains(Flags::DIM) {
        css += "opacity:0.6;";
    }
    let mut deco = Vec::new();
    if cell.flags.intersects(Flags::ALL_UNDERLINES) {
        deco.push("underline");
    }
    if cell.flags.contains(Flags::STRIKEOUT) {
        deco.push("line-through");
    }
    if !deco.is_empty() {
        css += &format!("text-decoration:{};", deco.join(" "));
    }
    (!css.is_empty()).then_some(css)
}

/// Build the HTML fragment. `default_fg` / `default_bg` colour the `<pre>` itself so unstyled text keeps the
/// terminal look; every other colour goes through `resolve` (the active theme palette).
pub fn render(rows: &[StyledRow], default_fg: [u8; 3], default_bg: [u8; 3], resolve: &dyn Fn(Color, bool) -> [u8; 3]) -> String {
    let mut out = format!(
        "<pre style=\"font-family:monospace;white-space:pre;color:{};background-color:{};\">",
        hex(default_fg),
        hex(default_bg)
    );
    for (n, row) in rows.iter().enumerate() {
        let mut i = 0;
        while i < row.cells.len() {
            let style = style_of(&row.cells[i], resolve);
            let mut text = String::new();
            let mut j = i;
            while j < row.cells.len() && style_of(&row.cells[j], resolve) == style {
                text += &escape(&row.cells[j].text);
                j += 1;
            }
            match style {
                Some(css) => out += &format!("<span style=\"{css}\">{text}</span>"),
                None => out += &text,
            }
            i = j;
        }
        if row.newline && n + 1 < rows.len() {
            out.push('\n');
        }
    }
    out.push_str("</pre>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEF: [Color; 2] = [Color::Named(NamedColor::Foreground), Color::Named(NamedColor::Background)];

    fn cell(t: &str, fg: Color, bg: Color, flags: Flags) -> StyledCell {
        StyledCell { text: t.into(), fg, bg, flags }
    }
    fn plain(t: &str) -> StyledCell {
        cell(t, DEF[0], DEF[1], Flags::empty())
    }
    fn row(cells: Vec<StyledCell>, newline: bool) -> StyledRow {
        StyledRow { cells, newline }
    }
    /// Fake theme: index n -> [n, n, n]; foreground white, background black.
    fn pal(c: Color, _bold: bool) -> [u8; 3] {
        match c {
            Color::Spec(r) => [r.r, r.g, r.b],
            Color::Indexed(i) => [i; 3],
            Color::Named(NamedColor::Foreground) => [255; 3],
            Color::Named(NamedColor::Background) => [0; 3],
            Color::Named(n) => [n as u8; 3],
        }
    }
    const HEAD: &str = "<pre style=\"font-family:monospace;white-space:pre;color:#ffffff;background-color:#000000;\">";

    fn html(rows: &[StyledRow]) -> String {
        render(rows, [255; 3], [0; 3], &pal)
    }

    #[test]
    fn escapes_markup() {
        assert_eq!(escape("<a href=\"x\">&'</a>"), "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;");
        let h = html(&[row(vec![plain("<"), plain("&")], false)]);
        assert_eq!(h, format!("{HEAD}&lt;&amp;</pre>"));
    }

    #[test]
    fn plain_text_has_no_span_and_lines_join() {
        let h = html(&[row(vec![plain("a"), plain("b")], true), row(vec![plain("c")], true)]);
        assert_eq!(h, format!("{HEAD}ab\nc</pre>"));
    }

    #[test]
    fn soft_wrapped_line_has_no_newline() {
        let h = html(&[row(vec![plain("a")], false), row(vec![plain("b")], true)]);
        assert_eq!(h, format!("{HEAD}ab</pre>"));
    }

    #[test]
    fn colours_use_the_theme_palette_and_runs_merge() {
        let red = Color::Indexed(1);
        let h = html(&[row(vec![cell("x", red, DEF[1], Flags::empty()), cell("y", red, DEF[1], Flags::empty()), plain("z")], false)]);
        assert_eq!(h, format!("{HEAD}<span style=\"color:#010101;\">xy</span>z</pre>"));
        let rgb = Color::Spec(crate::vte::ansi::Rgb { r: 1, g: 2, b: 3 });
        let h = html(&[row(vec![cell("x", DEF[0], rgb, Flags::empty())], false)]);
        assert_eq!(h, format!("{HEAD}<span style=\"background-color:#010203;\">x</span></pre>"));
    }

    #[test]
    fn attributes() {
        let f = Flags::BOLD | Flags::ITALIC | Flags::UNDERLINE | Flags::STRIKEOUT;
        let h = html(&[row(vec![cell("x", DEF[0], DEF[1], f)], false)]);
        assert_eq!(
            h,
            format!("{HEAD}<span style=\"font-weight:bold;font-style:italic;text-decoration:underline line-through;\">x</span></pre>")
        );
    }

    #[test]
    fn inverse_swaps_colours() {
        let h = html(&[row(vec![cell("x", DEF[0], DEF[1], Flags::INVERSE)], false)]);
        assert_eq!(h, format!("{HEAD}<span style=\"color:#000000;background-color:#ffffff;\">x</span></pre>"));
    }

    #[test]
    fn wide_char_and_trailing_spaces_are_kept() {
        let h = html(&[row(vec![plain("漢"), plain(" "), plain(" ")], true), row(vec![plain("e\u{301}")], true)]);
        assert_eq!(h, format!("{HEAD}漢  \ne\u{301}</pre>"));
    }
}
