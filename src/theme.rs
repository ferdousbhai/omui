// SPDX-License-Identifier: MIT
//! The look: Omarchy's current theme turned into eleven semantic colours, applied as GTK CSS, and followed live. The
//! whole palette is there by name too ([`Colors`]), with a colour for text on the accent, and the corners follow
//! Hyprland's rounding ([`crate::Rounding`]).
//!
//! The approach, the token set and the Omarchy mapping follow Strata (github.com/lgse/strata, MIT, src/ui/theme*), so an
//! omui app sits beside it on an Omarchy desktop: the palette comes from `colors.toml` of the current theme, content
//! sits on the theme's darker background, JetBrains Mono is the interface font, sizes scale from a 13 px root with the
//! desktop's text size, and GTK's own theme is reset underneath so neither the desktop's GTK theme nor a user's
//! `gtk.css` can reshape the widgets. Without Omarchy, the dark palette with Omarchy's fallback yellow that the
//! Omarchy app template has.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    fmt::Write as _,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use gtk::{gdk, glib, prelude::*};

use crate::{
    tasks::Debounce,
    watch::{WatchSet, WatchSpec, deepest_existing_ancestor},
};

/// The colours every stylesheet rule is written against, each `#rrggbb`. In CSS they are `@om_bg`, `@om_surface`,
/// `@om_text`, `@om_accent`, `@om_danger`, `@om_success`, `@om_warning`, `@om_muted`, `@om_highlight`, `@om_border` and
/// `@om_dim_text`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    pub name: String,
    pub background: String,
    pub surface: String,
    pub text: String,
    pub accent: String,
    pub danger: String,
    pub success: String,
    pub warning: String,
    pub muted: String,
    pub highlight: String,
    pub border: String,
    pub dim_text: String,
    pub light: bool,
}

/// The palette of a desktop without Omarchy: a dark surface and Omarchy's fallback yellow, the colours the
/// Omarchy app template falls back to, so an omui app and a Qt one look alike there.
const FALLBACK: &str = r##"mode = "dark"
accent = "#ffd60a"
background = "#0e0e10"
foreground = "#e6e6e9"
selection = "#3a3a40"
muted = "#5c5c66"
red = "#f7768e"
green = "#9ece6a"
yellow = "#e0af68"
orange = "#ff9e64"
blue = "#7aa2f7"
magenta = "#bb9af7"
cyan = "#7dcfff""##;

impl Tokens {
    /// The palette of a desktop without Omarchy: dark, with Omarchy's fallback yellow for the accent.
    pub fn fallback() -> Tokens {
        Tokens::from_colors("fallback", FALLBACK).expect("the bundled palette parses")
    }

    /// The colour for text and icons drawn on the accent, `@om_accent_fg` in CSS: black or white, whichever reads
    /// there. A theme's accent is as often light as dark, so neither the background nor a fixed white will do.
    pub fn accent_foreground(&self) -> String {
        on_color(&self.accent).to_owned()
    }

    /// Strata's `tokens_from_quattro` in its default "darker" form: the keys of an Omarchy `colors.toml` to semantic
    /// colours. None when background, foreground or accent is missing or not a hex colour.
    ///
    /// Unlike Strata's, the colours that are drawn as text are kept readable across every tonal surface (`bg`,
    /// `panel`, `canvas`, `raised`, `elevated`): both light themes with pastel status colours and dark themes with
    /// lifted dialog/card surfaces keep WCAG AA contrast.
    pub fn from_colors(name: &str, colors_toml: &str) -> Option<Tokens> {
        Self::from_values(name, &parse_lines(colors_toml), false)
    }

    fn from_values(name: &str, values: &HashMap<&str, &str>, light_file: bool) -> Option<Tokens> {
        let get = |key: &str| values.get(key).copied().and_then(channels);
        let source_bg = get("background")?;
        let text = get("foreground")?;
        let accent = get("accent")?;
        let bg = get("dark_background").unwrap_or(source_bg);
        let bg_lum = luminance_rgb(bg);
        let light = mode(values).unwrap_or_else(|| light_file || luminance_rgb(source_bg) > 0.45);
        let plane_lums = tonal_planes(bg, text, light).map(luminance_rgb);
        // A theme without its own green or yellow gets a fixed hue pulled a quarter of the way to its text colour, so
        // the two sit in the palette instead of on top of it.
        let toned = |hue: [u8; 3]| blend_rgb(hue, text, 0.25);
        let status = |color: [u8; 3]| format_hex(readable_rgb(color, bg_lum, &plane_lums, text, STATUS_CONTRAST));
        let background = format_hex(bg);
        Some(Tokens {
            name: name.to_owned(),
            danger: status(get("red").or_else(|| get("color1")).unwrap_or([0xe5, 0x48, 0x4d])),
            success: status(
                get("green")
                    .or_else(|| get("color2"))
                    .unwrap_or_else(|| toned([0x46, 0xa7, 0x58])),
            ),
            warning: status(
                get("yellow")
                    .or_else(|| get("color3"))
                    .unwrap_or_else(|| toned([0xff, 0xb2, 0x24])),
            ),
            // Some themes set lighter_background equal to background, which would hide hover.
            muted: format_hex(
                get("lighter_background")
                    .filter(|l| *l != source_bg)
                    .unwrap_or_else(|| blend_rgb(source_bg, text, 0.10)),
            ),
            highlight: format_hex(get("selection").unwrap_or_else(|| blend_rgb(source_bg, accent, 0.25))),
            border: format_hex(get("muted").unwrap_or_else(|| blend_rgb(source_bg, text, 0.36))),
            dim_text: format_hex(readable_rgb(
                blend_rgb(source_bg, text, 0.62),
                bg_lum,
                &plane_lums,
                text,
                TEXT_CONTRAST,
            )),
            surface: background.clone(),
            background,
            text: format_hex(text),
            accent: format_hex(accent),
            light,
        })
    }
}

/// The four polarity-aware tonal surfaces (`panel`, `canvas`, `raised`, `elevated`) derived from `bg` and `text`.
/// Shared between [`Tokens::from_values`] (WCAG contrast checks) and [`Theme::apply`] (CSS emission).
fn tonal_planes(bg: [u8; 3], text: [u8; 3], light: bool) -> [[u8; 3]; 4] {
    if light {
        [
            blend_rgb(bg, text, 0.035),
            blend_rgb(bg, [0xff, 0xff, 0xff], 0.52),
            blend_rgb(bg, [0xff, 0xff, 0xff], 0.85),
            blend_rgb(bg, [0xff, 0xff, 0xff], 0.94),
        ]
    } else {
        [
            bg,
            blend_rgb(bg, text, 0.025),
            blend_rgb(bg, text, 0.055),
            blend_rgb(bg, text, 0.09),
        ]
    }
}

/// Whether the theme says it is light: its `mode`, or the `theme_type` older themes have. None when it says neither.
fn mode(values: &HashMap<&str, &str>) -> Option<bool> {
    ["mode", "theme_type"]
        .iter()
        .find_map(|key| match values.get(key).copied() {
            Some("light") => Some(true),
            Some("dark") => Some(false),
            _ => None,
        })
}

/// Black or white, whichever has the higher WCAG contrast ratio with `color` (always at least 4.58:1).
fn on_color(color: &str) -> &'static str {
    let lum = luminance(color);
    if contrast_lum(lum, 0.0) > contrast_lum(lum, 1.0) {
        "#000000"
    } else {
        "#ffffff"
    }
}

