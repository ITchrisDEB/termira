//! Extracts the PNG of an emoji from a color-bitmap font: `cargo run -p termira-font --example emoji_png -- font.ttf 👍 output.png`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 {
        eprintln!("usage: emoji_png FONT.ttf CHARACTER OUTPUT.png");
        std::process::exit(2);
    }
    let f = termira_font::Font::from_file(std::path::Path::new(&a[1]), 0).expect("font");
    let c = a[2].chars().next().expect("character");
    let gid = f.glyph_index(c).expect("no glyph");
    println!("color: {} ; glyph {gid}", f.has_color_bitmaps());
    let g = f.color_glyph(gid).expect("no bitmap");
    println!("ppem {} ; {}x{} ; bearing ({}, {}) ; advance {} ; PNG {} bytes", g.ppem, g.width, g.height, g.bearing_x, g.bearing_y, g.advance, g.png.len());
    std::fs::write(&a[3], g.png).expect("write");
}
