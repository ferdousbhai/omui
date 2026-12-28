# omui

Shared plain-GTK4 Rust UI crate for Omarchy desktop apps: live Omarchy theme, rounding, and language/RTL with zero `libadwaita`.

## Commands

- `dev/check.sh` - deps budget (`dev/check-deps.sh`), `cargo fmt`, `cargo clippy --locked --all-targets --all-features -- -D warnings`, unit tests, Broadway GTK tests, and gallery QA scripts.
- `dev/gtk-tests.sh --locked` - run ignored Broadway GTK tests in isolation.
- `dev/qa.sh <bin> <script.jsonl>` - run a headless Broadway JSON-line QA script (`--features qa`).

## Rules

- **Zero `libadwaita` & dep creep**: keep `Cargo.toml` on `gtk4` + `gdk4-wayland` (+ `glib-build-tools`) alone and stay within `dev/check-deps.sh`'s crate ceiling and banned list.
- **Theme, contrast & RTL parity**: live-follow Omarchy `colors.toml`, Hyprland rounding, and 50 languages; verify WCAG AA contrast (4.5:1 dim text, 3:1 status, 4.58:1+ on-accent) across all dark/light tonal surfaces and mirror directional widgets, CSS, and back keys in RTL.
- **Headless QA only**: run GTK tests and QA strictly over Broadway (`dev/check.sh`, `dev/gtk-tests.sh`, `dev/qa.sh`) with zero desktop windows, zero sound, and cleanup killing only exact spawned PIDs; never run nested-Hyprland `dev/preview.sh` or `dev/keys.sh` unattended.
- **Subtractive UI primitives**: keep widgets minimal, keyboard/screen-reader complete, and API-compatible for downstream Omarchy apps; skip redundant chrome and keep `README.md` / codebase index accurate and clean.
- **Ship green**: commit finished work straight to `main`, push, and watch GitHub Actions (`gh run watch`) until green.