/// The names every theme answers to in [`Colors`], with the fallback palette's colour for each: Omarchy's own keys.
const STANDARD_COLORS: [(&str, &str); 12] = [
    ("accent", "#ffd60a"),
    ("background", "#0e0e10"),
    ("foreground", "#e6e6e9"),
    ("selection", "#3a3a40"),
    ("muted", "#5c5c66"),
    ("red", "#f7768e"),
    ("green", "#9ece6a"),
    ("yellow", "#e0af68"),
    ("orange", "#ff9e64"),
    ("blue", "#7aa2f7"),
    ("magenta", "#bb9af7"),
    ("cyan", "#7dcfff"),
];

/// Older and hand-made themes name some colours differently. Each key takes the first of its other names the theme
/// has, in the order `omarchy-theme-color` (Omarchy's own resolver) tries them.
const ALIASES: [&[&str]; 11] = [
    &["background", "bg", "color0"],
    &["foreground", "fg", "color7"],
    &["red", "color1"],
    &["green", "color2"],
    &["yellow", "color3"],
    &["blue", "color4"],
    &["magenta", "color5", "purple"],
    &["cyan", "color6"],
    &["muted", "color8", "dark_foreground"],
    &["selection", "selection_background", "color8", "background"],
    &["orange", "yellow"],
];

/// The theme's whole palette: every colour of its `colors.toml` by its key, each `#rrggbb`. [`Tokens`] are the
/// eleven a stylesheet is written against; this is for what they leave out, such as a chart's series or a terminal's
/// sixteen colours (`color0` to `color15`).
///
/// In CSS each is the named colour `@om_color_<key>`: `@om_color_blue`, `@om_color_selection`, `@om_color_color4`.
/// The standard names (`accent`, `background`, `foreground`, `selection`, `muted`, `red`, `green`, `yellow`,
/// `orange`, `blue`, `magenta`, `cyan`) are always there: a theme that lacks one answers with another of its names
/// for that colour (`color1` for `red`), and failing that with the fallback palette's. A stylesheet that names any other key
/// only works with the themes that have it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Colors {
    values: BTreeMap<String, String>,
}

impl Colors {
    /// The colours of an Omarchy `colors.toml`. A value that is not a hex colour (`mode`) is left out.
    pub fn parse(colors_toml: &str) -> Colors {
        Self::from_values(&parse_lines(colors_toml))
    }

    fn from_values(parsed: &HashMap<&str, &str>) -> Colors {
        let values = parsed
            .iter()
            .filter(|(key, _)| !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            .filter_map(|(key, value)| Some(((*key).to_owned(), canonical(value)?)))
            .collect();
        Colors { values }
    }

    /// The colour named `key` as `#rrggbb`: the theme's own, else for a standard name the theme's other name for it
    /// or the fallback palette's. None for a name that is neither the theme's nor standard.
    pub fn get(&self, key: &str) -> Option<&str> {
        if let Some(value) = self.values.get(key) {
            return Some(value);
        }
        let other = ALIASES
            .iter()
            .filter(|names| names[0] == key)
            .flat_map(|names| &names[1..])
            .find_map(|name| self.values.get(*name));
        other.map(String::as_str).or_else(|| standard_fallback(key))
    }

    /// Every colour by name, sorted: the theme's keys and the standard names.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        let mut names: Vec<&str> = self.values.keys().map(String::as_str).collect();
        names.extend(
            STANDARD_COLORS
                .iter()
                .map(|(name, _)| *name)
                .filter(|name| !self.values.contains_key(*name)),
        );
        names.sort_unstable();
        names.into_iter().filter_map(|name| Some((name, self.get(name)?)))
    }
}

/// The fallback palette's colour for a standard name.
fn standard_fallback(key: &str) -> Option<&'static str> {
    STANDARD_COLORS
        .iter()
        .find_map(|&(name, color)| (name == key).then_some(color))
}

/// The `key = value` lines of an Omarchy `colors.toml`, which is all that file holds: no tables, no escapes. Reading
/// them here spares every app a TOML parser. Themes write a colour quoted, bare, or with a comment after it, and all
/// three are read: `accent = "#7aa2f7"`, `accent = #7aa2f7`, `accent = '#7aa2f7' # blue`.
fn parse_lines(source: &str) -> HashMap<&str, &str> {
    source
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            let value = value.trim();
            if key.is_empty() || key.starts_with('#') {
                return None;
            }
            let value = match value.chars().next() {
                // A quoted value ends at its quote: colours start with `#`, so a comment cannot be cut off first.
                Some(quote @ ('"' | '\'')) => value[1..].split_once(quote)?.0,
                // A bare colour starts with the `#` that would otherwise start a comment, and ends at the first
                // space: what follows it is one.
                Some('#') => value.split_whitespace().next().filter(|colour| colour.len() > 1)?,
                _ => value.split('#').next().unwrap_or_default().trim_end(),
            };
            (!value.is_empty()).then_some((key, value))
        })
        .collect()
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa` (alpha dropped) as channels.
fn channels(color: &str) -> Option<[u8; 3]> {
    let hex = color.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        3 => {
            let digit = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok().map(|v| v * 17);
            Some([digit(0)?, digit(1)?, digit(2)?])
        }
        6 | 8 => Some([pair(0)?, pair(2)?, pair(4)?]),
        _ => None,
    }
}

fn format_hex([r, g, b]: [u8; 3]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = [
        b'#',
        HEX[(r >> 4) as usize],
        HEX[(r & 0xf) as usize],
        HEX[(g >> 4) as usize],
        HEX[(g & 0xf) as usize],
        HEX[(b >> 4) as usize],
        HEX[(b & 0xf) as usize],
    ];
    // SAFETY: `bytes` is pure ASCII hex.
    unsafe { std::str::from_utf8_unchecked(&bytes) }.to_owned()
}

fn canonical(value: &str) -> Option<String> {
    channels(value).map(format_hex)
}

fn blend_rgb(l: [u8; 3], r: [u8; 3], t: f64) -> [u8; 3] {
    let ch = |i: usize| (f64::from(l[i]) + (f64::from(r[i]) - f64::from(l[i])) * t).round() as u8;
    [ch(0), ch(1), ch(2)]
}

/// The colour `t` of the way from `a` to `b` (both hex), as `#rrggbb`. When either cannot be read, `b`.
pub fn blend(a: &str, b: &str, t: f64) -> String {
    let (Some(l), Some(r)) = (channels(a), channels(b)) else {
        return b.to_owned();
    };
    format_hex(blend_rgb(l, r, t))
}

