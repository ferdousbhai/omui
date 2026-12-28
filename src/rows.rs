// SPDX-License-Identifier: MIT
//! Rows of a settings page or a form, and the titled group that holds them: what libadwaita's `PreferencesGroup`,
//! `ActionRow`, `EntryRow`, `PasswordEntryRow`, `SwitchRow`, `ComboRow` and `ExpanderRow` do. Titles and subtitles
//! are plain text, not markup.
//!
//! The rows are `gtk::ListBoxRow`s, for a [`Group`] or for a `gtk::ListBox` of the app's with the class `boxed-list`.
//! In a list Tab goes from row to row, and so do the Up and Down arrows, into and out of an [`ExpanderRow`] and from
//! one [`Group`] to the next. A row that carries a control (an entry, a switch, a drop-down) is not a stop itself:
//! the control is, and a click anywhere on the row goes to it.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gtk::{gdk, glib, prelude::*};

use crate::{i18n::tr, icons};

/// A titled group of rows in a bordered list (`adw::PreferencesGroup`).
pub struct Group {
    pub widget: gtk::Box,
    /// The bordered list (class `boxed-list`).
    pub list: gtk::ListBox,
    header: gtk::Box,
    title: gtk::Label,
    description: gtk::Label,
    suffix: gtk::Box,
}

impl Group {
    /// An empty `title` or `description` takes no space.
    pub fn new(title: &str, description: &str) -> Self {
        let line = |text: &str, class: &str| {
            gtk::Label::builder()
                .label(text)
                .css_classes([class])
                .xalign(0.0)
                .wrap(true)
                .visible(!text.is_empty())
                .build()
        };
        let this = Self {
            widget: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["group"])
                .accessible_role(gtk::AccessibleRole::Group)
                .build(),
            list: gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list"])
                .visible(false)
                .build(),
            header: gtk::Box::builder().css_classes(["group-header"]).build(),
            title: line(title, "group-title"),
            description: line(description, "group-description"),
            suffix: gtk::Box::builder().valign(gtk::Align::Center).visible(false).build(),
        };
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        text.append(&this.title);
        text.append(&this.description);
        this.header.append(&text);
        this.header.append(&this.suffix);
        this.widget.append(&this.header);
        this.widget.append(&this.list);
        if !title.is_empty() {
            this.widget
                .update_relation(&[gtk::accessible::Relation::LabelledBy(&[this.title.upcast_ref()])]);
        }
        this.show_header();
        this
    }

    /// A row goes into the list; any other widget goes under it.
    pub fn add(&self, widget: &impl IsA<gtk::Widget>) {
        if widget.as_ref().is::<gtk::ListBoxRow>() {
            self.list.append(widget);
            self.list.set_visible(true);
        } else {
            self.widget.append(widget);
        }
    }

    pub fn remove(&self, widget: &impl IsA<gtk::Widget>) {
        if widget.as_ref().is::<gtk::ListBoxRow>() {
            self.list.remove(widget);
            self.list.set_visible(self.list.first_child().is_some());
        } else {
            self.widget.remove(widget);
        }
    }

    /// An empty title takes no space. It ends what [`Group::set_title_translated`] began: the title stays this
    /// one after a switch of language.
    pub fn set_title(&self, title: &str) {
        crate::i18n::unbind_slot(self.widget.upcast_ref(), "title");
        self.show_title(title);
    }

    fn show_title(&self, title: &str) {
        self.title.set_label(title);
        self.title.set_visible(!title.is_empty());
        if title.is_empty() {
            self.widget.reset_relation(gtk::AccessibleRelation::LabelledBy);
        } else {
            self.widget
                .update_relation(&[gtk::accessible::Relation::LabelledBy(&[self.title.upcast_ref()])]);
        }
        self.show_header();
    }

    /// Ends what [`Group::set_description_translated`] began, as [`Group::set_title`] does.
    pub fn set_description(&self, description: &str) {
        crate::i18n::unbind_slot(self.widget.upcast_ref(), "description");
        self.show_description(description);
    }

    fn show_description(&self, description: &str) {
        self.description.set_label(description);
        self.description.set_visible(!description.is_empty());
        self.show_header();
    }

    /// Makes `text`, translated, the title, now and after each switch of language, for as long as the group lives:
    /// a page relabels in place, and need not be built again. `text` is the English, a string literal as
    /// [`crate::tr()`]'s is. A later call replaces this one, and [`Group::set_title`] ends it.
    pub fn set_title_translated(&self, text: &str) {
        let group = self.weak();
        translated(self.widget.upcast_ref(), "title", text, move |title| {
            if let Some(group) = group() {
                group.show_title(title);
            }
        });
    }

    /// [`Group::set_title_translated`] for the description.
    pub fn set_description_translated(&self, text: &str) {
        let group = self.weak();
        translated(self.widget.upcast_ref(), "description", text, move |description| {
            if let Some(group) = group() {
                group.show_description(description);
            }
        });
    }

    /// The group again from its widgets, while they live: what a listener of the language holds, which must not keep
    /// them alive.
    fn weak(&self) -> impl Fn() -> Option<Group> + 'static {
        let (widget, list, header) = (self.widget.downgrade(), self.list.downgrade(), self.header.downgrade());
        let (title, description, suffix) = (
            self.title.downgrade(),
            self.description.downgrade(),
            self.suffix.downgrade(),
        );
        move || {
            Some(Group {
                widget: widget.upgrade()?,
                list: list.upgrade()?,
                header: header.upgrade()?,
                title: title.upgrade()?,
                description: description.upgrade()?,
                suffix: suffix.upgrade()?,
            })
        }
    }

    /// A widget at the end of the title's line: a button for the whole group.
    pub fn set_header_suffix(&self, widget: Option<&gtk::Widget>) {
        crate::clear(&self.suffix);
        if let Some(widget) = widget {
            self.suffix.append(widget);
        }
        self.suffix.set_visible(widget.is_some());
        self.show_header();
    }

    fn show_header(&self) {
        // Each part's own flag: `is_visible` asks after the header too, which is hidden while all of them are.
        self.header
            .set_visible(self.title.get_visible() || self.description.get_visible() || self.suffix.get_visible());
    }
}

