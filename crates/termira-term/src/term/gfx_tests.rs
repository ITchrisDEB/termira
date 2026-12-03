// Code written for termira (MIT license): graphics sequences going through the real parser
// to the terminal (Kitty APC, Sixel DCS, OSC 1337), anchoring to lines, and the alternate screen.

use std::sync::{Arc, Mutex};

use termira_gfx::base64;
use termira_gfx::encode::encode_rgba;

use crate::event::{Event, EventListener};
use crate::grid::Dimensions;
use crate::term::{Config, Term};
use crate::vte::ansi::{Processor, StdSyncHandler};

struct Sz(usize, usize);
impl Dimensions for Sz {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

#[derive(Clone, Default)]
struct Rec(Arc<Mutex<Vec<String>>>);
impl EventListener for Rec {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(s) = event {
            self.0.lock().unwrap().push(s);
        }
    }
}

fn term() -> (Term<Rec>, Rec, Processor<StdSyncHandler>) {
    let rec = Rec::default();
    let mut t = Term::new(Config::default(), &Sz(40, 10), rec.clone());
    t.set_cell_pixel_size(10, 20);
    (t, rec, Processor::new())
}

fn png_b64(w: u32, h: u32) -> String {
    base64::encode(&encode_rgba(w, h, &vec![255; (w * h * 4) as usize]))
}

#[test]
fn kitty_transmission_affichage_reponse_et_curseur() {
    let (mut t, rec, mut p) = term();
    let seq = format!("\x1b_Ga=T,f=100,i=5,c=3,r=2;{}\x1b\\", png_b64(30, 40));
    p.advance(&mut t, seq.as_bytes());
    assert_eq!(rec.0.lock().unwrap().as_slice(), ["\x1b_Gi=5;OK\x1b\\"]);
    let items = t.graphics_items();
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].row, items[0].col, items[0].cols, items[0].rows), (0, 0, 3, 2));
    // the cursor moved down one line and advanced 3 columns
    assert_eq!((t.grid().cursor.point.line.0, t.grid().cursor.point.column.0), (1, 3));
    // the text that follows the APC displays normally
    p.advance(&mut t, b"\x1b_Gzzz\x1b\\ok");
    assert_eq!(t.grid().cursor.point.column.0, 5);
}

#[test]
fn les_images_suivent_les_lignes_au_defilement() {
    let (mut t, _rec, mut p) = term();
    let seq = format!("\x1b_Ga=T,f=100,i=1,C=1;{}\x1b\\", png_b64(10, 20));
    p.advance(&mut t, seq.as_bytes());
    for _ in 0..25 {
        p.advance(&mut t, b"\r\n");
    }
    // the image has left the screen but stays in the history: absolute line 0 unchanged
    assert_eq!(t.view_top_row(), 16);
    assert!(t.graphics_items().is_empty());
    t.scroll_display(crate::grid::Scroll::Top);
    let items = t.graphics_items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].row - t.view_top_row(), 0);
}

#[test]
fn sixel_par_dcs() {
    let (mut t, _rec, mut p) = term();
    p.advance(&mut t, b"\x1bPq#1;2;100;0;0#1~~~~\x1b\\");
    let items = t.graphics_items();
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].img_w, items[0].img_h), (4, 6));
    assert_eq!(t.grid().cursor.point.column.0, 0);
    assert_eq!(t.grid().cursor.point.line.0, 1, "the cursor moves under the image");
    // another DCS is not taken for Sixel
    p.advance(&mut t, b"\x1bP$qm\x1b\\");
    assert_eq!(t.graphics_items().len(), 1);
}

#[test]
fn osc_1337_fichier_en_ligne() {
    let (mut t, _rec, mut p) = term();
    let seq = format!("\x1b]1337;File=name=eC5wbmc=;inline=1;width=4;height=auto:{}\x07", png_b64(8, 8));
    p.advance(&mut t, seq.as_bytes());
    let items = t.graphics_items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].cols, 4);
    // without inline=1: nothing
    let seq = format!("\x1b]1337;File=name=eC5wbmc=:{}\x07", png_b64(8, 8));
    p.advance(&mut t, seq.as_bytes());
    assert_eq!(t.graphics_items().len(), 1);
}

#[test]
fn effacement_ecran_et_ecran_alternatif() {
    let (mut t, _rec, mut p) = term();
    let seq = format!("\x1b_Ga=T,f=100,i=1,C=1;{}\x1b\\", png_b64(10, 20));
    p.advance(&mut t, seq.as_bytes());
    p.advance(&mut t, b"\x1b[K\x1b[2K\x1b[J"); // text erasures: no effect on images
    assert_eq!(t.graphics_items().len(), 1);
    p.advance(&mut t, b"\x1b[?1049h");
    assert!(t.graphics_items().is_empty(), "alternate screen: no images");
    p.advance(&mut t, b"\x1b[?1049l");
    assert_eq!(t.graphics_items().len(), 1, "the primary screen gets its images back");
    p.advance(&mut t, b"\x1b[2J");
    assert!(t.graphics_items().is_empty());
}

#[test]
fn sequences_hostiles_sans_panique() {
    let (mut t, _rec, mut p) = term();
    p.advance(&mut t, b"\x1b_G\x1b\\\x1b_Gi=1,a=T,f=100;!!!!\x1b\\\x1b_G;;;;\x18ab\x1bPq\"\"\"#99999999999;;;;!99999999999~\x1b\\");
    p.advance(&mut t, b"\x1b]1337;File=\x07\x1b]1337;File=inline=1:@@@\x07\x1b]1337\x07");
    assert!(t.graphics().map_or(0, |g| g.core.store.total_bytes()) <= 320 << 20);
}

#[test]
fn unicode_placeholders_show_the_virtual_placement() {
    let (mut t, _rec, mut p) = term();
    let rgba = base64::encode(&vec![200u8; 20 * 40 * 4]);
    // virtual placement 2 x 2 cells of image 7 (20 x 40 px, aspect 1:2) in a 20 x 40 px area: exact fit
    p.advance(&mut t, format!("\x1b_Ga=T,U=1,i=7,f=32,s=20,v=40,c=2,r=2,q=2;{rgba}\x1b\\").as_bytes());
    assert!(t.graphics_items().is_empty(), "nothing to draw without placeholder");
    let (r0, r1, c0, c1) = ("\u{305}", "\u{30D}", "\u{305}", "\u{30D}");
    p.advance(&mut t, format!("\x1b[38;2;0;0;7m\u{10EEEE}{r0}{c0}\u{10EEEE}{r0}{c1}\x1b[0m\r\n\x1b[38;5;7m\u{10EEEE}{r1}{c0}\u{10EEEE}\x1b[0m").as_bytes());
    let items = t.graphics_items();
    let top = t.view_top_row();
    let got: Vec<(i64, i64, (u32, u32, u32, u32))> = items.iter().map(|i| (i.row - top, i.col, i.src)).collect();
    // 7 = 24-bit colour on the first row; palette index 7 on the second line (same image id)
    assert_eq!(got.len(), 4, "{got:?}");
    assert!(got.contains(&(0, 0, (0, 0, 10, 20))));
    assert!(got.contains(&(0, 1, (10, 0, 10, 20))));
    assert!(got.contains(&(1, 0, (0, 20, 10, 20))));
    // the 4th cell has no marks: it continues the line (column 1)
    assert!(got.contains(&(1, 1, (10, 20, 10, 20))));
    assert!(items.iter().all(|i| i.image_id == 7 && i.dst.0 > 0));
}
