//! Colour themes (built-in and user defined).


#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        let v = match h.len() {
            6 => u32::from_str_radix(h, 16).ok()?,
            3 => {
                let n = u32::from_str_radix(h, 16).ok()?;
                ((n >> 8 & 0xf) * 17) << 16 | ((n >> 4 & 0xf) * 17) << 8 | ((n & 0xf) * 17)
            }
            _ => return None,
        };
        Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
    fn lin(c: u8) -> f32 {
        let c = c as f32 / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }
    pub fn luminance(self) -> f32 {
        0.2126 * Self::lin(self.0) + 0.7152 * Self::lin(self.1) + 0.0722 * Self::lin(self.2)
    }
    /// WCAG contrast ratio between two colours.
    pub fn contrast(self, other: Rgb) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }
    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8;
        Rgb(m(self.0, other.0), m(self.1, other.1), m(self.2, other.2))
    }
    /// Nudge `self` towards black or white until it reaches `min` contrast against `bg`.
    pub fn ensure_contrast(self, bg: Rgb, min: f32) -> Rgb {
        if min <= 1.0 || self.contrast(bg) >= min {
            return self;
        }
        let target = if bg.luminance() > 0.5 { Rgb(0, 0, 0) } else { Rgb(255, 255, 255) };
        let mut t = 0.0;
        while t < 1.0 {
            t += 0.05;
            let c = self.mix(target, t);
            if c.contrast(bg) >= min {
                return c;
            }
        }
        target
    }
}


#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection_bg: Rgb,
    pub selection_fg: Option<Rgb>,
    /// 16 ANSI colours: 8 normal then 8 bright.
    pub palette: Vec<Rgb>,
    /// Background image of a theme pack (absolute path once loaded); overrides the profile's.
    pub background_image: Option<String>,
    pub background_layout: Option<crate::BackgroundLayout>,
    pub background_opacity: Option<f32>,
    pub background_tint: Option<f32>,
    /// Colours of the status bar; `None` = derived from the background and foreground (as before 1.7).
    pub status_bar_foreground: Option<Rgb>,
    pub status_bar_background: Option<Rgb>,
}

impl termira_toml::FromToml for Rgb {
    fn from_toml(v: &termira_toml::Value) -> Result<Self, termira_toml::DecodeError> {
        let s = v.as_str().ok_or_else(|| termira_toml::DecodeError::expected("a `#rrggbb` string", v))?;
        Rgb::parse(s).ok_or_else(|| {
            termira_toml::DecodeError::new(format!("invalid colour `{s}` (use #rrggbb)")).with_suggestion("write it as \"#rrggbb\"")
        })
    }
}

impl termira_toml::ToToml for Rgb {
    fn to_toml(&self) -> termira_toml::Value {
        termira_toml::Value::String(self.hex())
    }
}

termira_toml::toml_struct!(Theme {
    foreground: Rgb, background: Rgb, cursor: Rgb, selection_bg: Rgb, selection_fg: Option<Rgb>, palette: Vec<Rgb>,
    background_image: Option<String>, background_layout: Option<crate::BackgroundLayout>, background_opacity: Option<f32>, background_tint: Option<f32>,
    status_bar_foreground: Option<Rgb>, status_bar_background: Option<Rgb>,
});

fn t(fg: &str, bg: &str, cur: &str, sel: &str, pal: [&str; 16]) -> Theme {
    let p = |s: &str| Rgb::parse(s).expect("builtin colour");
    Theme {
        foreground: p(fg),
        background: p(bg),
        cursor: p(cur),
        selection_bg: p(sel),
        selection_fg: None,
        palette: pal.iter().map(|c| p(c)).collect(),
        background_image: None,
        background_layout: None,
        background_opacity: None,
        background_tint: None,
        status_bar_foreground: None,
        status_bar_background: None,
    }
}

pub const BUILTIN: &[&str] = &[
    "default-dark", "default-light", "tango", "solarized-dark", "solarized-light", "dracula", "gruvbox-dark", "nord",
    "one-dark", "tokyo-night", "catppuccin-mocha", "catppuccin-latte", "high-contrast",
];