/// A row with a title, a subtitle under it, and widgets before and after them (`adw::ActionRow`).
#[derive(Clone)]
pub struct Row {
    pub widget: gtk::ListBoxRow,
    prefixes: gtk::Box,
    text: gtk::Box,
    title: gtk::Label,
    subtitle: gtk::Label,
    suffixes: gtk::Box,
}

impl Row {
    /// An empty subtitle takes no space.
    pub fn new(title: &str, subtitle: &str) -> Self {
        let line = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .build()
        };
        let side = || {
            gtk::Box::builder()
                .css_classes(["row-side"])
                .valign(gtk::Align::Center)
                .visible(false)
                .build()
        };
        let this = Self {
            widget: gtk::ListBoxRow::builder()
                .css_classes(["om-row"])
                .activatable(false)
                .build(),
            prefixes: side(),
            text: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["row-text"])
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build(),
            title: line("row-title"),
            subtitle: line("row-subtitle"),
            suffixes: side(),
        };
        this.text.append(&this.title);
        this.text.append(&this.subtitle);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.append(&this.prefixes);
        content.append(&this.text);
        content.append(&this.suffixes);
        this.widget.set_child(Some(&content));
        this.widget.add_controller(arrows());
        this.set_title(title);
        this.set_subtitle(subtitle);
        this
    }

    /// A row that shows a value: the title is the small line that names it, and the subtitle the value (the
    /// `property` class of libadwaita).
    pub fn property(self) -> Self {
        self.widget.add_css_class("property");
        self
    }

    /// A widget before the title: an icon, an avatar.
    pub fn add_prefix(&self, widget: &impl IsA<gtk::Widget>) {
        self.prefixes.append(widget);
        self.prefixes.set_visible(true);
    }

    /// A widget at the end of the row, after those already there.
    pub fn add_suffix(&self, widget: &impl IsA<gtk::Widget>) {
        self.suffixes.append(widget);
        self.suffixes.set_visible(true);
    }

    /// Ends what [`Row::set_title_translated`] began: the title stays this one after a switch of language.
    pub fn set_title(&self, title: &str) {
        crate::i18n::unbind_slot(self.widget.upcast_ref(), "title");
        self.show_title(title);
    }

    fn show_title(&self, title: &str) {
        show_row_title(&self.widget, &self.title, title);
    }

    /// Ends what [`Row::set_subtitle_translated`] began, as [`Row::set_title`] does.
    pub fn set_subtitle(&self, subtitle: &str) {
        crate::i18n::unbind_slot(self.widget.upcast_ref(), "subtitle");
        self.show_subtitle(subtitle);
    }

    fn show_subtitle(&self, subtitle: &str) {
        show_row_subtitle(&self.widget, &self.subtitle, subtitle);
    }

    /// Makes `text`, translated, the title, now and after each switch of language, for as long as the row lives.
    /// `text` is the English, a string literal as [`crate::tr()`]'s is. A later call replaces this one, and
    /// [`Row::set_title`] ends it.
    pub fn set_title_translated(&self, text: &str) {
        self.bind_title(text);
    }

    /// [`Row::set_title_translated`] for the subtitle.
    pub fn set_subtitle_translated(&self, text: &str) {
        self.bind_subtitle(text);
    }

    fn bind_title(&self, text: &str) {
        let (widget, label) = (self.widget.downgrade(), self.title.downgrade());
        translated(self.widget.upcast_ref(), "title", text, move |title| {
            if let (Some(widget), Some(label)) = (widget.upgrade(), label.upgrade()) {
                show_row_title(&widget, &label, title);
            }
        });
    }

    fn bind_subtitle(&self, text: &str) {
        let (widget, label) = (self.widget.downgrade(), self.subtitle.downgrade());
        translated(self.widget.upcast_ref(), "subtitle", text, move |subtitle| {
            if let (Some(widget), Some(label)) = (widget.upgrade(), label.upgrade()) {
                show_row_subtitle(&widget, &label, subtitle);
            }
        });
    }

    /// Lets the subtitle be selected and copied: an address, a fingerprint.
    pub fn set_subtitle_selectable(&self, on: bool) {
        self.subtitle.set_selectable(on);
    }

    /// The most lines the subtitle takes before it ends in an ellipsis; 0 for as many as it needs.
    pub fn set_subtitle_lines(&self, lines: i32) {
        self.subtitle.set_lines(if lines > 0 { lines } else { -1 });
        self.subtitle.set_ellipsize(if lines > 0 {
            gtk::pango::EllipsizeMode::End
        } else {
            gtk::pango::EllipsizeMode::None
        });
    }

    /// Makes a click on the row, or Enter on it, go to `widget`: press a button, flip a switch, put the cursor in
    /// an entry.
    pub fn set_activatable_widget(&self, widget: &impl IsA<gtk::Widget>) {
        let widget = widget.as_ref().downgrade();
        self.connect_activated(move || {
            if let Some(widget) = widget.upgrade() {
                widget.mnemonic_activate(false);
            }
        });
    }

    /// Runs `f` when the row is clicked, or Enter or Space is pressed on it. The row becomes activatable.
    pub fn connect_activated(&self, f: impl Fn() + 'static) {
        self.widget.set_activatable(true);
        // A list box reports an activated row on the list; share one dispatcher per list for O(1) dispatch.
        let id = next_activation_id();
        let on_list: Rc<RefCell<Option<glib::WeakRef<gtk::ListBox>>>> = Rc::default();
        let f: Rc<dyn Fn()> = Rc::new(f);
        let row_key = self.widget.as_ptr() as usize;
        let unregister = {
            let on_list = on_list.clone();
            move || {
                if let Some(list) = on_list.take().and_then(|list| list.upgrade()) {
                    unregister_row_activated(&list, row_key, id);
                }
            }
        };
        let follow = {
            let on_list = on_list.clone();
            let unregister = unregister.clone();
            move |row: &gtk::ListBoxRow| {
                unregister();
                let Some(list) = row.parent().and_downcast::<gtk::ListBox>() else {
                    return;
                };
                register_row_activated(&list, row_key, id, f.clone());
                on_list.replace(Some(list.downgrade()));
            }
        };
        follow(&self.widget);
        self.widget.connect_parent_notify(follow);
        self.widget.connect_destroy(move |_| unregister());
    }

    /// A row whose control is where the keyboard stops, with a click anywhere on the row going to it. The row's title
    /// names the control and its subtitle describes it, as a screen reader on the control says them: by the labels,
    /// so that a new title or subtitle reaches it, and an empty, hidden subtitle adds nothing.
    fn carrying(self, control: &impl IsA<gtk::Widget>) -> Self {
        self.widget.set_focusable(false);
        self.set_activatable_widget(control);
        control.as_ref().update_relation(&[
            gtk::accessible::Relation::LabelledBy(&[self.title.upcast_ref()]),
            gtk::accessible::Relation::DescribedBy(&[self.subtitle.upcast_ref()]),
        ]);
        self
    }

    /// A row whose second line is a field: the title names it, in small.
    fn field(title: &str, field: &impl IsA<gtk::Widget>) -> Self {
        let row = Row::new(title, "");
        row.widget.add_css_class("entry-row");
        field.as_ref().set_hexpand(true);
        row.text.append(field);
        // The row is outlined while the keyboard is in the field: omui.css draws it by this class.
        let typing = gtk::EventControllerFocus::new();
        typing.connect_contains_focus_notify({
            let widget = row.widget.downgrade();
            move |typing| {
                if let Some(widget) = widget.upgrade() {
                    crate::set_class(&widget, "typing", typing.contains_focus());
                }
            }
        });
        field.as_ref().add_controller(typing);
        row.carrying(field)
    }
}

