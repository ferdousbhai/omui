# omui

Plain GTK 4 UI toolkit in Rust for Omarchy desktop apps. Zero libadwaita; only extra dependency is `gdk4-wayland` (to set Wayland `app_id` at map time).

Every window live-follows Omarchy's theme (`colors.toml`), Hyprland `decoration:rounding`, and Omarchy language (50 languages, RTL), regardless of system GTK theme or `gtk.css`. Includes headless scripted QA over Broadway (`feature = "qa"`).

## Codebase index

| Path | Owns |
|---|---|
| `src/lib.rs` | `application`, `application_opening`, `name_window`, `background`, `hold`, re-exports (`omui::gtk`) |
| `src/theme.rs` | `Theme`, `Tokens`, `Colors`, `blend`, `APP_PRIORITY`, `colors.toml` watching, contrast adjustment |
| `src/rounding.rs` | `Rounding`, Hyprland `decoration:rounding` via `.socket.sock` IPC (with `hyprctl` fallback) + `configreloaded` socket |
| `src/i18n.rs`, `src/i18n/check.rs`, `src/i18n/en.json` | `Translator`, `tr`/`trf`/`trn`/`trnf`, widget bindings, CLDR plurals, locale number/date formatting, `CatalogCheck` |
| `src/keys.rs` | `Keys`, `on_key`, `quit_keys`, `text_has_focus`, `ShortcutOverlay`, `ShortcutSection` |
| `src/picker.rs` | `FilePicker`, `PortalFilePicker` (D-Bus), `FakeFilePicker`, `PickOptions`, `PickError` |
| `src/shell.rs` | `Shell` (overlay + toast queue), `Toast`, `header`, `header_without_title`, `Title`, `claim_titlebar` |
| `src/dialog.rs` | `Dialog`, `WeakDialog`, `confirm`, `confirmf`, `about`, `dialog_open`, `Appearance` |
| `src/layout.rs` | `Split`, `WeakSplit`, `Nav`, `WeakNav`, `tabs`, `on_narrow`, `clamp`, `page` |
| `src/list.rs` | `VirtualList` (zero-dep recycled-row `GtkListView` + `gio::ListStore`) |
| `src/rows.rs` | `Group`, `Row`, `ExpanderRow`, `entry_row`, `password_row`, `switch_row`, `combo_row` |
| `src/tasks.rs` | `Debounce`, `Latest`, `LatestToken`, `channel` (`Sender`, `Receiver`, `TryRecvError`) |
| `src/watch.rs` | Scoped `gio::FileMonitor` directory watches shared by `theme` and `i18n` |
| `src/widgets.rs` | `Banner`, `EmptyState`, `label`, `badge`, `avatar`, `spinner`, `sidebar_row`, `single_tab_stop`, `clear`, `set_class` |
| `src/icons.rs`, `data/icons/` | 85 bundled Lucide symbolic icons (`icons::name::*`, `icon`, `icon_button`, `icon_menu_button`), built by `dev/outline` |
| `src/omui.css` | Display-wide GTK reset + themed widget rules + `:dir(rtl)` mirroring |
| `src/qa.rs`, `src/json.rs` | Headless Broadway JSON-line QA driver (`feature = "qa"`) |
| `src/dev.rs` | `dev::shot` PNG capture (`feature = "dev"`) |
| `src/tests.rs`, `src/testing.rs` | Unit + Broadway GTK tests |
| `examples/gallery.rs` | Interactive widget gallery and QA target |
| `dev/` | `check.sh`, `check-deps.sh`, `gtk-tests.sh`, `qa.sh`, `preview.sh`, `keys.sh`, `outline/` |

## Setup and boot rules

```toml
[dependencies]
omui = { git = "https://github.com/ferdousbhai/omui", rev = "<40-hex>" }
```

Requires `glib-compile-resources` (`glib2`) at build time and GTK 4.16+ at runtime (CSS variables). Use `omui::gtk` so apps share omui's exact `gtk4` crate.

```rust
use omui::gtk::{self, prelude::*};

fn main() -> gtk::glib::ExitCode {
    omui::application("com.example.Notes", "notes", "Notes", include_str!("style.css"), |app| {
        let window = gtk::ApplicationWindow::builder().application(app).title("Notes").build();
        window.set_titlebar(Some(&omui::header(None)));
        let empty = omui::EmptyState::new(Some(omui::icons::name::DOCUMENT), "No notes", None);
        let shell = omui::Shell::new(&window, &empty.widget);
        shell.toast("Welcome");
        window.present();
    })
    .run()
}
```

