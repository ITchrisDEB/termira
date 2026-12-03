//! Interface between `termira-gfx` and the terminal that hosts it.

/// Grid state at the moment a graphics command is executed.
///
/// Rows are **absolute**: a growing counter that does not change when the grid scrolls
/// (row 0 = the first row ever written). This is what anchors images to stable rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Screen columns.
    pub cols: u32,
    /// Rows of the visible screen.
    pub rows: u32,
    /// Width of a cell in pixels (0 if unknown).
    pub cell_w: u32,
    /// Height of a cell in pixels (0 if unknown).
    pub cell_h: u32,
    /// Cursor column (0 = first).
    pub cursor_col: u32,
    /// Absolute row of the cursor.
    pub cursor_row: i64,
    /// Absolute row of the first visible row.
    pub top_row: i64,
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry { cols: 80, rows: 24, cell_w: 10, cell_h: 20, cursor_col: 0, cursor_row: 0, top_row: 0 }
    }
}

impl Geometry {
    /// Safe pixel cell (never zero), for divisions.
    pub fn cell(&self) -> (u32, u32) {
        (self.cell_w.max(1), self.cell_h.max(1))
    }
}

/// What the terminal provides to `termira-gfx`.
pub trait GraphicsSink {
    /// Current geometry of the grid and the cursor.
    fn geometry(&self) -> Geometry;

    /// Sends a reply to the program (write on the PTY).
    fn reply(&mut self, bytes: &[u8]);

    /// Moves the cursor after an image that occupies `cols` × `rows` cells from the
    /// current position: move down `rows - 1` rows (scrolling if needed), then
    /// either advance `cols` columns (a single wrap at the right edge) if `newline` is
    /// false, or move to the next row in column 0 if `newline` is true (Sixel, iTerm2).
    fn advance_cursor(&mut self, cols: u32, rows: u32, newline: bool);

    /// An image or a placement changed: the rendering must be refreshed.
    fn changed(&mut self) {}
}

/// Test sink: records replies and cursor moves.
#[derive(Debug, Default)]
pub struct RecordingSink {
    pub geom: Geometry,
    pub replies: Vec<Vec<u8>>,
    pub advances: Vec<(u32, u32, bool)>,
    pub changes: usize,
}

impl RecordingSink {
    pub fn new(geom: Geometry) -> Self {
        RecordingSink { geom, ..Default::default() }
    }

    /// Last reply as text.
    pub fn last_reply(&self) -> String {
        self.replies.last().map(|r| String::from_utf8_lossy(r).into_owned()).unwrap_or_default()
    }
}

impl GraphicsSink for RecordingSink {
    fn geometry(&self) -> Geometry {
        self.geom
    }
    fn reply(&mut self, bytes: &[u8]) {
        self.replies.push(bytes.to_vec());
    }
    fn advance_cursor(&mut self, cols: u32, rows: u32, newline: bool) {
        self.advances.push((cols, rows, newline));
        // Reproduces a simple move for tests: rows then column.
        self.geom.cursor_row += rows.saturating_sub(1) as i64;
        if newline {
            self.geom.cursor_row += 1;
            self.geom.cursor_col = 0;
        } else {
            self.geom.cursor_col = (self.geom.cursor_col + cols).min(self.geom.cols.saturating_sub(1));
        }
    }
    fn changed(&mut self) {
        self.changes += 1;
    }
}