/// Up and Down, for a row: to the row before or after it, from the row or from a control in it. A list box's own
/// arrow keys go only to a row that takes the keyboard itself, and never out of the list or into a list inside it.
/// Past the last row the keyboard stays where it is.
fn arrows() -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(|keys, key, _, modifiers| {
        let down = match key {
            gdk::Key::Up | gdk::Key::KP_Up => false,
            gdk::Key::Down | gdk::Key::KP_Down => true,
            _ => return glib::Propagation::Proceed,
        };
        let held = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SHIFT_MASK;
        let row = keys.widget();
        let focus = row.as_ref().and_then(|row| row.root()).and_then(|root| root.focus());
        let list = row.as_ref().and_then(|row| row.parent()).and_downcast::<gtk::ListBox>();
        let (Some(row), Some(focus), Some(list)) = (row, focus, list) else {
            return glib::Propagation::Proceed;
        };
        // In a popover of the row's (an open drop-down) the arrows are the popover's. In a list that selects, they
        // are the list's: its selection goes with them.
        if modifiers.intersects(held)
            || focus.native() != row.native()
            || list.selection_mode() != gtk::SelectionMode::None
        {
            return glib::Propagation::Proceed;
        }
        // The outermost list: an expander's rows are in lists inside a row of it. Then, for a group's list, the
        // groups beside it.
        let mut within: gtk::Widget = list.upcast();
        while let Some(outer) = within
            .parent()
            .and_then(|parent| parent.ancestor(gtk::ListBox::static_type()))
        {
            within = outer;
        }
        if let Some(column) = within
            .parent()
            .filter(|group| group.has_css_class("group"))
            .and_then(|group| group.parent())
        {
            within = column;
        }
        let mut rows = Vec::new();
        rows_under(&within, &mut rows);
        let Some(at) = rows.iter().position(|other| *other == row) else {
            return glib::Propagation::Proceed;
        };
        // The row, or the control it carries. A disabled row takes neither, and is passed by.
        let take = |row: &gtk::Widget| row.grab_focus() || row.child_focus(gtk::DirectionType::TabForward);
        if down {
            rows[at + 1..].iter().any(take);
        } else {
            rows[..at].iter().rev().any(take);
        }
        glib::Propagation::Stop
    });
    keys
}