### Non-obvious boot gotchas

- **Wayland `app_id` ("one name")**: GApplication needs a dotted D-Bus id (`com.example.Notes`), while Hyprland matches windows by one short lowercase name (`notes` for binary, `.desktop`, icon, and Wayland `app_id`). GTK overwrites `app_id` with the dotted id after `realize`, so `omui::application` resets it on every `map` for all application windows. Detached windows (previews, non-app windows) must call `omui::name_window(&window)`. Verify on a real session: `hyprctl clients -j | jq -r '.[] | select(.pid == '"$(pgrep -x notes)"') | .class'`.
- **Opening files/URIs**: Use `omui::application_opening` (`HANDLES_OPEN`). GTK does not fire `activate` on `open`, so the `open` handler must create the window if missing.
- **`GTK_THEME` leak**: `omui::application` strips `GTK_THEME` from the environment before GTK starts so the desktop GTK theme cannot bleed under omui. Apps building their own `gtk::Application` must unset `GTK_THEME` before GTK initializes, then call `Theme::install` and `Translator::install`.
- **Order in `main`**: Call `i18n::register_all` before `omui::application`.
- **Packaging notices**: Ship the Strata and Lucide notices from [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and `data/licenses/` with every packaged app.

## Theme and CSS

- **Source**: Watches `~/.local/state/omarchy/current/theme/colors.toml`. Fallback without Omarchy: `#0e0e10` surface, `#FFD60A` accent, JetBrains Mono at 13 px times desktop text scale.
- **Contrast adjustment**: Dim text (4.5:1) and status colors (3:1) shift toward text color across dark and light palettes wherever raw palette colors fail WCAG AA contrast on any tonal surface (`@om_bg`, `@om_panel`, `@om_canvas`, `@om_raised`, `@om_elevated`).
- **Named tokens**: `@om_bg`, `@om_surface`, `@om_panel`, `@om_canvas`, `@om_raised`, `@om_elevated`, `@om_shadow`, `@om_text`, `@om_dim_text`, `@om_accent`, `@om_accent_fg` (auto black/white on accent), `@om_danger`, `@om_success`, `@om_warning`, `@om_muted`, `@om_highlight`, `@om_border`. Every `colors.toml` key is also exposed as `@om_color_<key>` and `Theme::get().unwrap().color("blue")`; the 12 core names (`accent`, `background`, `foreground`, `selection`, `muted`, `red`, `green`, `yellow`, `orange`, `blue`, `magenta`, `cyan`) always resolve (via ANSI aliases like `color1` or fallback).
- **Corners**: Read once via Hyprland's `.socket.sock` IPC (falling back to `hyprctl`) and updated on Hyprland's `configreloaded` socket (zero polling; square away from Hyprland). Never hardcode pixel radii in app CSS; use `var(--om-radius)` (panels/dialogs/cards/buttons/fields), `var(--om-radius-inner)` (`radius - 1px` inside borders), `var(--om-radius-small)` (<=4 px: rows/menus/badges/checks), `var(--om-radius-tiny)` (<=2 px: tracks/bars), or `999px`/`100%` for circles. Hand-drawn widgets read `Theme::radius()` and subscribe via `Theme::on_change`.
- **Priority gotcha**: omui layers reset -> GTK built-in -> `omui.css` -> app CSS -> tokens above GTK user priority. Any dynamic `gtk::CssProvider` an app adds at runtime (zoom, custom font) MUST use `omui::APP_PRIORITY`; `STYLE_PROVIDER_PRIORITY_APPLICATION` gets wiped out by the reset. Because the reset is display-wide, omui and libadwaita cannot share a process.
- **Narrow-scope classes**:
  - `sidebar` goes on the outer pane (surface + border), not on the `GtkListBox`. Pair with `sidebar_row` and `omui::single_tab_stop(&list)` so Tab skips the list in one stop without triggering selection loads.
  - `empty-state` is `EmptyState`'s own box; single-line status text ("Loading...", errors) uses `status-line`.
  - List rows get hover/selection tint automatically; padding comes from row classes (`sidebar-row`, `result`).
  - `gtk::PasswordEntry`'s eye icon cannot reflect visibility state via CSS; use `password_row` when the icon must toggle.
  - Mirror any app CSS `margin-left`/`border-right` rules under `:dir(rtl)`.
- **Full class list**: Buttons (`suggested-action`, `destructive-action`, `flat`, `pill`, `circular`, `osd`, `header-action`, `chip`, `tab`); Text (`dim-label`, `title-1`, `title-2`, `title-4`, `heading`, `caption`, `numeric`, `monospace`, `error`, `warning`, `success`, `accent`, `page-title`, `section-title`, `meta`, `status-line`); Containers (`sidebar`, `sidebar-row`, `sidebar-footer`, `toolbar`, `result`, `result-title`, `snippet`, `badge`, `empty-state`, `compact`, `banner`, `toasts`, `toast`, `om-shell`, `search-large`, `dialog`, `dialog-backdrop`, `dialog-header`, `dialog-heading`, `dialog-close`, `dialog-body`, `dialog-extra`, `dialog-actions`, `om-split`, `collapsed`, `om-divider`, `dragging`, `page`, `tabs`, `narrow`, `group`, `group-title`, `group-description`, `boxed-list`, `om-row`, `row-title`, `row-subtitle`, `property`, `entry-row`, `expander-row`, `expanded`, `avatar`, `keys`, `keycap`).

## i18n

English text is the key. Embed flat JSON catalogs (`en.json`, `da.json`, `pt-BR.json`) via `i18n::register_all`. `Translator` watches `~/.config/omarchy/language` and updates catalogs, RTL direction (Arabic, Hebrew, Persian, Urdu), and all `bind*`/`on_change` callbacks live.

- **Placeholders and plurals**: Rust `{}` / `{0}` / `{{` syntax (`tr`, `trf`, `tr!`). Counted strings (`trn`, `trnf`, `trn!`) use `{n}` and CLDR plural objects (`{"one": ..., "other": ...}`); plural rules come from whichever catalog supplied the string (fallback order: `pt-BR` -> `pt` -> `en`). Non-literal runtime keys go through `i18n::translate`.
- **omui's own strings**: Defined in `src/i18n/en.json` (English only). Apps leave them out of their `en.json` and translate them in non-English catalogs (later registrations win).
- **Binding override rule**: `_translated` setters replace previous bindings on the same slot, and calling a plain setter (`set_heading`, `set_title`, `set_label`) unbinds it so stale translations cannot overwrite dynamic text on a language switch.
- **Test isolation**: Language state is process-global. Any unit test calling `i18n::set_language` or asserting translated text MUST hold `let _lang = omui::i18n::lock_language();` (serializes tests and restores prior language on drop).
- **Catalog enforcement**: Add `omui::i18n::CatalogCheck::new(root.join("src"), root.join("src/i18n")).assert_ok()` to every app's test suite. It scans non-test `.rs` files for `tr*`, `bind_label`, `bind_tooltip`, `*_translated`, and `confirmf`. Register custom wrappers with `.function(name, arg, plural)` or `.arguments("mod::fn", &[...], false)` (qualified paths ignore same-named functions elsewhere). Use `.exclude("sub/path.rs")` for one path or `.skip("name.rs")` for any filename match.
- **Numbers and dates**: Use `format_int`, `format_number`, `format_date` (with year), `format_day_month` (no year), `format_time_short` (clock, no seconds), `format_time` (with seconds). Avoid `format_datetime` for whole dates because its `strftime` order is fixed; use it only for orderless pieces (`"%A"`, `"%B"`). Uses glibc locales from `$OMARCHY_PATH/default/i18n/locales.json` (digits are always Western, grouped in 3s). Format inside `bind` so live switches reformat.

## Widgets, keyboard, background, portal gotchas

- **Keyboard (`src/keys.rs`)**:
  - `Keys::on` / `on_key` ignore presses when a text widget has focus (`text_has_focus`) or a dialog is open, and let focused widgets handle keys first (Space still activates buttons). `Keys::on_always` handles Ctrl/Alt/F-keys in text inputs too (still blocked by dialogs).
  - Exact modifier matching: `"r"` matches bare R only; `"R"` or `"<Shift>r"` matches Shift+R; Caps Lock is ignored.
  - Typed-into apps pass `true` to `ShortcutOverlay::install(&window, true)` (F1 / Ctrl+? instead of `?`) and use `quit_keys(&window)` (Ctrl+Q closes all windows via `close-request` so unsaved prompts still run; Ctrl+W closes current window).
- **Background work & main-loop coordination (`src/lib.rs`, `src/tasks.rs`)**: GTK exits immediately when the last window closes. `omui::background(work, done)` runs `work` off-thread, `done` on the main loop, and holds the `Application` alive (windowless) until `done` finishes. For async/custom work, take `let held = omui::hold();` and drop it on the main thread when done. Use `omui::Debounce` (cancels on drop or widget destroy), `omui::Latest` (thread-safe generation guard), and `omui::channel<T>()` (`Waker`-backed `recv().await` and coalesced main-loop `attach`/`attach_to`) instead of timer-polled `try_recv()` loops.
- **Virtualized lists (`src/list.rs`)**: For long or frequently filtered lists, use `omui::VirtualList<T>` over `gio::ListStore` + `gtk::SignalListItemFactory` + `gtk::ListView` instead of rebuilding `GtkListBox` trees; GTK allocates only O(viewport) row widgets and recycles them on scroll.
- **File portal (`src/picker.rs`)**: Uses `org.freedesktop.portal.FileChooser` over D-Bus (never `gtk::FileDialog`), unparented, 10 s timeout (`set_timeout`). `PickError` variants (`Unavailable`, `Refused`, `NoAnswer`, `Lost`, `Failed`, `Cancelled`) format localized UI strings via `Display` and expose raw GIO/D-Bus errors via `detail()` / `source()`. Depend on `dyn FilePicker` and pass `FakeFilePicker` in tests.
- **Toasts (`src/shell.rs`)**: Max 3 visible, FIFO queue, default 5 s (timer starts when shown). An action-less toast replaces an existing action-less toast; action toasts never get evicted early. `on_dismissed` always runs once (after action callback if clicked).
- **Dialogs (`src/dialog.rs`)**: Drawn on `Shell`'s in-window overlay so tiling WMs do not tile them (falls back to modal window without `Shell`). Blocks content, header bar, window `ShortcutController`s, and app accelerators while open (`omui::dialog_open`).
  - Always capture dialogs weakly (`#[weak] dialog` / `downgrade()`) in child callbacks to avoid reference cycles.
  - Dismiss response fallback order: `set_close_response` -> `"cancel"` (if present) -> `Dialog::CLOSE` (`"close"`).
  - `set_can_close(false)` disables Escape until `force_close()` (which does not invoke response handlers). `set_response_closes(id, false)` keeps the dialog open on click.
  - For `Appearance::Destructive`, `confirm`/`confirmf` bind Enter to Cancel (same as Escape); otherwise Enter confirms.
  - Width defaults to 420 px when heading or body is set unless overridden by `set_content_size`.
- **Panes (`src/layout.rs`)**:
  - `Split` and `Nav` are non-owning handles (dropping the handle does not break behavior; capture weakly in callbacks).
  - `Split` reports single-line minimum height at all widths so wrapped labels do not widen narrow windows; put vertically growing text inside a `gtk::ScrolledWindow` or it clips in short windows.
  - `set_resizable(true)` adds a keyboard- and drag-resizable divider (`sidebar_width` / `set_sidebar_width` / `set_sidebar_limits`).
  - `tabs(&stack)` collapses to icons below 700 px; `on_narrow` listens only to layout allocations.
- **Groups and rows (`src/rows.rs`)**: Titles and subtitles are plain text, never Pango markup. Control rows (`entry_row`, `password_row`, `switch_row`, `combo_row`) expose the raw GTK widget and act as a single Tab stop.

## Scripted QA (`feature = "qa"`)

Leave `qa` off in release builds. `omui::application` wires it automatically; custom `gtk::Application`s call `omui::qa::attach(&app)` before `run`.

- **Contract**: Run with `OMUI_QA=1` and `OMUI_QA_FD=<fd>` (`> 2`; `dev/qa.sh` uses 3) on a Broadway display. Reads one JSON command per line on stdin, writes `{"do": ..., "ok": true|false, ...}` to `OMUI_QA_FD` (never mixed with stdout/stderr). Any GLib warning or critical fails the command. Exit codes: `1` on command failure or script ending without `quit`/app exit, `2` on missing `OMUI_QA_FD` or non-Broadway display, `101` on panic.
- **Consumer runner**: Call the `dev/qa.sh` beside the `Cargo.lock`-pinned `omui` instead of copying it:
  ```sh
  omui=$(cargo metadata --locked --format-version 1 | jq -r '.packages[] | select(.name == "omui") | .manifest_path')
  OMUI_QA_ROOT=$root "${omui%/*}/dev/qa.sh" target/debug/myapp dev/qa/open.jsonl open 42
  ```
  `dev/qa.sh` allocates a free Broadway port, isolates `HOME`/`XDG_*` (using `$OMUI_QA_ROOT/{home,config,state,data,cache,runtime}` if set, preserved for inspection), disables the session bus, and sets `OMUI_QA_SCRIPT` (relative `language.catalog` and `picker.files` resolve beside the script first; `shot.path` resolves in cwd). `OMUI_QA_BACKTRACE=1` runs under `gdb` (no debuginfod) and exits `128 + signal` on crash.
- **Widget targeting**: Accessible `role` (`button`, `text-box`, `search-box`, `list-item`, `grid-cell`, `dialog`, `alert`, etc.) + `name` (resolved from `LabelledBy`, accessible label, text/title/placeholder, tooltip, or inner label) + optional ancestor `in`. Innermost match wins; ambiguity errors after `timeout_ms` (default 5000).

| Command | Action / Reply |
|---|---|
| `click` (`role`, `name`) | Activates button/menu/dropdown/row/switch; fails if hidden, insensitive, or behind a dialog |
| `focus` (`role`, `name`) | Moves keyboard focus |
| `type` (`text`, optional target) | Sends key presses (targets widget if specified) |
| `key` (`keys`) | Sends GTK accelerator through Broadway input (`<Control>U` = Ctrl+Shift+U) |
| `action` (`name`, optional `parameter`) | Activates `win.*` or `app.*` GAction (GVariant text parameter) |
| `set` (`role`, `name`, `checked`) | Sets switch/checkbox/toggle button |
| `select` (`role`, `name`) | Selects `GtkListBox` row or `GtkListView`/`GtkGridView` item via selection model |
| `query` (`role`, `name`) | Returns `role`, `name`, `visible`, `sensitive`, `focused`, `text`, `checked`, `selected`, `width`, `height` |
| `state` | Returns window `size`, top `dialog`, visible `toasts`, current `focus` |
| `wait` (`...`) | Polls `query` (if `role`/`name` given) or `state` until fields match (supports `{min, max}` ranges; missing widget = `visible: false`) |
| `resize` (`width`, `height`) | Resizes window |
| `shot` (`path`) | Captures PNG via `dev::shot` (waits 0.6 s if a spinner is visible) |
| `list` (`role`) | Lists named on-screen widgets as `{role, name}` |
| `language` (`code`, optional `catalog` / `made_up`) | Live-switches language (`made_up: true` prefixes every string with `[code] `) |
| `picker` (`fail` or `files`) | Queues one portal response (`unavailable`, `refused`, `no-answer`, `lost`, `cancel`, or path list) |
| `close` | Closes all windows like clicking X (triggers `close-request` / holds; continues if app stays open) |
| `quit` | Closes windows and exits (required at script end unless `close` exited the app) |

- **GTK 4.24 Broadway workarounds (do not remove)**:
  - QA mode applies a CSS `filter` to windows, popovers, and tooltips so Broadway renders each as one picture; without it, `gtk4-broadwayd` aborts (`!reused_node->consumed`) when an icon renders twice in one frame (`dev/qa/icons.jsonl`).
  - QA allowlists two benign Broadway warnings while the page is connected: Gdk `gdk_frame_timings_submitted()` and Gtk `gtk_svg_advance: time went backward`.

## Development

```sh
dev/check.sh          # deps budget, fmt, clippy (-D warnings), unit tests, Broadway GTK tests, gallery QA scripts
dev/gtk-tests.sh      # Broadway GTK tests alone (ignored in plain `cargo test`)
dev/preview.sh /tmp/dark.png [theme-dir [switch-theme-dir]]  # nested Hyprland screenshot (OMUI_GALLERY_PAGE / OMUI_GALLERY_OPEN / OMUI_PREVIEW_SIZE)
dev/keys.sh           # nested Hyprland keyboard traversal check (requires wtype)
```

Icons in `data/icons/` are generated from Lucide by `dev/outline` and committed.

## License

MIT. Bundled Lucide icons are ISC (Feather derivatives MIT). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
