//! Rudimentary, engine-level keyboard-navigated text-mode GUI stub for Vudu Engine.
//!
//! Zero game-specific references and zero OS calls: callers feed `UiEvent`s and
//! present the resulting ARGB framebuffer via `vudu_platform::DisplayWindow`.

pub const GRID_COLS: usize = 80;
pub const GRID_ROWS: usize = 25;
pub const CELL_W: usize = 8;
pub const CELL_H: usize = 16;
pub const FB_WIDTH: usize = GRID_COLS * CELL_W; // 640
pub const FB_HEIGHT: usize = GRID_ROWS * CELL_H; // 400

// Classic DOS/textscreen-inspired ARGB palette
pub const COL_BG_DESKTOP: u32 = 0xFF10_2040;
pub const COL_BG_WINDOW: u32 = 0xFF1A_3B6E;
pub const COL_BG_SELECT: u32 = 0xFFAA_6600;
pub const COL_BG_HEADER: u32 = 0xFF0E_2448;
pub const COL_FG_TEXT: u32 = 0xFFEA_EEF5;
pub const COL_FG_DIM: u32 = 0xFF99_AABB;
pub const COL_FG_TITLE: u32 = 0xFFFF_DD55;
pub const COL_FG_SELECT: u32 = 0xFFFF_FFFF;
pub const COL_FG_BORDER: u32 = 0xFF77_AADD;

/// Engine-agnostic discrete UI navigation events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiEvent {
    Up,
    Down,
    Left,
    Right,
    Activate,
    Back,
    Backspace,
    Char(char),
}

/// Result returned by `UiWindow::handle_event`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    None,
    /// A `Button` item with the given `action_id` was activated.
    Triggered(usize),
    /// User pressed Back/Escape on the window (when not editing/capturing).
    Close,
    /// A `KeyBind` item is waiting for a raw key capture at `item_index`.
    CaptureKey(usize),
    /// An item's value changed (index of item).
    Changed(usize),
}

/// Interactive or static item inside a `UiWindow`.
#[derive(Debug, Clone)]
pub enum UiItem {
    Label(String),
    Separator,
    Button {
        label: String,
        action_id: usize,
    },
    Toggle {
        label: String,
        value: bool,
    },
    Stepper {
        label: String,
        value: i32,
        min: i32,
        max: i32,
        step: i32,
    },
    KeyBind {
        label: String,
        display_name: String,
        capturing: bool,
    },
    TextInput {
        label: String,
        value: String,
        max_len: usize,
        editing: bool,
    },
}

impl UiItem {
    pub fn is_selectable(&self) -> bool {
        !matches!(self, UiItem::Label(_) | UiItem::Separator)
    }
}

/// A single keyboard-navigated modal window.
#[derive(Debug, Clone)]
pub struct UiWindow {
    pub title: String,
    pub subtitle: String,
    pub items: Vec<UiItem>,
    pub selected: usize,
    pub scroll: usize,
}