/// The rows on screen under `widget`, in order: an expander's own row, then the rows it shows while open.
fn rows_under(widget: &gtk::Widget, rows: &mut Vec<gtk::Widget>) {
    let mut child = widget.first_child();
    while let Some(next) = child {
        if next.is_mapped() {
            if next.is::<gtk::ListBoxRow>() && !next.has_css_class("expander-row") {
                rows.push(next.clone());
            } else {
                rows_under(&next, rows);
            }
        }
        child = next.next_sibling();
    }
}

/// A row to type one line in, named by `title` (`adw::EntryRow`).
pub fn entry_row(title: &str, text: &str) -> (Row, gtk::Entry) {
    let entry = gtk::Entry::builder().text(text).has_frame(false).build();
    (Row::field(title, &entry), entry)
}

/// A row to type a secret in, with a button that shows what was typed (`adw::PasswordEntryRow`).
pub fn password_row(title: &str) -> (Row, gtk::PasswordEntry) {
    let entry = gtk::PasswordEntry::new();
    let row = Row::field(title, &entry);
    // GTK's own peek icon comes from the desktop's icon theme, and nothing in CSS tells its two states apart.
    let peek = icons::icon_button(icons::name::SHOW, "");
    // What the button says follows what it would do, and the language.
    let name = |peek: &gtk::Button, shown: bool| {
        let says = if shown {
            tr("Hide the text")
        } else {
            tr("Show the text")
        };
        peek.set_tooltip_text(Some(&says));
        peek.update_property(&[gtk::accessible::Property::Label(&says)]);
    };
    // A password entry keeps its text in a `gtk::Text`, which is what hides it.
    let secret = |entry: &glib::WeakRef<gtk::PasswordEntry>| {
        entry
            .upgrade()
            .and_then(|entry| entry.delegate())
            .and_downcast::<gtk::Text>()
    };
    crate::i18n::bind(&peek, {
        let entry = entry.downgrade();
        move |peek| {
            name(peek, secret(&entry).is_some_and(|text| gtk::Text::is_visible(&text)));
        }
    });
    peek.set_valign(gtk::Align::Center);
    peek.connect_clicked({
        let entry = entry.downgrade();
        move |peek| {
            let Some(text) = secret(&entry) else { return };
            // On a `gtk::Text` this is whether its characters are shown, not the widget.
            let shown = !gtk::Text::is_visible(&text);
            text.set_visibility(shown);
            peek.set_icon_name(if shown { icons::name::HIDE } else { icons::name::SHOW });
            name(peek, shown);
        }
    });
    row.add_suffix(&peek);
    (row, entry)
}

