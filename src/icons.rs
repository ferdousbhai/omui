// SPDX-License-Identifier: MIT
//! The bundled icons: Lucide's geometry with each stroke outlined as a fill (dev/outline), so GTK recolours them from
//! the CSS `color` like any symbolic icon. The `om-` prefix keeps the desktop's icon theme from shadowing one.

use std::sync::Once;

use gtk::{gio, prelude::*};

/// Where the gresource holds the icons, in the layout an icon theme expects.
pub(crate) const RESOURCE_PATH: &str = "/io/github/ferdousbhai/omui/icons";

/// Icon names, for [`icon`], [`icon_button`] and `gtk::Image::from_icon_name`.
pub mod name {
    pub const ADD: &str = "om-plus-symbolic";
    pub const ARCHIVE: &str = "om-archive-symbolic";
    pub const ATTACH: &str = "om-paperclip-symbolic";
    pub const BACK: &str = "om-chevron-left-symbolic";
    pub const BATTERY_CHARGING: &str = "om-battery-charging-symbolic";
    pub const BATTERY_EMPTY: &str = "om-battery-symbolic";
    pub const BATTERY_FULL: &str = "om-battery-full-symbolic";
    pub const BATTERY_LOW: &str = "om-battery-low-symbolic";
    pub const BATTERY_MEDIUM: &str = "om-battery-medium-symbolic";
    pub const BOLD: &str = "om-bold-symbolic";
    pub const BOOK: &str = "om-book-open-symbolic";
    pub const CALENDAR: &str = "om-calendar-symbolic";
    pub const CAMERA: &str = "om-camera-symbolic";
    pub const CAPS_LOCK: &str = "om-arrow-big-up-dash-symbolic";
    pub const CHAT: &str = "om-message-circle-symbolic";
    pub const CHECK: &str = "om-check-symbolic";
    pub const CHECKED: &str = "om-square-check-symbolic";
    pub const CIRCLE: &str = "om-circle-symbolic";
    pub const CLOCK: &str = "om-clock-symbolic";
    pub const CLOSE: &str = "om-x-symbolic";
    pub const CLOUD: &str = "om-cloud-symbolic";
    pub const COMPOSE: &str = "om-square-pen-symbolic";
    pub const COMPUTER: &str = "om-monitor-symbolic";
    pub const COPY: &str = "om-copy-symbolic";
    pub const DELETE: &str = "om-trash-2-symbolic";
    pub const DOCUMENT: &str = "om-file-text-symbolic";
    pub const DOWN: &str = "om-chevron-down-symbolic";
    pub const DOWNLOAD: &str = "om-download-symbolic";
    pub const DRIVE: &str = "om-hard-drive-symbolic";
    pub const EDIT: &str = "om-pencil-symbolic";
    pub const EXTERNAL_LINK: &str = "om-external-link-symbolic";
    pub const FILE: &str = "om-file-symbolic";
    pub const FILTER: &str = "om-funnel-symbolic";
    pub const FIT: &str = "om-maximize-symbolic";
    pub const FOLDER: &str = "om-folder-symbolic";
    pub const FOLDER_OPEN: &str = "om-folder-open-symbolic";
    pub const FORWARD: &str = "om-chevron-right-symbolic";
    pub const GRID: &str = "om-layout-grid-symbolic";
    pub const HEADPHONES: &str = "om-headphones-symbolic";
    pub const HIDE: &str = "om-eye-off-symbolic";
    pub const IMAGE: &str = "om-image-symbolic";
    pub const INBOX: &str = "om-inbox-symbolic";
    pub const INFO: &str = "om-info-symbolic";
    pub const ITALIC: &str = "om-italic-symbolic";
    pub const KEY: &str = "om-key-round-symbolic";
    pub const LINK: &str = "om-link-symbolic";
    pub const LOCATE: &str = "om-locate-fixed-symbolic";
    pub const LOCATION: &str = "om-map-pin-symbolic";
    pub const LOCK: &str = "om-lock-symbolic";
    pub const MAIL: &str = "om-mail-symbolic";
    /// A message passed on to someone else; [`FORWARD`] is the chevron that goes a page forward.
    pub const MAIL_FORWARD: &str = "om-forward-symbolic";
    pub const MENU: &str = "om-menu-symbolic";
    pub const MICROPHONE: &str = "om-mic-symbolic";
    pub const MORE: &str = "om-ellipsis-vertical-symbolic";
    pub const NEW_FOLDER: &str = "om-folder-plus-symbolic";
    pub const OFFLINE: &str = "om-cloud-off-symbolic";
    pub const OK: &str = "om-circle-check-symbolic";
    pub const PAUSE: &str = "om-pause-symbolic";
    pub const PHONE: &str = "om-smartphone-symbolic";
    pub const PLAY: &str = "om-play-symbolic";
    pub const QUESTION: &str = "om-circle-question-mark-symbolic";
    pub const REFRESH: &str = "om-refresh-cw-symbolic";
    pub const REMOVE: &str = "om-minus-symbolic";
    pub const REPLY: &str = "om-reply-symbolic";
    pub const REPLY_ALL: &str = "om-reply-all-symbolic";
    pub const SAVE: &str = "om-save-symbolic";
    pub const SEARCH: &str = "om-search-symbolic";
    pub const SEND: &str = "om-send-symbolic";
    pub const SETTINGS: &str = "om-settings-symbolic";
    pub const SHOW: &str = "om-eye-symbolic";
    pub const SIDEBAR: &str = "om-panel-left-symbolic";
    pub const STAR: &str = "om-star-symbolic";
    pub const STARRED: &str = "om-star-filled-symbolic";
    pub const TABLET: &str = "om-tablet-symbolic";
    pub const TAG: &str = "om-tag-symbolic";
    pub const TAGS: &str = "om-tags-symbolic";
    pub const UNAVAILABLE: &str = "om-ban-symbolic";
    pub const UP: &str = "om-chevron-up-symbolic";
    pub const UPLOAD: &str = "om-upload-symbolic";
    pub const USER: &str = "om-user-symbolic";
    pub const USERS: &str = "om-users-symbolic";
    pub const VIDEO: &str = "om-video-symbolic";
    pub const WARNING: &str = "om-triangle-alert-symbolic";
    pub const ZOOM_IN: &str = "om-zoom-in-symbolic";
    pub const ZOOM_OUT: &str = "om-zoom-out-symbolic";

