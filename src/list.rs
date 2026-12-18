// SPDX-License-Identifier: MIT
//! A thin, typed, zero-dependency virtualized list over `gio::ListStore`, `gtk::SignalListItemFactory`, and
//! `gtk::ListView`.
//!
//! Unlike `gtk::ListBox`, GTK creates widgets only for rows around the visible viewport and recycles them as the user
//! scrolls, keeping memory and filter/update cost O(viewport) even for thousands of items.

use std::{cell::RefCell, collections::HashMap, marker::PhantomData, rc::Rc};

use gtk::{gio, glib, prelude::*};

/// A virtualized list of `T` items backed by `gio::ListStore` and `gtk::ListView`.
///
/// Cloning a `VirtualList` clones its underlying GObject handles; all clones share the same store, selection, and
/// widget.
pub struct VirtualList<T: 'static> {
    /// The underlying `gtk::ListView` widget, ready to place inside a `gtk::ScrolledWindow`.
    pub widget: gtk::ListView,
    store: gio::ListStore,
    selection: Option<gtk::SingleSelection>,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for VirtualList<T> {
    fn clone(&self) -> Self {
        Self {
            widget: self.widget.clone(),
            store: self.store.clone(),
            selection: self.selection.clone(),
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> VirtualList<T> {
    /// Builds a single-selection virtual list (`autoselect = false`, `can_unselect = true`).
    ///
    /// `setup` builds one recycled row handle `R` together with its root widget `W`; GTK calls it only for as many
    /// rows as fit around the viewport. `bind` populates `R` from an item `&T` whenever GTK binds a recycled row to a
    /// list position.
    pub fn new<R, W>(setup: impl Fn() -> (R, W) + 'static, bind: impl Fn(&R, &T) + 'static) -> Self
    where
        R: 'static,
        W: IsA<gtk::Widget>,
    {
        Self::build(true, setup, bind, None::<fn(&R)>)
    }

    /// Like [`VirtualList::new`], with an `unbind` hook called whenever GTK detaches a recycled row from its item
    /// (for cancelling per-row async work or clearing transient state).
    pub fn with_unbind<R, W>(
        setup: impl Fn() -> (R, W) + 'static,
        bind: impl Fn(&R, &T) + 'static,
        unbind: impl Fn(&R) + 'static,
    ) -> Self
    where
        R: 'static,
        W: IsA<gtk::Widget>,
    {
        Self::build(true, setup, bind, Some(unbind))
    }

    /// Builds a virtual list without selection (`gtk::NoSelection`), for feeds or read-only lists.
    pub fn unselectable<R, W>(setup: impl Fn() -> (R, W) + 'static, bind: impl Fn(&R, &T) + 'static) -> Self
    where
        R: 'static,
        W: IsA<gtk::Widget>,
    {
        Self::build(false, setup, bind, None::<fn(&R)>)
    }

    /// Like [`VirtualList::unselectable`], with an `unbind` hook.
    pub fn unselectable_with_unbind<R, W>(
        setup: impl Fn() -> (R, W) + 'static,
        bind: impl Fn(&R, &T) + 'static,
        unbind: impl Fn(&R) + 'static,
    ) -> Self
    where
        R: 'static,
        W: IsA<gtk::Widget>,
    {
        Self::build(false, setup, bind, Some(unbind))
    }

    fn build<R, W>(
        selectable: bool,
        setup: impl Fn() -> (R, W) + 'static,
        bind: impl Fn(&R, &T) + 'static,
        unbind: Option<impl Fn(&R) + 'static>,
    ) -> Self
    where
        R: 'static,
        W: IsA<gtk::Widget>,
    {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let pool: Rc<RefCell<HashMap<usize, Rc<R>>>> = Rc::default();
        let factory = gtk::SignalListItemFactory::new();

        factory.connect_setup({
            let pool = pool.clone();
            move |_, object| {
                let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let (row, root) = setup();
                pool.borrow_mut().insert(list_item.as_ptr() as usize, Rc::new(row));
                list_item.set_child(Some(root.as_ref()));
            }
        });

        factory.connect_bind({
            let pool = pool.clone();
            move |_, object| {
                let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let Some(boxed) = list_item.item().and_downcast::<glib::BoxedAnyObject>() else {
                    return;
                };
                let row = pool.borrow().get(&(list_item.as_ptr() as usize)).cloned();
                if let Some(row) = row {
                    let item = boxed.borrow::<T>();
                    bind(&row, &item);
                }
            }
        });

        if let Some(unbind) = unbind {
            let pool = pool.clone();
            factory.connect_unbind(move |_, object| {
                let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let row = pool.borrow().get(&(list_item.as_ptr() as usize)).cloned();
                if let Some(row) = row {
                    unbind(&row);
                }
            });
        }

        factory.connect_teardown(move |_, object| {
            let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let removed = pool.borrow_mut().remove(&(list_item.as_ptr() as usize));
            list_item.set_child(gtk::Widget::NONE);
            drop(removed);
        });

        let (selection, model): (Option<gtk::SingleSelection>, gtk::SelectionModel) = if selectable {
            let selection = gtk::SingleSelection::builder()
                .model(&store)
                .autoselect(false)
                .can_unselect(true)
                .selected(gtk::INVALID_LIST_POSITION)
                .build();
            let model = selection.clone().upcast();
            (Some(selection), model)
        } else {
            (None, gtk::NoSelection::new(Some(store.clone())).upcast())
        };

        let widget = gtk::ListView::new(Some(model), Some(factory));
        Self {
            widget,
            store,
            selection,
            _marker: PhantomData,
        }
    }

    /// The backing `gio::ListStore` holding `glib::BoxedAnyObject`-wrapped items.
    pub fn store(&self) -> &gio::ListStore {
        &self.store
    }

    /// The `gtk::SingleSelection` model, or `None` for an [`VirtualList::unselectable`] list.
    pub fn selection(&self) -> Option<&gtk::SingleSelection> {
        self.selection.as_ref()
    }

    /// Number of items in the list.
    pub fn len(&self) -> u32 {
        self.store.n_items()
    }

    /// Whether the list has no items.
    pub fn is_empty(&self) -> bool {
        self.store.n_items() == 0
    }

    /// Appends one item to the end of the list.
    pub fn push(&self, item: T) {
        self.store.append(&glib::BoxedAnyObject::new(item));
    }

    /// Appends `items` to the end of the list in a single `items-changed` notification.
    pub fn extend(&self, items: impl IntoIterator<Item = T>) {
        let wrapped: Vec<glib::BoxedAnyObject> = items.into_iter().map(glib::BoxedAnyObject::new).collect();
        if !wrapped.is_empty() {
            self.store.splice(self.store.n_items(), 0, &wrapped);
        }
    }

    /// Replaces the entire list contents in a single `items-changed` notification.
    pub fn replace(&self, items: impl IntoIterator<Item = T>) {
        let wrapped: Vec<glib::BoxedAnyObject> = items.into_iter().map(glib::BoxedAnyObject::new).collect();
        self.store.splice(0, self.store.n_items(), &wrapped);
    }

    /// Removes `removals` items starting at `position` and inserts `additions` there in one notification.
    pub fn splice(&self, position: u32, removals: u32, additions: impl IntoIterator<Item = T>) {
        let wrapped: Vec<glib::BoxedAnyObject> = additions.into_iter().map(glib::BoxedAnyObject::new).collect();
        self.store.splice(position, removals, &wrapped);
    }

    /// Replaces the item at `position` in place (re-binding only that row) while preserving selection if `position`
    /// was selected. Returns `false` if out of bounds.
    pub fn set(&self, position: u32, item: T) -> bool {
        if position >= self.store.n_items() {
            return false;
        }
        let was_selected = self.selected_index() == Some(position);
        let _freeze = self
            .selection
            .as_ref()
            .filter(|_| was_selected)
            .map(ObjectExt::freeze_notify);
        self.store.splice(position, 1, &[glib::BoxedAnyObject::new(item)]);
        if was_selected && let Some(selection) = &self.selection {
            selection.set_selected(position);
        }
        true
    }

    /// Removes the item at `position`. Returns `false` if out of bounds.
    pub fn remove(&self, position: u32) -> bool {
        if position >= self.store.n_items() {
            return false;
        }
        self.store.remove(position);
        true
    }

    /// Removes all items from the list.
    pub fn clear(&self) {
        self.store.remove_all();
    }

    /// Borrows the item at `position` and passes it to `f`, returning `None` if out of bounds.
    pub fn with_item<R>(&self, position: u32, f: impl FnOnce(&T) -> R) -> Option<R> {
        let boxed = self.store.item(position)?.downcast::<glib::BoxedAnyObject>().ok()?;
        let item = boxed.borrow::<T>();
        Some(f(&item))
    }

    /// Clones the item at `position`, returning `None` if out of bounds.
    pub fn get(&self, position: u32) -> Option<T>
    where
        T: Clone,
    {
        self.with_item(position, Clone::clone)
    }

    /// The currently selected index, or `None` when nothing is selected or the list is unselectable.
    pub fn selected_index(&self) -> Option<u32> {
        let pos = self.selection.as_ref()?.selected();
        (pos != gtk::INVALID_LIST_POSITION).then_some(pos)
    }

    /// Borrows the currently selected item and passes it to `f`.
    pub fn with_selected<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        let boxed = self
            .selection
            .as_ref()?
            .selected_item()?
            .downcast::<glib::BoxedAnyObject>()
            .ok()?;
        let item = boxed.borrow::<T>();
        Some(f(&item))
    }

    /// Clones the currently selected item.
    pub fn selected(&self) -> Option<T>
    where
        T: Clone,
    {
        self.with_selected(Clone::clone)
    }

    /// Selects `position`, or clears the selection when `None`. No-op on an unselectable list.
    pub fn select(&self, position: Option<u32>) {
        if let Some(selection) = &self.selection {
            selection.set_selected(position.unwrap_or(gtk::INVALID_LIST_POSITION));
        }
    }

    /// Scrolls `position` into view with `flags`.
    pub fn scroll_to(&self, position: u32, flags: gtk::ListScrollFlags) {
        if position < self.store.n_items() {
            self.widget.scroll_to(position, flags, None);
        }
    }

    /// Whether a single click activates rows (as opposed to double click / Enter).
    pub fn set_single_click_activate(&self, on: bool) {
        self.widget.set_single_click_activate(on);
    }

    /// Runs `f` whenever the selected item changes (including when the selected item is replaced in place or cleared).
    /// No-op on an unselectable list.
    pub fn connect_selected(&self, f: impl Fn(Option<(u32, &T)>) + 'static) {
        let Some(selection) = &self.selection else {
            return;
        };
        selection.connect_selected_item_notify(move |selection| {
            let pos = selection.selected();
            if pos != gtk::INVALID_LIST_POSITION
                && let Some(boxed) = selection.selected_item().and_downcast::<glib::BoxedAnyObject>()
            {
                let item = boxed.borrow::<T>();
                f(Some((pos, &item)));
            } else {
                f(None);
            }
        });
    }

    /// Runs `f` when a row is activated (clicked with single-click activate, double-clicked, or Enter/Space).
    pub fn connect_activated(&self, f: impl Fn(u32, &T) + 'static) {
        let store = self.store.clone();
        self.widget.connect_activate(move |_, position| {
            if let Some(boxed) = store.item(position).and_downcast::<glib::BoxedAnyObject>() {
                let item = boxed.borrow::<T>();
                f(position, &item);
            }
        });
    }
}