/// A row with a switch at its end (`adw::SwitchRow`).
pub fn switch_row(title: &str, subtitle: &str, active: bool) -> (Row, gtk::Switch) {
    let switch = gtk::Switch::builder().active(active).valign(gtk::Align::Center).build();
    let row = Row::new(title, subtitle);
    row.add_suffix(&switch);
    (row.carrying(&switch), switch)
}

/// A row with a choice from `model` at its end (`adw::ComboRow`).
pub fn combo_row(title: &str, subtitle: &str, model: &gtk::StringList, selected: u32) -> (Row, gtk::DropDown) {
    let dropdown = gtk::DropDown::builder()
        .model(model)
        .selected(selected)
        .valign(gtk::Align::Center)
        .build();
    let row = Row::new(title, subtitle);
    row.add_suffix(&dropdown);
    (row.carrying(&dropdown), dropdown)
}

/// A row that opens to show more rows under it (`adw::ExpanderRow`).
pub struct ExpanderRow {
    pub widget: gtk::ListBoxRow,
    header: Row,
    arrow: gtk::Image,
    revealer: gtk::Revealer,
    rows: gtk::ListBox,
}

impl ExpanderRow {
    pub fn new(title: &str, subtitle: &str) -> Self {
        let this = Self {
            // The outer row only holds the two lists: the header is what is clicked and focused.
            widget: gtk::ListBoxRow::builder()
                .css_classes(["expander-row"])
                .activatable(false)
                .focusable(false)
                .build(),
            header: Row::new(title, subtitle),
            arrow: icons::icon(icons::name::FORWARD),
            revealer: gtk::Revealer::new(),
            rows: gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build(),
        };
        this.header.suffixes.append(&this.arrow);
        this.header.suffixes.set_visible(true);
        let header = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        header.append(&this.header.widget);
        this.revealer.set_child(Some(&this.rows));
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&header);
        content.append(&this.revealer);
        this.widget.set_child(Some(&content));
        this.set_expanded(false);
        this.widget.connect_state_flags_changed({
            let (arrow, revealer) = (this.arrow.downgrade(), this.revealer.downgrade());
            move |widget, _| {
                if let (Some(arrow), Some(revealer)) = (arrow.upgrade(), revealer.upgrade()) {
                    let icon = expander_icon(widget.upcast_ref(), revealer.reveals_child());
                    if arrow.icon_name().as_deref() != Some(icon) {
                        arrow.set_icon_name(Some(icon));
                    }
                }
            }
        });
        this.header.connect_activated({
            let (widget, arrow, revealer, header) = (
                this.widget.downgrade(),
                this.arrow.downgrade(),
                this.revealer.downgrade(),
                this.header.widget.downgrade(),
            );
            move || {
                if let (Some(widget), Some(arrow), Some(revealer), Some(header)) =
                    (widget.upgrade(), arrow.upgrade(), revealer.upgrade(), header.upgrade())
                {
                    expand(&widget, &header, &arrow, &revealer, !revealer.reveals_child());
                }
            }
        });
        this
    }

    /// A row under the header, shown while the row is expanded.
    pub fn add_row(&self, widget: &impl IsA<gtk::Widget>) {
        self.rows.append(widget);
    }

    pub fn add_prefix(&self, widget: &impl IsA<gtk::Widget>) {
        self.header.add_prefix(widget);
    }

    /// A widget at the end of the header, before the arrow.
    pub fn add_suffix(&self, widget: &impl IsA<gtk::Widget>) {
        widget.as_ref().insert_before(&self.header.suffixes, Some(&self.arrow));
    }

    pub fn set_expanded(&self, on: bool) {
        expand(&self.widget, &self.header.widget, &self.arrow, &self.revealer, on);
    }

    pub fn set_title(&self, title: &str) {
        self.header.set_title(title);
    }

    /// An empty subtitle takes no space.
    pub fn set_subtitle(&self, subtitle: &str) {
        self.header.set_subtitle(subtitle);
    }

    /// [`Row::set_title_translated`], for the header: the binding is the header row's, so that
    /// [`ExpanderRow::set_title`] ends it as [`Row::set_title`] does.
    pub fn set_title_translated(&self, text: &str) {
        self.header.bind_title(text);
    }

    /// [`Row::set_subtitle_translated`], for the header.
    pub fn set_subtitle_translated(&self, text: &str) {
        self.header.bind_subtitle(text);
    }
}