fn luminance_rgb(c: [u8; 3]) -> f64 {
    let lin = c.map(|v| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    lin[0] * 0.2126 + lin[1] * 0.7152 + lin[2] * 0.0722
}

fn luminance(color: &str) -> f64 {
    luminance_rgb(channels(color).unwrap_or([0, 0, 0]))
}

/// WCAG's floor for body text, which secondary text is.
const TEXT_CONTRAST: f64 = 4.5;
/// WCAG's floor for large text and for graphics: a status colour is a word or two, an icon, or a border.
const STATUS_CONTRAST: f64 = 3.0;

fn contrast_lum(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The WCAG contrast ratio of two colours, 1 to 21.
#[cfg(test)]
fn contrast(a: &str, b: &str) -> f64 {
    contrast_lum(luminance(a), luminance(b))
}

fn readable_rgb(color: [u8; 3], bg_lum: f64, plane_lums: &[f64], text: [u8; 3], ratio: f64) -> [u8; 3] {
    const STEPS: u16 = 50;
    let text_lum = luminance_rgb(text);
    for step in 0..=STEPS {
        let candidate = if step == 0 {
            color
        } else {
            blend_rgb(color, text, f64::from(step) / f64::from(STEPS))
        };
        let lum = luminance_rgb(candidate);
        let ok_bg = contrast_lum(lum, bg_lum) >= ratio;
        let ok_planes = plane_lums
            .iter()
            .filter(|&&plane_lum| contrast_lum(text_lum, plane_lum) >= ratio)
            .all(|&plane_lum| contrast_lum(lum, plane_lum) >= ratio);
        if ok_bg && ok_planes {
            return candidate;
        }
    }
    text
}

/// `color`, moved toward `text` in 2% steps until it reads at `ratio` on `background`. A colour that already does is
/// returned as it is, and none ends up past `text`.
#[cfg(test)]
fn readable(color: &str, background: &str, text: &str, ratio: f64) -> String {
    let (Some(c), Some(bg), Some(t)) = (channels(color), channels(background), channels(text)) else {
        return text.to_owned();
    };
    format_hex(readable_rgb(c, luminance_rgb(bg), &[], t, ratio))
}

/// `$HOME`, read from the environment each time: glib caches its own answer.
fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(glib::home_dir)
}

/// Where Omarchy keeps its current theme: `theme.name` and the `theme` directory. Omarchy's scripts spell the path
/// `$HOME/.local/state/omarchy/current` whatever `XDG_STATE_HOME` says, so this does too.
pub fn omarchy_state_dir() -> PathBuf {
    home().join(".local/state/omarchy/current")
}

fn read_omarchy() -> Option<(Tokens, Colors)> {
    let state = omarchy_state_dir();
    let name = std::fs::read_to_string(state.join("theme.name")).unwrap_or_else(|_| "omarchy".into());
    let colors = std::fs::read_to_string(state.join("theme/colors.toml")).ok()?;
    let values = parse_lines(&colors);
    // A theme that does not say which it is in its colours says it with a file beside them, as Omarchy reads it.
    let light_file = state.join("theme/light.mode").exists();
    let tokens = Tokens::from_values(name.trim(), &values, light_file)?;
    Some((tokens, Colors::from_values(&values)))
}

/// The palette of a desktop without Omarchy, its tokens and its colours by name.
fn fallback() -> (Tokens, Colors) {
    let values = parse_lines(FALLBACK);
    (
        Tokens::from_values("fallback", &values, false).expect("the bundled palette parses"),
        Colors::from_values(&values),
    )
}

/// Strata waits 75 ms; a theme switch here is several renames and a rewrite of theme.name.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// Omarchy's palette, followed live. It needs a main loop but no display, so the reload path is tested without one.
struct Palette {
    tokens: RefCell<Tokens>,
    colors: RefCell<Colors>,
    watches: RefCell<WatchSet>,
    pending: Debounce,
    changed: Box<dyn Fn(&Tokens)>,
}

impl Palette {
    /// `changed` runs after a switch, and only when the tokens or the palette differ.
    fn follow(changed: impl Fn(&Tokens) + 'static) -> Rc<Self> {
        Self::follow_with_debounce(DEBOUNCE, changed)
    }

    fn follow_with_debounce(debounce: Duration, changed: impl Fn(&Tokens) + 'static) -> Rc<Self> {
        let (tokens, colors) = read_omarchy().unwrap_or_else(fallback);
        let palette = Rc::new(Self {
            tokens: RefCell::new(tokens),
            colors: RefCell::new(colors),
            watches: RefCell::default(),
            pending: Debounce::new(debounce),
            changed: Box::new(changed),
        });
        palette.watch();
        palette
    }

    fn reload(&self) {
        // Omarchy's state can be unreadable mid-switch: the palette stays until it can be read again. Only a desktop
        // with no Omarchy state at all gets the fallback.
        let Some((tokens, colors)) = read_omarchy().or_else(|| (!omarchy_state_dir().exists()).then(fallback)) else {
            return;
        };
        if tokens != *self.tokens.borrow() || colors != *self.colors.borrow() {
            self.tokens.replace(tokens.clone());
            self.colors.replace(colors);
            (self.changed)(&tokens);
        }
    }

    /// Omarchy replaces the theme directory by `mv` or symlink swap and rewrites `theme.name` on a switch.
    ///
    /// When the state directory exists, only it (filtered to `theme`/`theme.name`) and the resolved theme directory
    /// (filtered to `colors.toml`/`light.mode`) are watched; when the state directory is absent, only its deepest
    /// existing ancestor is watched, filtered to the next missing path component. Monitors are recreated only when a
    /// watched directory or symlink target actually changes.
    fn watch(self: &Rc<Self>) {
        let state = omarchy_state_dir();
        let specs = if state.is_dir() {
            let mut specs = vec![WatchSpec::new(
                state.clone(),
                [OsString::from("theme"), OsString::from("theme.name")],
            )];
            if let Ok(resolved) = std::fs::canonicalize(state.join("theme"))
                && resolved.is_dir()
            {
                let theme_names = [OsString::from("colors.toml"), OsString::from("light.mode")];
                if let Some(existing) = specs.iter_mut().find(|spec| spec.dir == resolved) {
                    existing.names.extend(theme_names);
                    existing.names.sort();
                    existing.names.dedup();
                } else {
                    specs.push(WatchSpec::new(resolved, theme_names));
                }
            }
            specs
        } else if let Some((ancestor, missing)) = deepest_existing_ancestor(&state) {
            vec![WatchSpec::new(ancestor, [missing])]
        } else {
            Vec::new()
        };
        let weak = Rc::downgrade(self);
        self.watches.borrow_mut().sync(specs, move || {
            if let Some(palette) = weak.upgrade() {
                palette.schedule();
            }
        });
    }

    fn schedule(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.pending.schedule(move || {
            if let Some(palette) = weak.upgrade() {
                palette.reload();
                palette.watch();
            }
        });
    }
}

// ------------------------------------------------------------------------------------------------ applying it to GTK --

/// Above GTK's user priority every property is unset and GTK's built-in theme restated, so `~/.config/gtk-4.0/gtk.css`
/// cannot decide any of them (Strata's layering). USER+6 is kept free for a user stylesheet of omui's own.
const RESET_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 1;
const BASE_PRIORITY: u32 = RESET_PRIORITY + 1;
const OMUI_PRIORITY: u32 = BASE_PRIORITY + 1;
/// Where the app's stylesheet sits, and any `gtk::CssProvider` the app adds later (a zoom, a font chosen in its
/// settings): above omui's own, and above the reset, which unsets every property of every node below this priority.
/// GTK's `STYLE_PROVIDER_PRIORITY_APPLICATION` is under the reset, so a provider added there does nothing.
pub const APP_PRIORITY: u32 = OMUI_PRIORITY + 1;
const TOKEN_PRIORITY: u32 = APP_PRIORITY + 1;
const OMUI_CSS: &str = include_str!("omui.css");
const ROOT_FONT_PX: f64 = 13.0;
/// An empty theme in omui's resources (data/omui.gresource.xml). GTK's own theme provider sits below the reset, so a
/// real theme there would only cost selector matching.
const EMPTY_GTK_THEME: &str = "OmEmpty";

thread_local! {
    static CURRENT: RefCell<Option<Rc<Theme>>> = const { RefCell::new(None) };
}

type Listener = Rc<dyn Fn(&Tokens)>;

/// The installed look of this process. [`crate::application`] installs it; the window reads it through [`Theme::get`].
pub struct Theme {
    display: gdk::Display,
    base: gtk::CssProvider,
    applied_light: Cell<Option<bool>>,
    applied_font: RefCell<String>,
    applied_css: RefCell<String>,
    tokens_css: gtk::CssProvider,
    palette: Rc<Palette>,
    rounding: Rc<crate::Rounding>,
    /// Each with the id its anchor's destroy handler removes it by.
    listeners: RefCell<BTreeMap<u64, Listener>>,
    next_listener: Cell<u64>,
}

impl Theme {
    /// Styles every window of `display`: the reset, GTK's built-in theme, omui's stylesheet, `app_css`, then the
    /// tokens, each above the one before. The reset is display-wide, so a process is either omui's or libadwaita's.
    /// One theme per process: a later call returns the first.
    ///
    /// `GTK_THEME` in the environment loads that theme whatever is pinned here. [`crate::application`] removes it; a
    /// caller that builds its own application removes it before GTK starts.
    pub fn install(display: &gdk::Display, app_css: &str) -> Rc<Theme> {
        if let Some(theme) = Theme::get() {
            return theme;
        }
        let (hyprctl, events) = crate::Rounding::session();
        Self::install_following(display, app_css, hyprctl, events)
    }

    /// [`Theme::install`] with the `hyprctl` to ask for the rounding and the event socket to hear of its changes
    /// on, in place of the session's own: for a test of an app's window, with a script and a socket of its own (or
    /// neither, for square corners whatever desktop the test is run on).
    pub fn install_following(
        display: &gdk::Display,
        app_css: &str,
        hyprctl: Option<PathBuf>,
        events: Option<PathBuf>,
    ) -> Rc<Theme> {
        if let Some(theme) = Theme::get() {
            return theme;
        }
        crate::icons::register();
        gtk::IconTheme::for_display(display).add_resource_path(crate::icons::RESOURCE_PATH);
        let theme = Rc::new_cyclic(|weak: &std::rc::Weak<Theme>| {
            let (palette, rounding) = (weak.clone(), weak.clone());
            Theme {
                display: display.clone(),
                base: gtk::CssProvider::new(),
                applied_light: Cell::new(None),
                applied_font: RefCell::new(String::new()),
                applied_css: RefCell::new(String::new()),
                tokens_css: gtk::CssProvider::new(),
                palette: Palette::follow(move |_| {
                    if let Some(theme) = palette.upgrade() {
                        theme.changed();
                    }
                }),
                // Hyprland answers after the first frame at the earliest: the window opens square, as most are, and
                // takes its rounding a moment later.
                rounding: crate::Rounding::follow(hyprctl, events, move |_| {
                    if let Some(theme) = rounding.upgrade() {
                        theme.changed();
                    }
                }),
                listeners: RefCell::new(BTreeMap::new()),
                next_listener: Cell::new(0),
            }
        });
        let fixed = |css: &str, priority: u32| {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(css);
            gtk::style_context_add_provider_for_display(display, &provider, priority);
        };
        fixed("* { all: unset; }", RESET_PRIORITY);
        gtk::style_context_add_provider_for_display(display, &theme.base, BASE_PRIORITY);
        fixed(OMUI_CSS, OMUI_PRIORITY);
        if !app_css.is_empty() {
            fixed(app_css, APP_PRIORITY);
        }
        gtk::style_context_add_provider_for_display(display, &theme.tokens_css, TOKEN_PRIORITY);
        let settings = gtk::Settings::for_display(display);
        // Values an application sets outrank the settings portal and settings.ini for the whole process. They are
        // set even when they already match, because only application values survive a later portal update.
        settings.set_gtk_theme_name(Some(EMPTY_GTK_THEME));
        set_enum(&settings, "gtk-interface-contrast", "no-preference");
        // Automatic rendering hints glyph outlines but not their metrics, which costs glyphs their top pixel row at
        // some sizes (GNOME/gtk#8395).
        set_enum(&settings, "gtk-font-rendering", "manual");
        let weak = Rc::downgrade(&theme);
        settings.connect_gtk_xft_dpi_notify(move |_| {
            // the desktop's text size changed
            if let Some(theme) = weak.upgrade() {
                theme.apply();
            }
        });
        theme.apply();
        let _ = CURRENT.try_with(|current| current.replace(Some(theme.clone())));
        theme
    }

    /// The installed theme, on the main thread. None once the thread is ending: a destroy handler that runs as the
    /// process ends, after the thread's state is gone, finds no theme rather than a panic.
    pub fn get() -> Option<Rc<Theme>> {
        CURRENT.try_with(|current| current.borrow().clone()).ok().flatten()
    }

    pub fn tokens(&self) -> Tokens {
        self.palette.tokens.borrow().clone()
    }

    /// The theme's whole palette, for the colours the tokens leave out.
    pub fn colors(&self) -> Colors {
        self.palette.colors.borrow().clone()
    }

    /// One colour of the palette by its key in `colors.toml` (`"blue"`, `"selection"`, `"color4"`), as `#rrggbb`:
    /// [`Colors::get`].
    pub fn color(&self, key: &str) -> Option<String> {
        self.palette.colors.borrow().get(key).map(str::to_owned)
    }

    /// The colour for what is drawn on the accent: [`Tokens::accent_foreground`].
    pub fn accent_foreground(&self) -> String {
        self.tokens().accent_foreground()
    }

    /// Hyprland's window rounding in pixels, which every corner in `omui.css` follows; 0 away from Hyprland. In CSS
    /// it is `var(--om-radius)`, with `var(--om-radius-small)` (4 at most) for small things inside a panel.
    pub fn radius(&self) -> i32 {
        self.rounding.radius()
    }

    /// The palette or the rounding changed: the stylesheet is written anew and the listeners told.
    fn changed(&self) {
        self.apply();
        let tokens = self.tokens();
        // Cloned out first: a listener may add or drop listeners.
        let listeners: Vec<_> = self.listeners.borrow().values().cloned().collect();
        for listener in listeners {
            listener(&tokens);
        }
    }

    /// Runs `f` after each theme switch that changes the tokens or the palette, and when Hyprland's rounding
    /// changes, for what CSS cannot reach (a web view, a Cairo
    /// drawing). The listener lives as long as `anchor`; `f` must not hold `anchor` strongly, or neither is freed.
    pub fn on_change<W: IsA<gtk::Widget>>(self: &Rc<Self>, anchor: &W, f: impl Fn(&Tokens) + 'static) {
        let id = self.next_listener.replace(self.next_listener.get() + 1);
        self.listeners.borrow_mut().insert(id, Rc::new(f));
        let weak = Rc::downgrade(self);
        anchor.connect_destroy(move |_| {
            // Dropped once the map is let go: what the listener held may be destroyed as it goes, and come back here.
            // As the process ends the theme may be going itself, with the map taken, and there is nothing to remove.
            let removed = weak.upgrade().and_then(|theme| {
                let mut listeners = theme.listeners.try_borrow_mut().ok()?;
                listeners.remove(&id)
            });
            drop(removed);
        });
    }

    /// The desktop's text size, as GTK reads it from the settings portal (gtk-xft-dpi, 96 dpi = 1.0).
    pub fn text_scale() -> f64 {
        gtk::Settings::default()
            .map(|s| s.gtk_xft_dpi())
            .filter(|dpi| *dpi > 0)
            .map(|dpi| (f64::from(dpi) / 1024.0 / 96.0).clamp(0.5, 3.0))
            .unwrap_or(1.0)
    }

    /// The size every `em` in the stylesheets resolves against.
    pub fn root_font_px() -> f64 {
        (ROOT_FONT_PX * Self::text_scale()).round()
    }

    fn apply(&self) {
        let t = self.tokens();
        let root = Self::root_font_px();
        let scheme = if t.light { "light" } else { "dark" };
        let polarity_changed = self.applied_light.replace(Some(t.light)) != Some(t.light);
        let settings = gtk::Settings::for_display(&self.display);
        // Reloading GTK's built-in stylesheet and color-scheme settings is only needed when light/dark polarity changes.
        if polarity_changed {
            // The built-in theme's variant follows the palette, not the desktop. Before GTK 4.20 the variants are two
            // files. Since then both names hold one sheet that chooses by media query, and a provider answers the query
            // from its own properties, which nothing sets for a provider an application made.
            set_enum(&self.base, "prefers-color-scheme", scheme);
            set_enum(&self.base, "prefers-contrast", "no-preference");
            self.base.load_from_string(if t.light {
                "@import url(\"resource:///org/gtk/libgtk/theme/Default/gtk.css\");"
            } else {
                "@import url(\"resource:///org/gtk/libgtk/theme/Default/gtk-dark.css\");"
            });
            // Whatever else asks GTK for the colour scheme gets the palette's too: the setting since GTK 4.20, the
            // dark-theme flag before.
            if settings.find_property("gtk-interface-color-scheme").is_some() {
                set_enum(&settings, "gtk-interface-color-scheme", scheme);
            } else {
                // By name: the typed setter is deprecated in the bindings of an app built for GTK 4.20, which takes
                // the branch above anyway.
                settings.set_property("gtk-application-prefer-dark-theme", !t.light);
            }
        }
        let font = format!("JetBrains Mono {root}px");
        if *self.applied_font.borrow() != font {
            settings.set_gtk_font_name(Some(&font));
            self.applied_font.replace(font);
        }
        let colors = [
            ("bg", &t.background),
            ("surface", &t.surface),
            ("text", &t.text),
            ("accent", &t.accent),
            ("danger", &t.danger),
            ("success", &t.success),
            ("warning", &t.warning),
            ("muted", &t.muted),
            ("highlight", &t.highlight),
            ("border", &t.border),
            ("dim_text", &t.dim_text),
        ];
        let mut css = String::with_capacity(1024);
        for (name, value) in colors {
            let _ = writeln!(css, "@define-color om_{name} {value};");
        }
        let _ = writeln!(css, "@define-color om_accent_fg {};", on_color(&t.accent));
        // Polarity-aware tonal planes: quiet chrome rail, airy content canvas, tactile raised cards, floating dialogs,
        // and an adaptive shadow colour, all derived from the theme's own ground and ink.
        let bg_rgb = channels(&t.background).unwrap_or([0x0e, 0x0e, 0x10]);
        let text_rgb = channels(&t.text).unwrap_or([0xe6, 0xe6, 0xe9]);
        let [panel, canvas, raised, elevated] = tonal_planes(bg_rgb, text_rgb, t.light).map(format_hex);
        let shadow = if t.light {
            "rgba(0, 0, 0, 0.14)"
        } else {
            "rgba(0, 0, 0, 0.50)"
        };
        for (name, value) in [
            ("panel", panel.as_str()),
            ("canvas", canvas.as_str()),
            ("raised", raised.as_str()),
            ("elevated", elevated.as_str()),
            ("shadow", shadow),
        ] {
            let _ = writeln!(css, "@define-color om_{name} {value};");
        }
        for (name, value) in self.palette.colors.borrow().iter() {
            let _ = writeln!(css, "@define-color om_color_{name} {value};");
        }
        write_radius_css(&mut css, self.radius());
        let _ = writeln!(
            css,
            "window, popover, popover.background, tooltip {{ font-size: {root}px; }}"
        );
        if *self.applied_css.borrow() != css {
            self.tokens_css.load_from_string(&css);
            self.applied_css.replace(css);
        }
    }
}

/// The corners, as CSS variables every node inherits from the top of its tree: a window, a popover's own, a
/// tooltip's. Worked out here rather than with `calc()` in the stylesheet, where a radius less a border's width
/// would go below nothing on a square desktop.
fn write_radius_css(out: &mut String, radius: i32) {
    let radius = radius.max(0);
    let _ = writeln!(
        out,
        ":root {{ --om-radius: {radius}px; --om-radius-inner: {}px; --om-radius-small: {}px; --om-radius-tiny: {}px; }}",
        (radius - 1).max(0),
        radius.min(4),
        radius.min(2),
    );
}

#[cfg(test)]
fn radius_css(radius: i32) -> String {
    let mut out = String::new();
    write_radius_css(&mut out, radius);
    out
}

/// Sets an enum property by its nick, skipping properties this GTK lacks (Strata's helper).
fn set_enum(object: &impl IsA<glib::Object>, property: &str, nick: &str) {
    let Some(spec) = object.find_property(property) else {
        return;
    };
    if let Some(value) = glib::EnumClass::with_type(spec.value_type()).and_then(|class| class.to_value_by_nick(nick)) {
        object.set_property(property, value);
    }
}

#[cfg(test)]
mod tests {
    use gtk::gio;

    use super::*;

    #[test]
    fn content_sits_on_the_dark_background() {
        let tokyo_night = "mode = \"dark\"\naccent = \"#7aa2f7\"\nselection = \"#292e42\"\nmuted = \"#414868\"\n\
                           background = \"#1a1b26\"\ndark_background = \"#13141c\"\n\
                           lighter_background = \"#24283b\"\nforeground = \"#a9b1d6\"\nred = \"#f7768e\"\n\
                           green = \"#9ece6a\"\nyellow = \"#e0af68\"";
        let t = Tokens::from_colors("tokyo-night", tokyo_night).unwrap();
        assert_eq!((t.background.as_str(), t.surface.as_str()), ("#13141c", "#13141c"));
        assert_eq!(
            (t.text.as_str(), t.accent.as_str(), t.border.as_str()),
            ("#a9b1d6", "#7aa2f7", "#414868")
        );
        assert_eq!((t.muted.as_str(), t.highlight.as_str()), ("#24283b", "#292e42"));
        assert_eq!(
            (t.danger.as_str(), t.success.as_str(), t.warning.as_str()),
            ("#f7768e", "#9ece6a", "#e0af68")
        );
        assert_eq!(t.name, "tokyo-night");
        assert!(!t.light);
    }

    #[test]
    fn colours_drawn_as_text_are_raised_until_they_read() {
        // Catppuccin Latte: a soft foreground, pastel status colours, and a background darker than the theme's own.
        let latte = "mode = \"light\"\nbackground = \"#eff1f5\"\ndark_background = \"#e3e4e8\"\n\
                     foreground = \"#4c4f69\"\naccent = \"#1e66f5\"\nred = \"#d20f39\"\ngreen = \"#40a02b\"\n\
                     yellow = \"#df8e1d\"";
        let t = Tokens::from_colors("catppuccin-latte", latte).unwrap();
        assert!(contrast(&blend("#eff1f5", "#4c4f69", 0.62), &t.background) < 3.0);
        assert!(contrast(&t.dim_text, &t.background) >= TEXT_CONTRAST, "{}", t.dim_text);
        assert!(contrast(&t.dim_text, &t.background) < contrast(&t.text, &t.background));
        assert_eq!(t.danger, "#d20f39", "a colour that reads is the theme's own");
        for status in [&t.success, &t.warning] {
            assert!(contrast(status, &t.background) >= STATUS_CONTRAST, "{status}");
        }
        // A foreground that cannot reach the ratio itself is as far as a colour goes.
        assert_eq!(readable("#999999", "#888888", "#777777", TEXT_CONTRAST), "#777777");
    }

    #[test]
    fn missing_keys_are_derived() {
        let t = Tokens::from_colors(
            "x",
            "background = \"#ffffff\"\nforeground = \"#000000\"\naccent = \"#0000ff\"",
        )
        .unwrap();
        assert!(t.light, "a light background with no mode reads as light");
        assert_eq!((t.background.as_str(), t.surface.as_str()), ("#ffffff", "#ffffff"));
        assert_eq!(t.muted, "#e6e6e6");
        assert_eq!(t.highlight, "#bfbfff");
        assert_eq!(t.border, "#a3a3a3");
        assert_eq!(t.dim_text, "#616161");
        assert_eq!(t.danger, "#e5484d");
        assert_eq!(
            (t.success.as_str(), t.warning.as_str()),
            (blend("#46a758", "#000000", 0.25).as_str(), "#bb831a")
        );
    }

    #[test]
    fn ansi_colours_stand_in_and_mode_outranks_luminance() {
        let source = "mode = \"dark\"\nbackground = \"#fff\"\nforeground = \"#000\"\naccent = \"#00f\"\n\
                      color1 = \"#aa0000\"\ncolor2 = \"#008800\"\ncolor3 = \"#777700\"\nlighter_background = \"#ffffff\"";
        let t = Tokens::from_colors("x", source).unwrap();
        assert!(!t.light);
        assert_eq!(
            (t.danger.as_str(), t.success.as_str(), t.warning.as_str()),
            ("#aa0000", "#008800", "#777700")
        );
        assert_eq!(
            t.muted, "#e6e6e6",
            "a lighter_background equal to the background is ignored"
        );
    }

    #[test]
    fn contrast_holds_across_all_tonal_surfaces_in_dark_and_light_palettes() {
        let palettes = [
            ("fallback", FALLBACK),
            (
                "tokyo-night",
                "mode = \"dark\"\nbackground = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n\
                 red = \"#f7768e\"\ngreen = \"#9ece6a\"\nyellow = \"#e0af68\"",
            ),
            (
                "everforest",
                "mode = \"dark\"\nbackground = \"#2d353b\"\nforeground = \"#d3c6aa\"\naccent = \"#a7c080\"\n\
                 red = \"#e67e80\"\ngreen = \"#a7c080\"\nyellow = \"#dbbc7f\"",
            ),
            (
                "matte-black",
                "mode = \"dark\"\nbackground = \"#121212\"\nforeground = \"#bebebe\"\naccent = \"#e68e0d\"\n\
                 red = \"#d35f5f\"\ngreen = \"#ffc107\"\nyellow = \"#b91c1c\"",
            ),
            (
                "catppuccin-latte",
                "mode = \"light\"\nbackground = \"#eff1f5\"\ndark_background = \"#e3e4e8\"\n\
                 foreground = \"#4c4f69\"\naccent = \"#1e66f5\"\nred = \"#d20f39\"\ngreen = \"#40a02b\"\n\
                 yellow = \"#df8e1d\"",
            ),
            (
                "flexoki-light",
                "mode = \"light\"\nbackground = \"#fffcf0\"\ndark_background = \"#f2f0e5\"\n\
                 foreground = \"#100f0f\"\naccent = \"#205ea6\"\nred = \"#af3029\"\ngreen = \"#66800b\"\n\
                 yellow = \"#ad8301\"",
            ),
        ];
        for (name, source) in palettes {
            let t = Tokens::from_colors(name, source).unwrap();
            let bg = channels(&t.background).unwrap();
            let fg = channels(&t.text).unwrap();
            let planes = tonal_planes(bg, fg, t.light);
            for (surface_name, surface_rgb) in [
                ("bg", bg),
                ("panel", planes[0]),
                ("canvas", planes[1]),
                ("raised", planes[2]),
                ("elevated", planes[3]),
            ] {
                let surface = format_hex(surface_rgb);
                assert!(
                    contrast(&t.dim_text, &surface) >= TEXT_CONTRAST,
                    "{name}: dim_text {} on {surface_name} {surface} = {:.2}",
                    t.dim_text,
                    contrast(&t.dim_text, &surface)
                );
                for (label, status) in [("danger", &t.danger), ("success", &t.success), ("warning", &t.warning)] {
                    assert!(
                        contrast(status, &surface) >= STATUS_CONTRAST,
                        "{name}: {label} {status} on {surface_name} {surface} = {:.2}",
                        contrast(status, &surface)
                    );
                }
            }
            assert!(
                contrast(&t.accent_foreground(), &t.accent) >= TEXT_CONTRAST,
                "{name}: accent_foreground {} on accent {}",
                t.accent_foreground(),
                t.accent
            );
        }
    }

    #[test]
    fn a_palette_without_its_required_colours_is_refused() {
        assert!(
            Tokens::from_colors(
                "x",
                "background = \"nonsense\"\nforeground = \"#000\"\naccent = \"#00f\""
            )
            .is_none()
        );
        assert!(Tokens::from_colors("x", "background = \"#000\"\nforeground = \"#fff\"").is_none());
        assert!(Tokens::from_colors("x", "").is_none());
    }

    #[test]
    fn blend_mixes_channels_and_falls_back_to_the_second_colour() {
        assert_eq!(blend("#000000", "#ffffff", 0.5), "#808080");
        assert_eq!(blend("#102030", "#fff", 0.0), "#102030");
        assert_eq!(blend("#102030", "#fff", 1.0), "#ffffff");
        assert_eq!(blend("#ff000080", "#0000ff", 0.5), "#800080");
        assert_eq!(blend("red", "#0000ff", 0.5), "#0000ff");
    }

    #[test]
    fn a_colour_is_read_quoted_bare_or_with_a_comment() {
        let source = "# a comment\n\naccent = #7aa2f7\nbackground = #1a1b26 # night\nforeground = \"#a9b1d6\" # text\n\
                      red = '#f7768e'   # quoted the other way\ngreen = #00ff00#no space\nblue=#7AA2F7\n\
                      mode = light # bare word\nempty = # nothing\nbroken\n= \"#000\"\nopen = \"#123\n";
        let values = parse_lines(source);
        assert_eq!(values.get("accent"), Some(&"#7aa2f7"), "a bare colour is not a comment");
        assert_eq!(values.get("background"), Some(&"#1a1b26"));
        assert_eq!(values.get("foreground"), Some(&"#a9b1d6"));
        assert_eq!(values.get("red"), Some(&"#f7768e"));
        assert_eq!(values.get("blue"), Some(&"#7AA2F7"));
        assert_eq!(values.get("mode"), Some(&"light"));
        // A `#` with no colour after it, or a line without a key, value, or closing quote, is skipped.
        assert_eq!(values.get("empty"), None);
        assert_eq!(values.get("open"), None);
        assert_eq!(values.len(), 7);
        let tokens = Tokens::from_colors("bare", source).expect("bare colours make a palette");
        assert_eq!(
            (tokens.accent.as_str(), tokens.text.as_str(), tokens.danger.as_str()),
            ("#7aa2f7", "#a9b1d6", "#f7768e")
        );
        assert!(tokens.light, "the mode is read bare too");
        // What is not a colour is not one, however it is written.
        assert_eq!(
            Colors::parse(source).get("green"),
            Some("#9ece6a"),
            "the fallback palette's, for a value that is none"
        );
    }

    #[test]
    fn the_whole_palette_is_there_by_name() {
        let colors = Colors::parse(
            "mode = \"dark\"\naccent = \"#112233\"\nbg = #fafafa # paper\nforeground = '#202020'\n\
             color1 = \"#aa0000\"\ncolor4 = #0000AA\ncolor8 = #808080\nteal = #0aa\nbad-key = #123456\n",
        );
        assert_eq!(colors.get("accent"), Some("#112233"));
        assert_eq!(colors.get("teal"), Some("#00aaaa"), "a key of the theme's own, in full");
        assert_eq!(colors.get("color4"), Some("#0000aa"));
        // A standard name the theme lacks is its other name for the colour, in Omarchy's order.
        assert_eq!(colors.get("background"), Some("#fafafa"));
        assert_eq!(colors.get("red"), Some("#aa0000"));
        assert_eq!(colors.get("blue"), Some("#0000aa"));
        assert_eq!(colors.get("muted"), Some("#808080"));
        assert_eq!(colors.get("selection"), Some("#808080"));
        // With no other name either, the fallback palette's; a name that is neither the theme's nor standard is no colour.
        assert_eq!(colors.get("cyan"), Some("#7dcfff"));
        assert_eq!(colors.get("green"), Some("#9ece6a"));
        assert_eq!(colors.get("orange"), Some("#ff9e64"));
        assert_eq!(
            (colors.get("mode"), colors.get("mauve"), colors.get("bad-key")),
            (None, None, None)
        );
        let names: Vec<&str> = colors.iter().map(|(name, _)| name).collect();
        for name in STANDARD_COLORS
            .iter()
            .map(|(name, _)| name)
            .chain(&["bg", "color1", "color4", "color8", "teal"])
        {
            assert!(names.contains(name), "{name}");
        }
        assert!(names.is_sorted() && !names.contains(&"mode"));
        // A theme with a yellow and no orange has its yellow for both, as Omarchy resolves it.
        let yellow = Colors::parse("yellow = #e0af68");
        assert_eq!(
            (yellow.get("orange"), yellow.get("yellow")),
            (Some("#e0af68"), Some("#e0af68"))
        );
        // The fallback palette answers to every standard name, with its own colour for each: the template's.
        let (tokens, fallback) = fallback();
        assert_eq!(
            (
                fallback.get("accent"),
                fallback.get("background"),
                fallback.get("foreground")
            ),
            (Some("#ffd60a"), Some("#0e0e10"), Some("#e6e6e9"))
        );
        assert_eq!(
            (fallback.get("blue"), fallback.get("selection"), fallback.get("orange")),
            (Some("#7aa2f7"), Some("#3a3a40"), Some("#ff9e64"))
        );
        for (name, color) in STANDARD_COLORS {
            assert_eq!(
                fallback.values.get(name).map(String::as_str),
                Some(color),
                "{name} is the fallback's own"
            );
        }
        assert_eq!(
            (tokens.accent.as_str(), tokens.background.as_str()),
            ("#ffd60a", "#0e0e10")
        );
        assert_eq!(tokens.accent_foreground(), "#000000", "black reads on the yellow");
        assert!(!tokens.light);
        assert_eq!(Colors::default().get("orange"), Some("#ff9e64"));
    }

    #[test]
    fn text_on_the_accent_is_black_or_white_by_its_luminance() {
        let on = |accent: &str| {
            let source = format!("background = #101010\nforeground = #f0f0f0\naccent = {accent}\n");
            Tokens::from_colors("x", &source).unwrap().accent_foreground()
        };
        assert_eq!(on("#ffd60a"), "#000000", "Omarchy's yellow");
        assert_eq!(on("#7aa2f7"), "#000000", "Tokyo Night's blue is a light one");
        assert_eq!(on("#112233"), "#ffffff");
        assert_eq!(on("#1e66f5"), "#ffffff", "Catppuccin Latte's blue");
        for accent in ["#ffd60a", "#7aa2f7", "#112233", "#1e66f5", "#808080", "#767676"] {
            assert!(contrast(&on(accent), accent) >= 4.5, "{accent}");
        }
    }

    #[test]
    fn the_corners_follow_the_rounding_and_small_ones_stop_at_four() {
        assert_eq!(
            radius_css(0),
            ":root { --om-radius: 0px; --om-radius-inner: 0px; --om-radius-small: 0px; --om-radius-tiny: 0px; }\n"
        );
        assert_eq!(
            radius_css(10),
            ":root { --om-radius: 10px; --om-radius-inner: 9px; --om-radius-small: 4px; --om-radius-tiny: 2px; }\n"
        );
        assert!(radius_css(3).contains("--om-radius-small: 3px; --om-radius-tiny: 2px"));
    }

    /// A corner in the stylesheet is the rounding's, or a circle's: no pixels of its own.
    #[test]
    fn every_radius_in_the_stylesheet_comes_from_the_rounding() {
        let mut found = 0;
        for line in OMUI_CSS.lines() {
            let mut rest = line;
            while let Some(at) = rest.find("border-radius:") {
                let value = rest[at + "border-radius:".len()..]
                    .split([';', '}'])
                    .next()
                    .unwrap()
                    .trim();
                found += 1;
                for part in value.split_whitespace() {
                    assert!(
                        part == "0" || part == "100%" || part == "999px" || part.starts_with("var(--om-radius"),
                        "a corner of its own: {line}"
                    );
                }
                rest = &rest[at + 1..];
            }
        }
        assert!(found > 30, "the stylesheet's corners were looked at");
    }

    /// GTK draws nothing for a file it cannot find, and says so only on stderr.
    #[test]
    fn every_icon_the_stylesheet_names_is_bundled() {
        crate::icons::register();
        let named: Vec<&str> = OMUI_CSS
            .split("url(\"resource://")
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap())
            .collect();
        assert!(!named.is_empty());
        for path in named {
            assert!(
                gio::resources_lookup_data(path, gio::ResourceLookupFlags::NONE).is_ok(),
                "{path}"
            );
        }
    }

    fn write_theme(dir: &std::path::Path, background: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let colors = format!("background = \"{background}\"\nforeground = \"#808080\"\naccent = \"#3366cc\"\n");
        std::fs::write(dir.join("colors.toml"), colors).unwrap();
    }

    /// Restores `$HOME` and removes the scratch directory when dropped, even if a test panics.
    struct TempHome {
        previous: Option<OsString>,
        dir: PathBuf,
    }

    impl TempHome {
        fn new(name: &str) -> Self {
            let dir = crate::testing::temp_dir(name);
            let previous = std::env::var_os("HOME");
            // SAFETY: callers hold `crate::testing::main_loop()`, which serializes all tests that touch `HOME`.
            unsafe { std::env::set_var("HOME", &dir) };
            Self { previous, dir }
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            // SAFETY: guarded by `crate::testing::main_loop()`.
            unsafe {
                match &self.previous {
                    Some(home) => std::env::set_var("HOME", home),
                    None => std::env::remove_var("HOME"),
                }
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The one test that touches the environment and the file system: Omarchy's switch, replayed in a scratch home.
    /// No display is involved.
    #[test]
    fn a_theme_swapped_by_mv_is_followed() {
        // Taken first: the tests that hold it are the ones that read the environment or start glib's threads.
        let _main = crate::testing::main_loop();
        let home = TempHome::new("theme");
        let scratch = &home.dir;
        let state = omarchy_state_dir();
        assert_eq!(state, scratch.join(".local/state/omarchy/current"));

        // glib's timeouts and file monitors report on the default context, which this test has to itself.
        let context = glib::MainContext::default();
        let debounce = Duration::from_millis(40);
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        // Start with a fresh $HOME where `.local` does not exist yet: watch() falls back to monitoring $HOME.
        let palette = Palette::follow_with_debounce(debounce, {
            let seen = seen.clone();
            move |tokens| seen.borrow_mut().push(format!("{} {}", tokens.name, tokens.background))
        });
        assert_eq!(*palette.tokens.borrow(), Tokens::fallback());
        // Runs the loop until `changes` switches have been reported, or for `quiet` when none is expected.
        let settle = |changes: usize, quiet: Duration| {
            let deadline = std::time::Instant::now()
                + if changes > seen.borrow().len() {
                    Duration::from_secs(10)
                } else {
                    quiet
                };
            while std::time::Instant::now() < deadline && (seen.borrow().len() < changes || changes == 0) {
                context.iteration(false);
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        write_theme(&state.join("theme"), "#101010");
        std::fs::write(state.join("theme.name"), "night\n").unwrap();
        settle(1, Duration::ZERO);
        assert_eq!(palette.tokens.borrow().background, "#101010");
        assert_eq!(palette.colors.borrow().get("accent"), Some("#3366cc"));
        let swap = |background: &str, name: &str| {
            write_theme(&state.join("next"), background);
            std::fs::rename(state.join("theme"), state.join("previous")).unwrap();
            std::fs::rename(state.join("next"), state.join("theme")).unwrap();
            std::fs::remove_dir_all(state.join("previous")).unwrap();
            std::fs::write(state.join("theme.name"), name).unwrap();
        };

        swap("#f0f0f0", "day");
        settle(2, Duration::ZERO);
        assert_eq!(seen.borrow().last().unwrap(), "day #f0f0f0");
        assert!(palette.tokens.borrow().light);

        // And again: after a switch the monitors are re-armed, so the next one is seen too.
        swap("#202020", "dusk");
        settle(3, Duration::ZERO);
        assert_eq!(seen.borrow().last().unwrap(), "dusk #202020");

        // Mid-switch the theme is gone: the palette stays.
        std::fs::rename(state.join("theme"), state.join("previous")).unwrap();
        settle(0, debounce * 3);
        assert_eq!(seen.borrow().len(), 3);
        assert_eq!(palette.tokens.borrow().background, "#202020");

        // No Omarchy state at all: the fallback palette.
        std::fs::remove_dir_all(scratch.join(".local/state/omarchy")).unwrap();
        settle(4, Duration::ZERO);
        assert_eq!(*palette.tokens.borrow(), Tokens::fallback());
        assert_eq!(palette.colors.borrow().get("orange"), Some("#ff9e64"));

        // A theme that says it is light with a file beside its colours, as some of Omarchy's do.
        write_theme(&state.join("theme"), "#404040");
        std::fs::write(state.join("theme/light.mode"), "").unwrap();
        settle(5, Duration::ZERO);
        assert!(palette.tokens.borrow().light, "a dark grey that the theme calls light");
        drop(palette);
    }

    #[test]
    fn palette_watches_only_relevant_dirs_ignores_noise_and_reuses_monitors() {
        let _main = crate::testing::main_loop();
        let home = TempHome::new("theme-scoped");
        let scratch = &home.dir;
        let state = omarchy_state_dir();
        let debounce = Duration::from_millis(40);
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let palette = Palette::follow_with_debounce(debounce, {
            let seen = seen.clone();
            move |tokens| seen.borrow_mut().push(tokens.background.clone())
        });

        // When Omarchy state is absent, only the deepest existing ancestor ($HOME) is watched.
        assert_eq!(palette.watches.borrow().paths(), vec![scratch.clone()]);
        let initial_ptrs = palette.watches.borrow().monitor_ptrs();
        std::fs::write(scratch.join("unrelated.txt"), "noise").unwrap();
        crate::testing::spin_for(90);
        assert!(!palette.pending.is_pending(), "unrelated file in $HOME is ignored");
        assert_eq!(palette.watches.borrow().monitor_ptrs(), initial_ptrs);

        // Once Omarchy state exists (via symlinked theme), only `current` and the resolved theme dir are watched.
        let themes = scratch.join("themes");
        let theme_a = themes.join("a");
        let theme_b = themes.join("b");
        write_theme(&theme_a, "#111111");
        write_theme(&theme_b, "#222222");
        std::fs::create_dir_all(&state).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&theme_a, state.join("theme")).unwrap();
        std::fs::write(state.join("theme.name"), "a\n").unwrap();
        assert!(crate::testing::spin_until(5000, || {
            palette.tokens.borrow().background == "#111111"
        }));
        let canon_a = std::fs::canonicalize(&theme_a).unwrap();
        assert_eq!(
            palette.watches.borrow().paths(),
            vec![state.clone(), canon_a],
            "hot ancestors (.local, .local/state, omarchy) are not watched"
        );
        let ptrs = palette.watches.borrow().monitor_ptrs();

        // Unrelated writes in `.local/state`, `current`, and `theme` do not wake the debouncer or recreate monitors.
        std::fs::write(scratch.join(".local/state/noise"), "x").unwrap();
        std::fs::write(state.join("wallpaper.png"), "x").unwrap();
        std::fs::write(theme_a.join("hyprland.conf"), "x").unwrap();
        crate::testing::spin_for(90);
        assert!(!palette.pending.is_pending());
        assert_eq!(palette.watches.borrow().monitor_ptrs(), ptrs);

        // In-place edit of colors.toml reloads without tearing down or recreating either monitor.
        write_theme(&theme_a, "#123456");
        assert!(crate::testing::spin_until(5000, || {
            palette.tokens.borrow().background == "#123456"
        }));
        assert_eq!(
            palette.watches.borrow().monitor_ptrs(),
            ptrs,
            "monitors stay alive when directories were not replaced"
        );

        // Replacing the `theme` symlink keeps the `current` monitor and swaps only the theme dir monitor.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&theme_b, state.join("theme.next")).unwrap();
            std::fs::rename(state.join("theme.next"), state.join("theme")).unwrap();
            assert!(crate::testing::spin_until(5000, || {
                palette.tokens.borrow().background == "#222222"
            }));
            let canon_b = std::fs::canonicalize(&theme_b).unwrap();
            assert_eq!(palette.watches.borrow().paths(), vec![state.clone(), canon_b]);
            let after_swap = palette.watches.borrow().monitor_ptrs();
            assert_eq!(after_swap[0], ptrs[0], "state dir monitor was reused");
            assert_ne!(after_swap[1], ptrs[1], "retargeted theme dir got a fresh monitor");
        }

        drop(palette);
    }
}
