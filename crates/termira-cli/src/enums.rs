//! Enumerations of option values (equivalents of clap's `ValueEnum`).

use termira_args::ValueEnum;
use termira_ipc::BroadcastMode;
use termira_layout::{Direction, Orientation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitArg {
    /// Panes stacked top / bottom
    Horizontal,
    /// Panes side by side
    Vertical,
}

impl ValueEnum for SplitArg {
    fn variants() -> &'static [Self] {
        &[SplitArg::Horizontal, SplitArg::Vertical]
    }
    fn name(&self) -> &'static str {
        match self {
            SplitArg::Horizontal => "horizontal",
            SplitArg::Vertical => "vertical",
        }
    }
    fn help(&self) -> Option<&'static str> {
        Some(match self {
            SplitArg::Horizontal => "Panes stacked top / bottom",
            SplitArg::Vertical => "Panes side by side",
        })
    }
}

impl From<SplitArg> for Orientation {
    fn from(s: SplitArg) -> Self {
        match s {
            SplitArg::Horizontal => Orientation::Horizontal,
            SplitArg::Vertical => Orientation::Vertical,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastArg {
    All,
    Tab,
    Group,
    Off,
}

impl ValueEnum for BroadcastArg {
    fn variants() -> &'static [Self] {
        &[BroadcastArg::All, BroadcastArg::Tab, BroadcastArg::Group, BroadcastArg::Off]
    }
    fn name(&self) -> &'static str {
        match self {
            BroadcastArg::All => "all",
            BroadcastArg::Tab => "tab",
            BroadcastArg::Group => "group",
            BroadcastArg::Off => "off",
        }
    }
}

impl From<BroadcastArg> for BroadcastMode {
    fn from(b: BroadcastArg) -> Self {
        match b {
            BroadcastArg::All => BroadcastMode::All,
            BroadcastArg::Tab => BroadcastMode::Tab,
            BroadcastArg::Group => BroadcastMode::Group,
            BroadcastArg::Off => BroadcastMode::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellArg {
    Bash,
    Zsh,
    Fish,
}

impl ValueEnum for ShellArg {
    fn variants() -> &'static [Self] {
        &[ShellArg::Bash, ShellArg::Zsh, ShellArg::Fish]
    }
    fn name(&self) -> &'static str {
        match self {
            ShellArg::Bash => "bash",
            ShellArg::Zsh => "zsh",
            ShellArg::Fish => "fish",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorModeArg {
    Auto,
    Dark,
    Light,
}

impl ValueEnum for ColorModeArg {
    fn variants() -> &'static [Self] {
        &[ColorModeArg::Auto, ColorModeArg::Dark, ColorModeArg::Light]
    }
    fn name(&self) -> &'static str {
        match self {
            ColorModeArg::Auto => "auto",
            ColorModeArg::Dark => "dark",
            ColorModeArg::Light => "light",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirArg {
    Up,
    Down,
    Left,
    Right,
}

impl ValueEnum for DirArg {
    fn variants() -> &'static [Self] {
        &[DirArg::Up, DirArg::Down, DirArg::Left, DirArg::Right]
    }
    fn name(&self) -> &'static str {
        match self {
            DirArg::Up => "up",
            DirArg::Down => "down",
            DirArg::Left => "left",
            DirArg::Right => "right",
        }
    }
}

impl From<DirArg> for Direction {
    fn from(d: DirArg) -> Self {
        match d {
            DirArg::Up => Direction::Up,
            DirArg::Down => Direction::Down,
            DirArg::Left => Direction::Left,
            DirArg::Right => Direction::Right,
        }
    }
}