impl UiWindow {
    pub fn new(title: impl Into<String>, items: Vec<UiItem>) -> Self {
        let selected = items.iter().position(|it| it.is_selectable()).unwrap_or(0);
        Self {
            title: title.into(),
            subtitle: String::new(),
            items,
            selected,
            scroll: 0,
        }
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    pub fn is_capturing_key(&self) -> Option<usize> {
        if let Some(UiItem::KeyBind { capturing: true, .. }) = self.items.get(self.selected) {
            Some(self.selected)
        } else {
            None
        }
    }

    pub fn is_editing_text(&self) -> bool {
        matches!(
            self.items.get(self.selected),
            Some(UiItem::TextInput { editing: true, .. })
        )
    }

    fn move_selection(&mut self, dir: isize) {
        let len = self.items.len();
        if len == 0 {
            return;
        }
        let mut idx = self.selected;
        for _ in 0..len {
            idx = ((idx as isize + dir).rem_euclid(len as isize)) as usize;
            if self.items[idx].is_selectable() {
                self.selected = idx;
                break;
            }
        }
    }

    pub fn handle_event(&mut self, ev: UiEvent) -> UiAction {
        // Handle active text input editing first.
        if let Some(UiItem::TextInput {
            value,
            max_len,
            editing,
            ..
        }) = self.items.get_mut(self.selected)
        {
            if *editing {
                match ev {
                    UiEvent::Activate | UiEvent::Back => {
                        *editing = false;
                        return UiAction::Changed(self.selected);
                    }
                    UiEvent::Backspace => {
                        value.pop();
                        return UiAction::Changed(self.selected);
                    }
                    UiEvent::Char(c) if c.is_ascii_graphic() || c == ' ' => {
                        if value.len() < *max_len {
                            value.push(c);
                            return UiAction::Changed(self.selected);
                        }
                    }
                    _ => {}
                }
                return UiAction::None;
            }
        }

        match ev {
            UiEvent::Up => {
                self.move_selection(-1);
                UiAction::None
            }
            UiEvent::Down => {
                self.move_selection(1);
                UiAction::None
            }
            UiEvent::Back => UiAction::Close,
            UiEvent::Left | UiEvent::Right => {
                let delta = if ev == UiEvent::Right { 1 } else { -1 };
                match self.items.get_mut(self.selected) {
                    Some(UiItem::Toggle { value, .. }) => {
                        *value = !*value;
                        UiAction::Changed(self.selected)
                    }
                    Some(UiItem::Stepper {
                        value,
                        min,
                        max,
                        step,
                        ..
                    }) => {
                        let next = (*value + delta * *step).clamp(*min, *max);
                        if next != *value {
                            *value = next;
                            UiAction::Changed(self.selected)
                        } else {
                            UiAction::None
                        }
                    }
                    _ => UiAction::None,
                }
            }
            UiEvent::Activate => match self.items.get_mut(self.selected) {
                Some(UiItem::Button { action_id, .. }) => UiAction::Triggered(*action_id),
                Some(UiItem::Toggle { value, .. }) => {
                    *value = !*value;
                    UiAction::Changed(self.selected)
                }
                Some(UiItem::KeyBind { capturing, .. }) => {
                    *capturing = true;
                    UiAction::CaptureKey(self.selected)
                }
                Some(UiItem::TextInput { editing, .. }) => {
                    *editing = true;
                    UiAction::None
                }
                _ => UiAction::None,
            },
            UiEvent::Backspace | UiEvent::Char(_) => UiAction::None,
        }
    }

    /// Render this window centered on an 80×25 `TextGrid`.
    pub fn draw(&mut self, grid: &mut TextGrid, app_banner: &str) {
        grid.clear(COL_FG_TEXT, COL_BG_DESKTOP);

        // Top banner bar
        grid.fill_rect(0, 0, GRID_COLS, 1, ' ', COL_FG_TITLE, COL_BG_HEADER);
        let bx = (GRID_COLS.saturating_sub(app_banner.len())) / 2;
        grid.put_str(bx, 0, app_banner, COL_FG_TITLE, COL_BG_HEADER);

        // Window box dimensions
        let win_w = 68usize;
        let max_visible = 15usize;
        let content_rows = self.items.len().min(max_visible).max(1);
        let extra_sub = if self.subtitle.is_empty() { 0 } else { 2 };
        let win_h = (content_rows + 4 + extra_sub).min(GRID_ROWS - 3);
        let win_x = (GRID_COLS - win_w) / 2;
        let win_y = (GRID_ROWS - win_h) / 2;

        // Keep selected row visible within scroll window
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + content_rows {
            self.scroll = self.selected + 1 - content_rows;
        }

        grid.fill_rect(win_x, win_y, win_w, win_h, ' ', COL_FG_TEXT, COL_BG_WINDOW);
        grid.draw_box(win_x, win_y, win_w, win_h, COL_FG_BORDER, COL_BG_WINDOW);

        // Title centered on top border
        let title_str = format!(" {} ", self.title);
        let tx = win_x + (win_w.saturating_sub(title_str.len())) / 2;
        grid.put_str(tx, win_y, &title_str, COL_FG_TITLE, COL_BG_WINDOW);

        let mut row_y = win_y + 2;
        if !self.subtitle.is_empty() {
            grid.put_str(win_x + 2, row_y, &self.subtitle, COL_FG_DIM, COL_BG_WINDOW);
            row_y += 2;
        }

        let inner_w = win_w - 4;
        for i in 0..content_rows {
            let idx = self.scroll + i;
            let Some(item) = self.items.get(idx) else {
                break;
            };
            let is_sel = idx == self.selected && item.is_selectable();
            let (fg, bg) = if is_sel {
                (COL_FG_SELECT, COL_BG_SELECT)
            } else {
                (COL_FG_TEXT, COL_BG_WINDOW)
            };

            let y = row_y + i;
            grid.fill_rect(win_x + 2, y, inner_w, 1, ' ', fg, bg);

            match item {
                UiItem::Label(text) => {
                    grid.put_str(win_x + 2, y, text, COL_FG_DIM, COL_BG_WINDOW);
                }
                UiItem::Separator => {
                    for x in (win_x + 2)..(win_x + 2 + inner_w) {
                        grid.set(x, y, '-', COL_FG_BORDER, COL_BG_WINDOW);
                    }
                }
                UiItem::Button { label, .. } => {
                    let prefix = if is_sel { "> " } else { "  " };
                    grid.put_str(win_x + 2, y, &format!("{}{}", prefix, label), fg, bg);
                }
                UiItem::Toggle { label, value } => {
                    let val_str = if *value { "[ ON  ]" } else { "[ OFF ]" };
                    grid.put_str(win_x + 2, y, label, fg, bg);
                    let vx = win_x + 2 + inner_w.saturating_sub(val_str.len());
                    grid.put_str(vx, y, val_str, fg, bg);
                }
                UiItem::Stepper { label, value, .. } => {
                    let val_str = format!("< {:>3} >", value);
                    grid.put_str(win_x + 2, y, label, fg, bg);
                    let vx = win_x + 2 + inner_w.saturating_sub(val_str.len());
                    grid.put_str(vx, y, &val_str, fg, bg);
                }
                UiItem::KeyBind {
                    label,
                    display_name,
                    capturing,
                } => {
                    let val_str = if *capturing {
                        "[ Press a key... ]".to_string()
                    } else {
                        format!("[ {} ]", display_name)
                    };
                    grid.put_str(win_x + 2, y, label, fg, bg);
                    let vx = win_x + 2 + inner_w.saturating_sub(val_str.len());
                    grid.put_str(vx, y, &val_str, fg, bg);
                }
                UiItem::TextInput {
                    label,
                    value,
                    editing,
                    ..
                } => {
                    let display_val = if *editing {
                        format!("{}_", value)
                    } else {
                        value.clone()
                    };
                    let max_val_w = inner_w.saturating_sub(label.len() + 3);
                    let shown: String = if display_val.len() > max_val_w {
                        display_val[display_val.len() - max_val_w..].to_string()
                    } else {
                        display_val
                    };
                    grid.put_str(win_x + 2, y, label, fg, bg);
                    let vx = win_x + 2 + inner_w.saturating_sub(shown.len());
                    grid.put_str(vx, y, &shown, fg, bg);
                }
            }
        }

        // Bottom hint bar
        let hint = if self.is_capturing_key().is_some() {
            "Press any key to bind, or Esc to cancel"
        } else if self.is_editing_text() {
            "Type text | Backspace: Delete | Enter/Esc: Done"
        } else {
            "Up/Down: Move | Left/Right: Adjust | Enter: Select | Esc: Back"
        };
        grid.fill_rect(0, GRID_ROWS - 1, GRID_COLS, 1, ' ', COL_FG_DIM, COL_BG_HEADER);
        let hx = (GRID_COLS.saturating_sub(hint.len())) / 2;
        grid.put_str(hx, GRID_ROWS - 1, hint, COL_FG_DIM, COL_BG_HEADER);
    }
}

#[derive(Debug, Clone, Copy)]
struct Cell {
    ch: char,
    fg: u32,
    bg: u32,
}

/// 80×25 text-cell screen buffer that rasterizes to a 640×400 ARGB framebuffer.
pub struct TextGrid {
    cells: Vec<Cell>,
}

impl TextGrid {
    pub fn new() -> Self {
        Self {
            cells: vec![
                Cell {
                    ch: ' ',
                    fg: COL_FG_TEXT,
                    bg: COL_BG_DESKTOP,
                };
                GRID_COLS * GRID_ROWS
            ],
        }
    }