const ROW_ACTIVATED_KEY: &str = "omui-row-activated-map";

type ActivatedMap = Rc<RefCell<HashMap<usize, Vec<(u64, Rc<dyn Fn()>)>>>>;

thread_local! {
    static NEXT_ACTIVATION_ID: Cell<u64> = const { Cell::new(0) };
}

fn next_activation_id() -> u64 {
    NEXT_ACTIVATION_ID
        .try_with(|next| next.replace(next.get() + 1))
        .unwrap_or(u64::MAX)
}

fn register_row_activated(list: &gtk::ListBox, row_key: usize, id: u64, f: Rc<dyn Fn()>) {
    // SAFETY: `ROW_ACTIVATED_KEY` is private to this module and only ever holds `ActivatedMap`.
    let map = if let Some(existing) = unsafe { list.data::<ActivatedMap>(ROW_ACTIVATED_KEY) } {
        unsafe { existing.as_ref().clone() }
    } else {
        let map: ActivatedMap = Rc::default();
        unsafe { list.set_data(ROW_ACTIVATED_KEY, map.clone()) };
        let dispatch = map.clone();
        list.connect_row_activated(move |_, activated| {
            let key = activated.as_ptr() as usize;
            let handlers: Vec<Rc<dyn Fn()>> = dispatch
                .borrow()
                .get(&key)
                .map(|list| list.iter().map(|(_, f)| f.clone()).collect())
                .unwrap_or_default();
            for handler in handlers {
                handler();
            }
        });
        map
    };
    map.borrow_mut().entry(row_key).or_default().push((id, f));
}