pub fn builtin(name: &str) -> Option<Theme> {
    Some(match name {
        "default-dark" => t("#d0d0d0", "#1b1d23", "#e0e0e0", "#3b4252", [
            "#1b1d23", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#abb2bf", "#5c6370", "#ff7b86",
            "#a9d98a", "#f0d08b", "#74bfff", "#d78cee", "#6ac8d4", "#ffffff",
        ]),
        "default-light" => t("#2b2b2b", "#fafafa", "#202020", "#c8d7ef", [
            "#2b2b2b", "#c0392b", "#2e7d32", "#9a6700", "#1f5fbf", "#8e44ad", "#00838f", "#d0d0d0", "#6b6b6b", "#e74c3c",
            "#388e3c", "#b88700", "#2f74d9", "#a35bc4", "#0097a7", "#ffffff",
        ]),
        "tango" => t("#d3d7cf", "#2e3436", "#d3d7cf", "#555753", [
            "#2e3436", "#cc0000", "#4e9a06", "#c4a000", "#3465a4", "#75507b", "#06989a", "#d3d7cf", "#555753", "#ef2929",
            "#8ae234", "#fce94f", "#729fcf", "#ad7fa8", "#34e2e2", "#eeeeec",
        ]),
        "solarized-dark" => t("#839496", "#002b36", "#93a1a1", "#073642", [
            "#073642", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198", "#eee8d5", "#002b36", "#cb4b16",
            "#586e75", "#657b83", "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
        ]),
        "solarized-light" => t("#657b83", "#fdf6e3", "#586e75", "#eee8d5", [
            "#073642", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198", "#eee8d5", "#002b36", "#cb4b16",
            "#586e75", "#657b83", "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
        ]),
        "dracula" => t("#f8f8f2", "#282a36", "#f8f8f2", "#44475a", [
            "#21222c", "#ff5555", "#50fa7b", "#f1fa8c", "#bd93f9", "#ff79c6", "#8be9fd", "#f8f8f2", "#6272a4", "#ff6e6e",
            "#69ff94", "#ffffa5", "#d6acff", "#ff92df", "#a4ffff", "#ffffff",
        ]),
        "gruvbox-dark" => t("#ebdbb2", "#282828", "#ebdbb2", "#504945", [
            "#282828", "#cc241d", "#98971a", "#d79921", "#458588", "#b16286", "#689d6a", "#a89984", "#928374", "#fb4934",
            "#b8bb26", "#fabd2f", "#83a598", "#d3869b", "#8ec07c", "#ebdbb2",
        ]),
        "nord" => t("#d8dee9", "#2e3440", "#d8dee9", "#434c5e", [
            "#3b4252", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#88c0d0", "#e5e9f0", "#4c566a", "#bf616a",
            "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#8fbcbb", "#eceff4",
        ]),
        "one-dark" => t("#abb2bf", "#282c34", "#528bff", "#3e4451", [
            "#282c34", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#abb2bf", "#5c6370", "#e06c75",
            "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#ffffff",
        ]),
        "tokyo-night" => t("#c0caf5", "#1a1b26", "#c0caf5", "#33467c", [
            "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6", "#414868", "#f7768e",
            "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
        ]),
        "catppuccin-mocha" => t("#cdd6f4", "#1e1e2e", "#f5e0dc", "#45475a", [
            "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5", "#bac2de", "#585b70", "#f38ba8",
            "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5", "#a6adc8",
        ]),
        "catppuccin-latte" => t("#4c4f69", "#eff1f5", "#dc8a78", "#ccd0da", [
            "#5c5f77", "#d20f39", "#40a02b", "#df8e1d", "#1e66f5", "#ea76cb", "#179299", "#acb0be", "#6c6f85", "#d20f39",
            "#40a02b", "#df8e1d", "#1e66f5", "#ea76cb", "#179299", "#bcc0cc",
        ]),
        "high-contrast" => t("#ffffff", "#000000", "#ffff00", "#0000aa", [
            "#000000", "#ff5555", "#55ff55", "#ffff55", "#6c9cff", "#ff77ff", "#55ffff", "#ffffff", "#7f7f7f", "#ff8080",
            "#80ff80", "#ffff80", "#9ab9ff", "#ff9fff", "#80ffff", "#ffffff",
        ]),
        _ => return None,
    })
}

impl Theme {
    /// Colour for ANSI index 0..=255 (16 palette + 6x6x6 cube + greyscale ramp).
    pub fn indexed(&self, i: u8) -> Rgb {
        match i {
            0..=15 => self.palette.get(i as usize).copied().unwrap_or(self.foreground),
            16..=231 => {
                let n = i - 16;
                let lv = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Rgb(lv(n / 36), lv(n / 6 % 6), lv(n % 6))
            }
            232..=255 => {
                let g = 8 + (i - 232) * 10;
                Rgb(g, g, g)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtins_complete() {
        for n in BUILTIN {
            let th = builtin(n).unwrap_or_else(|| panic!("{n}"));
            assert_eq!(th.palette.len(), 16, "{n}");
        }
    }

    #[test]
    fn colours() {
        assert_eq!(Rgb::parse("#fff"), Some(Rgb(255, 255, 255)));
        assert_eq!(Rgb::parse("1b1d23"), Some(Rgb(0x1b, 0x1d, 0x23)));
        assert_eq!(Rgb::parse("zzz"), None);
        assert!((Rgb(0, 0, 0).contrast(Rgb(255, 255, 255)) - 21.0).abs() < 0.01);
    }

    #[test]
    fn contrast_enforced() {
        let bg = Rgb(0x1b, 0x1d, 0x23);
        let dim = Rgb(0x30, 0x30, 0x40);
        let fixed = dim.ensure_contrast(bg, 4.5);
        assert!(fixed.contrast(bg) >= 4.5);
    }

    #[test]
    fn indexed_cube() {
        let th = builtin("default-dark").unwrap();
        assert_eq!(th.indexed(16), Rgb(0, 0, 0));
        assert_eq!(th.indexed(231), Rgb(255, 255, 255));
        assert_eq!(th.indexed(232), Rgb(8, 8, 8));
    }
}