    /// Every bundled icon.
    pub const ALL: &[&str] = &[
        ADD,
        ARCHIVE,
        ATTACH,
        BACK,
        BATTERY_CHARGING,
        BATTERY_EMPTY,
        BATTERY_FULL,
        BATTERY_LOW,
        BATTERY_MEDIUM,
        BOLD,
        BOOK,
        CALENDAR,
        CAMERA,
        CAPS_LOCK,
        CHAT,
        CHECK,
        CHECKED,
        CIRCLE,
        CLOCK,
        CLOSE,
        CLOUD,
        COMPOSE,
        COMPUTER,
        COPY,
        DELETE,
        DOCUMENT,
        DOWN,
        DOWNLOAD,
        DRIVE,
        EDIT,
        EXTERNAL_LINK,
        FILE,
        FILTER,
        FIT,
        FOLDER,
        FOLDER_OPEN,
        FORWARD,
        GRID,
        HEADPHONES,
        HIDE,
        IMAGE,
        INBOX,
        INFO,
        ITALIC,
        KEY,
        LINK,
        LOCATE,
        LOCATION,
        LOCK,
        MAIL,
        MAIL_FORWARD,
        MENU,
        MICROPHONE,
        MORE,
        NEW_FOLDER,
        OFFLINE,
        OK,
        PAUSE,
        PHONE,
        PLAY,
        QUESTION,
        REFRESH,
        REMOVE,
        REPLY,
        REPLY_ALL,
        SAVE,
        SEARCH,
        SEND,
        SETTINGS,
        SHOW,
        SIDEBAR,
        STAR,
        STARRED,
        TABLET,
        TAG,
        TAGS,
        UNAVAILABLE,
        UP,
        UPLOAD,
        USER,
        USERS,
        VIDEO,
        WARNING,
        ZOOM_IN,
        ZOOM_OUT,
    ];
}

/// Makes the gresource compiled into this crate (build.rs) known to GIO.
pub(crate) fn register() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| gio::resources_register_include!("omui.gresource").expect("omui's bundled resources"));
}

/// A decorative icon, drawn in the CSS `color` of where it sits. One that carries meaning alone belongs in an
/// [`icon_button`] or next to a label.
pub fn icon(name: &str) -> gtk::Image {
    gtk::Image::builder()
        .icon_name(name)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

/// A borderless icon button, as in a header bar. `tooltip` is also its accessible name.
pub fn icon_button(name: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(name);
    button.add_css_class("header-action");
    button.set_tooltip_text(Some(tooltip));
    button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    button
}

/// A borderless icon button that opens `menu`, drawn as an [`icon_button`]: a header bar's main menu. `tooltip` is
/// also its accessible name.
pub fn icon_menu_button(name: &str, tooltip: &str, menu: &impl IsA<gio::MenuModel>) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name(name)
        .tooltip_text(tooltip)
        .has_frame(false)
        .menu_model(menu)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    button
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The foreground colour the bundled files are written in, which GTK replaces when it recolours a symbolic icon.
    const SYMBOLIC_FILL: &str = "#2e3436";

    #[test]
    fn every_named_icon_is_bundled_and_recolours() {
        register();
        for icon in name::ALL {
            let path = format!("{RESOURCE_PATH}/scalable/actions/{icon}.svg");
            let bytes = gio::resources_lookup_data(&path, gio::ResourceLookupFlags::NONE)
                .unwrap_or_else(|_| panic!("omui bundles no icon named {icon}"));
            let svg = std::str::from_utf8(&bytes).unwrap();
            assert!(svg.contains(&format!("fill=\"{SYMBOLIC_FILL}\"")), "{icon}");
            assert!(
                !svg.contains("stroke="),
                "{icon} must be filled outlines: GTK recolours only fills"
            );
        }
    }
}