    pub fn clear(&mut self, fg: u32, bg: u32) {
        for c in &mut self.cells {
            c.ch = ' ';
            c.fg = fg;
            c.bg = bg;
        }
    }

    pub fn set(&mut self, x: usize, y: usize, ch: char, fg: u32, bg: u32) {
        if x < GRID_COLS && y < GRID_ROWS {
            self.cells[y * GRID_COLS + x] = Cell { ch, fg, bg };
        }
    }

    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, ch: char, fg: u32, bg: u32) {
        for row in y..(y + h).min(GRID_ROWS) {
            for col in x..(x + w).min(GRID_COLS) {
                self.cells[row * GRID_COLS + col] = Cell { ch, fg, bg };
            }
        }
    }

    pub fn draw_box(&mut self, x: usize, y: usize, w: usize, h: usize, fg: u32, bg: u32) {
        if w < 2 || h < 2 {
            return;
        }
        self.set(x, y, '+', fg, bg);
        self.set(x + w - 1, y, '+', fg, bg);
        self.set(x, y + h - 1, '+', fg, bg);
        self.set(x + w - 1, y + h - 1, '+', fg, bg);
        for col in (x + 1)..(x + w - 1) {
            self.set(col, y, '-', fg, bg);
            self.set(col, y + h - 1, '-', fg, bg);
        }
        for row in (y + 1)..(y + h - 1) {
            self.set(x, row, '|', fg, bg);
            self.set(x + w - 1, row, '|', fg, bg);
        }
    }