fn unregister_row_activated(list: &gtk::ListBox, row_key: usize, id: u64) {
    // SAFETY: as in `register_row_activated`.
    let Some(existing) = (unsafe { list.data::<ActivatedMap>(ROW_ACTIVATED_KEY) }) else {
        return;
    };
    let map = unsafe { existing.as_ref().clone() };
    let mut entries = map.borrow_mut();
    if let Some(handlers) = entries.get_mut(&row_key) {
        handlers.retain(|(entry_id, _)| *entry_id != id);
        if handlers.is_empty() {
            entries.remove(&row_key);
        }
    }
}

fn show_row_title(widget: &gtk::ListBoxRow, label: &gtk::Label, title: &str) {
    if label.label().as_str() != title {
        label.set_label(title);
        widget.update_property(&[gtk::accessible::Property::Label(title)]);
    }
    let visible = !title.is_empty();
    if label.get_visible() != visible {
        label.set_visible(visible);
    }
}

fn show_row_subtitle(widget: &gtk::ListBoxRow, label: &gtk::Label, subtitle: &str) {
    if label.label().as_str() != subtitle {
        label.set_label(subtitle);
        widget.update_property(&[gtk::accessible::Property::Description(subtitle)]);
    }
    let visible = !subtitle.is_empty();
    if label.get_visible() != visible {
        label.set_visible(visible);
    }
}

/// Runs `set` with `text` translated, now and after each switch of language, for as long as `anchor` lives, as the
/// binding `slot` of `anchor`: a later call for the same slot replaces it rather than adding a listener beside it.
fn translated(anchor: &gtk::Widget, slot: &str, text: &str, set: impl Fn(&str) + 'static) {
    let text = text.to_owned();
    crate::i18n::bind_slot(anchor, slot, &[], move || set(&crate::i18n::translate(&text)));
}

fn expander_icon(widget: &gtk::Widget, expanded: bool) -> &'static str {
    if expanded {
        icons::name::DOWN
    } else if widget.direction() == gtk::TextDirection::Rtl {
        icons::name::BACK
    } else {
        icons::name::FORWARD
    }
}

fn expand(widget: &gtk::ListBoxRow, header: &gtk::ListBoxRow, arrow: &gtk::Image, revealer: &gtk::Revealer, on: bool) {
    revealer.set_reveal_child(on);
    crate::set_class(widget, "expanded", on);
    arrow.set_icon_name(Some(expander_icon(widget.upcast_ref(), on)));
    header.update_state(&[gtk::accessible::State::Expanded(Some(on))]);
}