    pub fn put_str(&mut self, x: usize, y: usize, s: &str, fg: u32, bg: u32) {
        if y >= GRID_ROWS {
            return;
        }
        for (i, ch) in s.chars().enumerate() {
            let cx = x + i;
            if cx >= GRID_COLS {
                break;
            }
            self.cells[y * GRID_COLS + cx] = Cell { ch, fg, bg };
        }
    }

    /// Rasterize the 80×25 grid into a `FB_WIDTH × FB_HEIGHT` (640×400) ARGB buffer.
    pub fn render_to_argb(&self, dst: &mut [u32]) {
        if dst.len() < FB_WIDTH * FB_HEIGHT {
            return;
        }
        for row in 0..GRID_ROWS {
            for col in 0..GRID_COLS {
                let cell = self.cells[row * GRID_COLS + col];
                let glyph = glyph_8x8(cell.ch);
                let base_x = col * CELL_W;
                let base_y = row * CELL_H;
                for gy in 0..8 {
                    let bits = glyph[gy];
                    for dup in 0..2 {
                        let py = base_y + gy * 2 + dup;
                        let line = &mut dst[py * FB_WIDTH + base_x..py * FB_WIDTH + base_x + 8];
                        for gx in 0..8 {
                            let on = (bits & (0x80 >> gx)) != 0;
                            line[gx] = if on { cell.fg } else { cell.bg };
                        }
                    }
                }
            }
        }
    }
}

impl Default for TextGrid {
    fn default() -> Self {
        Self::new()
    }
}

/// Compact 8×8 monochrome bitmap font for printable ASCII (0x20..=0x7E).
fn glyph_8x8(ch: char) -> [u8; 8] {
    match ch {
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        '!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00],
        '"' => [0x66, 0x66, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00],
        '#' => [0x24, 0x7E, 0x24, 0x24, 0x7E, 0x24, 0x00, 0x00],
        '$' => [0x18, 0x3E, 0x58, 0x3C, 0x1A, 0x7C, 0x18, 0x00],
        '%' => [0x62, 0x64, 0x08, 0x10, 0x26, 0x46, 0x00, 0x00],
        '&' => [0x30, 0x48, 0x30, 0x56, 0x4C, 0x36, 0x00, 0x00],
        '\'' => [0x18, 0x18, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00],
        '(' => [0x0C, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0C, 0x00],
        ')' => [0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x18, 0x30, 0x00],
        '*' => [0x00, 0x24, 0x18, 0x7E, 0x18, 0x24, 0x00, 0x00],
        '+' => [0x00, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x00, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x30],
        '-' => [0x00, 0x00, 0x00, 0x7E, 0x00, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00],
        '/' => [0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x00, 0x00],
        '0' => [0x3C, 0x66, 0x6E, 0x76, 0x66, 0x66, 0x3C, 0x00],
        '1' => [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00],
        '2' => [0x3C, 0x66, 0x06, 0x1C, 0x30, 0x60, 0x7E, 0x00],
        '3' => [0x3C, 0x66, 0x06, 0x1C, 0x06, 0x66, 0x3C, 0x00],
        '4' => [0x0C, 0x1C, 0x3C, 0x6C, 0x7E, 0x0C, 0x0C, 0x00],
        '5' => [0x7E, 0x60, 0x7C, 0x06, 0x06, 0x66, 0x3C, 0x00],
        '6' => [0x3C, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x3C, 0x00],
        '7' => [0x7E, 0x06, 0x0C, 0x18, 0x30, 0x30, 0x30, 0x00],
        '8' => [0x3C, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x3C, 0x00],
        '9' => [0x3C, 0x66, 0x66, 0x3E, 0x06, 0x0C, 0x38, 0x00],
        ':' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00],
        ';' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x30, 0x00],
        '<' => [0x06, 0x0C, 0x18, 0x30, 0x18, 0x0C, 0x06, 0x00],
        '=' => [0x00, 0x00, 0x7E, 0x00, 0x7E, 0x00, 0x00, 0x00],
        '>' => [0x60, 0x30, 0x18, 0x0C, 0x18, 0x30, 0x60, 0x00],
        '?' => [0x3C, 0x66, 0x06, 0x1C, 0x18, 0x00, 0x18, 0x00],
        '@' => [0x3C, 0x66, 0x6E, 0x6A, 0x6E, 0x60, 0x3C, 0x00],
        'A' => [0x18, 0x3C, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x00],
        'B' => [0x7C, 0x66, 0x66, 0x7C, 0x66, 0x66, 0x7C, 0x00],
        'C' => [0x3C, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00],
        'D' => [0x78, 0x6C, 0x66, 0x66, 0x66, 0x6C, 0x78, 0x00],
        'E' => [0x7E, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x7E, 0x00],
        'F' => [0x7E, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x60, 0x00],
        'G' => [0x3C, 0x66, 0x60, 0x6E, 0x66, 0x66, 0x3E, 0x00],
        'H' => [0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00],
        'I' => [0x3C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        'J' => [0x1E, 0x0C, 0x0C, 0x0C, 0x6C, 0x6C, 0x38, 0x00],
        'K' => [0x66, 0x6C, 0x78, 0x70, 0x78, 0x6C, 0x66, 0x00],
        'L' => [0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00],
        'M' => [0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x00],
        'N' => [0x66, 0x76, 0x7E, 0x7E, 0x6E, 0x66, 0x66, 0x00],
        'O' => [0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        'P' => [0x7C, 0x66, 0x66, 0x7C, 0x60, 0x60, 0x60, 0x00],
        'Q' => [0x3C, 0x66, 0x66, 0x66, 0x6A, 0x6C, 0x36, 0x00],
        'R' => [0x7C, 0x66, 0x66, 0x7C, 0x6C, 0x66, 0x66, 0x00],
        'S' => [0x3C, 0x66, 0x60, 0x3C, 0x06, 0x66, 0x3C, 0x00],
        'T' => [0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        'W' => [0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00],
        'X' => [0x66, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x66, 0x00],
        'Y' => [0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x18, 0x00],
        'Z' => [0x7E, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x7E, 0x00],
        '[' => [0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0x00],
        '\\' => [0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x00, 0x00],
        ']' => [0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0x00],
        '^' => [0x18, 0x3C, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7E, 0x00],
        '`' => [0x30, 0x18, 0x0C, 0x00, 0x00, 0x00, 0x00, 0x00],
        'a' => [0x00, 0x00, 0x3C, 0x06, 0x3E, 0x66, 0x3E, 0x00],
        'b' => [0x60, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x7C, 0x00],
        'c' => [0x00, 0x00, 0x3C, 0x60, 0x60, 0x66, 0x3C, 0x00],
        'd' => [0x06, 0x06, 0x3E, 0x66, 0x66, 0x66, 0x3E, 0x00],
        'e' => [0x00, 0x00, 0x3C, 0x66, 0x7E, 0x60, 0x3C, 0x00],
        'f' => [0x1C, 0x30, 0x7C, 0x30, 0x30, 0x30, 0x30, 0x00],
        'g' => [0x00, 0x00, 0x3E, 0x66, 0x66, 0x3E, 0x06, 0x3C],
        'h' => [0x60, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x00],
        'i' => [0x18, 0x00, 0x38, 0x18, 0x18, 0x18, 0x3C, 0x00],
        'j' => [0x0C, 0x00, 0x1C, 0x0C, 0x0C, 0x6C, 0x38, 0x00],
        'k' => [0x60, 0x60, 0x66, 0x6C, 0x78, 0x6C, 0x66, 0x00],
        'l' => [0x38, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        'm' => [0x00, 0x00, 0x66, 0x7F, 0x6B, 0x63, 0x63, 0x00],
        'n' => [0x00, 0x00, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x00],
        'o' => [0x00, 0x00, 0x3C, 0x66, 0x66, 0x66, 0x3C, 0x00],
        'p' => [0x00, 0x00, 0x7C, 0x66, 0x66, 0x7C, 0x60, 0x60],
        'q' => [0x00, 0x00, 0x3E, 0x66, 0x66, 0x3E, 0x06, 0x06],
        'r' => [0x00, 0x00, 0x7C, 0x66, 0x60, 0x60, 0x60, 0x00],
        's' => [0x00, 0x00, 0x3E, 0x60, 0x3C, 0x06, 0x7C, 0x00],
        't' => [0x30, 0x30, 0x7C, 0x30, 0x30, 0x36, 0x1C, 0x00],
        'u' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x3E, 0x00],
        'v' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        'w' => [0x00, 0x00, 0x63, 0x63, 0x6B, 0x7F, 0x36, 0x00],
        'x' => [0x00, 0x00, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x00],
        'y' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x3E, 0x06, 0x3C],
        'z' => [0x00, 0x00, 0x7E, 0x0C, 0x18, 0x30, 0x7E, 0x00],
        '{' => [0x0E, 0x18, 0x18, 0x70, 0x18, 0x18, 0x0E, 0x00],
        '|' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        '}' => [0x70, 0x18, 0x18, 0x0E, 0x18, 0x18, 0x70, 0x00],
        '~' => [0x32, 0x4C, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => [0x3C, 0x66, 0x06, 0x1C, 0x18, 0x00, 0x18, 0x00],
    }
}
