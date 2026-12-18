//! Dashboard edit mode: draft/baseline state plus the pencil / Discard / Save toolbar.

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_core::dashboard::{
    Cell, Dashboard, Span, Widget, allowed_spans, append_widget, layout, move_widget, resize_widget,
};

use crate::api;
use crate::house::House;
use crate::i18n::{DashText, Lang, dash_text, use_lang};
use crate::icons::{CHECK, GEAR, PENCIL, PLUS, REDO, UNDO, X_MARK};

/// Reactive state for the edit mode: active flag, the editable draft, and the saved baseline
/// for Discard. House never gets one of these.
#[derive(Clone, Copy)]
pub struct EditState {
    pub active: RwSignal<bool>,
    pub draft: RwSignal<Dashboard>,
    /// Last-saved baseline; Save replaces it with the hub's reply.
    pub original: RwSignal<Dashboard>,
    /// Index of the widget whose config sheet is open.
    pub selected_widget: RwSignal<Option<usize>>,
    pub settings_open: RwSignal<bool>,
    /// The id of the widget just added from the library, which glows for a moment.
    pub fresh: RwSignal<Option<String>>,
    /// The widget library drawer is open. Only screens too narrow to hold the library beside a
    /// full-size grid use it; wide screens always show the library and phones keep it docked.
    pub library_open: RwSignal<bool>,
    /// A copy made with the settings sheet's Duplicate is being saved. It lives here, not in the
    /// sheet, so closing and reopening the sheet mid-save cannot make a second copy.
    pub duplicating: RwSignal<bool>,
    /// Earlier drafts, oldest first, for Undo. Cleared by Save and Discard.
    undo: RwSignal<Vec<Dashboard>>,
    /// Drafts Undo stepped back from, for Redo; cleared by the next edit.
    redo: RwSignal<Vec<Dashboard>>,
    /// The field being typed in, so a run of keystrokes is one undo step.
    typing: RwSignal<Option<&'static str>>,
}

/// The most undo steps kept.
const UNDO_DEPTH: usize = 100;

impl EditState {
    pub fn new(initial: Dashboard, active: bool) -> Self {
        Self {
            active: RwSignal::new(active),
            draft: RwSignal::new(initial.clone()),
            original: RwSignal::new(initial),
            selected_widget: RwSignal::new(None),
            settings_open: RwSignal::new(false),
            fresh: RwSignal::new(None),
            library_open: RwSignal::new(false),
            duplicating: RwSignal::new(false),
            undo: RwSignal::new(Vec::new()),
            redo: RwSignal::new(Vec::new()),
            typing: RwSignal::new(None),
        }
    }

    /// Applies `change` to the draft and returns what the draft was before, or `None`, leaving
    /// the draft as it was, when the change left it the same.
    fn apply(&self, change: impl FnOnce(&mut Dashboard)) -> Option<Dashboard> {
        let before = self.draft.get_untracked();
        let mut after = before.clone();
        change(&mut after);
        if after == before {
            return None;
        }
        self.draft.set(after);
        Some(before)
    }

    /// Pushes `before` onto the undo stack; what was undone is forgotten.
    fn record(&self, before: Dashboard) {
        self.undo.update(|u| {
            u.push(before);
            if u.len() > UNDO_DEPTH {
                u.remove(0);
            }
        });
        self.redo.update(Vec::clear);
    }

    /// Changes the draft as one undo step. A change that leaves the draft the same (a widget
    /// dropped back on its own cell, a select set to its value) is no step and keeps Redo.
    pub fn edit(&self, change: impl FnOnce(&mut Dashboard)) {
        if let Some(before) = self.apply(change) {
            self.typing.set(None);
            self.record(before);
        }
    }

    /// Changes the draft while typing in the field `field`: a run of calls with the same
    /// `field`, with no other edit and no sheet opened or closed between them, is one undo step.
    pub fn edit_typing(&self, field: &'static str, change: impl FnOnce(&mut Dashboard)) {
        let Some(before) = self.apply(change) else {
            return;
        };
        if self.typing.get_untracked() != Some(field) {
            self.record(before);
            self.typing.set(Some(field));
        }
    }

    /// Opens the config sheet of widget `index`, or closes it with `None`. A typing run ends
    /// here, so titles typed in two widgets' sheets are two undo steps.
    pub fn select_widget(&self, index: Option<usize>) {
        self.typing.set(None);
        self.selected_widget.set(index);
    }

    /// Opens or closes the dashboard settings sheet, ending a typing run.
    pub fn set_settings_open(&self, open: bool) {
        self.typing.set(None);
        self.settings_open.set(open);
    }

    pub fn can_undo(&self) -> bool {
        self.undo.with(|u| !u.is_empty())
    }

    pub fn can_redo(&self) -> bool {
        self.redo.with(|r| !r.is_empty())
    }

    /// Steps the draft back to before the last edit.
    pub fn undo(&self) {
        let Some(prev) = self.undo.try_update(Vec::pop).flatten() else {
            return;
        };
        self.step(prev, &self.redo);
    }

    /// Redoes what Undo stepped back from.
    pub fn redo(&self) {
        let Some(next) = self.redo.try_update(Vec::pop).flatten() else {
            return;
        };
        self.step(next, &self.undo);
    }

    /// Moves to `to`, leaving the draft as it was on `stack`.
    fn step(&self, to: Dashboard, stack: &RwSignal<Vec<Dashboard>>) {
        let now = self.draft.get_untracked();
        stack.update(|s| s.push(now));
        self.typing.set(None);
        // A sheet may be open on a widget the step removes.
        self.selected_widget.set(None);
        self.draft.set(to);
    }

    fn forget_history(&self) {
        self.undo.update(Vec::clear);
        self.redo.update(Vec::clear);
        self.typing.set(None);
    }

    pub fn dirty(&self) -> Memo<bool> {
        let draft = self.draft;
        let original = self.original;
        Memo::new(move |_| draft.get() != original.get())
    }

    /// Moves widget `index` so its top-left corner is on cell `to`; see [`move_widget`]. The
    /// list order is left alone, so an open config sheet keeps its widget.
    /// A drop that leaves every widget on its cell is no edit, even on a layout not pinned yet.
    pub fn move_to(&self, index: usize, to: Cell) {
        let moves = self.draft.with_untracked(|d| {
            let mut moved = d.widgets.clone();
            move_widget(&mut moved, index, to);
            layout(&moved) != layout(&d.widgets)
        });
        if moves {
            self.edit(|d| move_widget(&mut d.widgets, index, to));
        }
    }

    /// Sets widget `index` to `span`; what it now covers moves down (see [`resize_widget`]).
    pub fn resize(&self, index: usize, span: Span) {
        self.edit(|d| resize_widget(&mut d.widgets, index, span));
    }

    /// Advances widget `index` to the next span its kind allows, wrapping around, so the
    /// editor can never produce a span the hub would reject.
    pub fn cycle_span(&self, index: usize) {
        let next = self.draft.with_untracked(|d| {
            d.widgets.get(index).map(|w| {
                let allowed = allowed_spans(w.kind);
                let cur = allowed.iter().position(|s| *s == w.span).unwrap_or(0);
                allowed[(cur + 1) % allowed.len()]
            })
        });
        if let Some(span) = next {
            self.resize(index, span);
        }
    }

    /// Leaves edit mode, closing the widget and dashboard sheets and the library drawer.
    pub fn close(&self) {
        self.active.set(false);
        self.library_open.set(false);
        self.select_widget(None);
        self.set_settings_open(false);
    }

    pub fn discard(&self) {
        self.selected_widget.set(None);
        self.forget_history();
        self.draft.set(self.original.get_untracked());
    }

    /// Takes the hub's reply to a Save of `sent`. Edits made while the request was in flight
    /// stay in the draft, still unsaved, and the edit goes on; otherwise the reply becomes the
    /// draft and the save ends the edit (the widget library and any open sheet close with it).
    pub fn saved(&self, sent: &Dashboard, saved: Dashboard) {
        self.original.set(saved.clone());
        if self.draft.with_untracked(|d| d == sent) {
            self.draft.set(saved);
            self.forget_history();
            self.close();
        }
    }

    /// Takes a copy refetched from the hub when nothing is being edited here; a copy that
    /// arrives mid-edit waits in the house list for the next call.
    pub fn adopt(&self, fresh: &Dashboard) {
        let original = self.original.get_untracked();
        let idle = !self.active.get_untracked() && self.draft.with_untracked(|d| *d == original);
        if idle && original != *fresh {
            self.original.set(fresh.clone());
            self.forget_history();
            self.draft.set(fresh.clone());
        }
    }
}

/// The pencil's accessible name; it says so when switching edit mode off left an unsaved draft.
fn pencil_label(lang: Lang, active: bool, dirty: bool) -> &'static str {
    dash_text(
        lang,
        if dirty && !active {
            DashText::ToggleEditUnsaved
        } else {
            DashText::ToggleEdit
        },
    )
}

/// What a key press asks of the undo history.
#[derive(Debug, PartialEq, Eq)]
enum UndoKey {
    Undo,
    Redo,
}

/// Ctrl/Cmd+Z undoes, Ctrl/Cmd+Shift+Z and Ctrl/Cmd+Y redo.
fn undo_key(key: &str, modifier: bool, shift: bool) -> Option<UndoKey> {
    if !modifier {
        return None;
    }
    match (key.to_ascii_lowercase().as_str(), shift) {
        ("z", false) => Some(UndoKey::Undo),
        ("z", true) | ("y", false) => Some(UndoKey::Redo),
        _ => None,
    }
}

/// How long a widget added from the library glows.
#[cfg(target_arch = "wasm32")]
const FRESH_MS: u32 = 1200;

/// Marks widget `id` as just added, and unmarks it after [`FRESH_MS`] unless another widget
/// took the mark meanwhile.
#[cfg(target_arch = "wasm32")]
fn flash(fresh: RwSignal<Option<String>>, id: String) {
    fresh.set(Some(id.clone()));
    gloo_timers::callback::Timeout::new(FRESH_MS, move || {
        if fresh.try_get_untracked().flatten().as_deref() == Some(id.as_str()) {
            fresh.try_set(None);
        }
    })
    .forget();
}

/// Adds a picked widget after the last one on the grid and marks it fresh; the hub validates
/// it on Save.
pub fn add_widget_handler(state: EditState) -> Callback<Widget> {
    Callback::new(move |widget: Widget| {
        let id = widget.id.clone();
        state.edit(|d| append_widget(&mut d.widgets, widget));
        #[cfg(target_arch = "wasm32")]
        flash(state.fresh, id);
        #[cfg(not(target_arch = "wasm32"))]
        state.fresh.set(Some(id));
    })
}

/// The pencil / Discard / Save bar shown on authored dashboards. Pencil toggles edit mode and
/// lights amber when on; in edit mode a gear opens the dashboard settings sheet, and Discard /
/// Save book-end the row with Save as the primary action.
#[component]
pub fn EditToolbar(state: EditState) -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let dirty = state.dirty();
    // True while a Save request is in flight; blocks a second PUT and a Discard mid-save.
    let saving = RwSignal::new(false);
    // Ctrl/Cmd+Z undoes, plus Shift (or Ctrl+Y) redoes, while editing and not typing in a
    // field, where the browser's own undo belongs to the text.
    let keys = window_event_listener(ev::keydown, move |event| {
        if event.default_prevented()
            || !state.active.try_get_untracked().unwrap_or(false)
            || crate::shell::typing(&event)
        {
            return;
        }
        match undo_key(
            &event.key(),
            event.ctrl_key() || event.meta_key(),
            event.shift_key(),
        ) {
            Some(UndoKey::Undo) => state.undo(),
            Some(UndoKey::Redo) => state.redo(),
            None => return,
        }
        event.prevent_default();
    });
    on_cleanup(move || keys.remove());
    view! {
        <div class="dashboard-edit-toolbar">
            <button
                type="button"
                class="btn btn--round dashboard-edit-toolbar__pencil"
                class:btn--active=move || state.active.get()
                class:dashboard-edit-toolbar__pencil--dirty=move || {
                    !state.active.get() && dirty.get()
                }
                aria-label=move || pencil_label(lang(), state.active.get(), dirty.get())
                aria-pressed=move || state.active.get().to_string()
                on:click=move |_| {
                    if state.active.get_untracked() {
                        state.close();
                    } else {
                        state.active.set(true);
                    }
                }
            >
                <span class="btn__glyph" inner_html=PENCIL></span>
            </button>
            <Show when=move || state.active.get()>
                <button
                    type="button"
                    class="btn btn--round dashboard-edit-toolbar__gear"
                    aria-label=move || dash_text(lang(), DashText::DashboardSettings)
                    on:click=move |_| state.set_settings_open(!state.settings_open.get_untracked())
                >
                    <span class="btn__glyph" inner_html=GEAR></span>
                </button>
                // Opens the library drawer where the library cannot sit beside the grid.
                <button
                    type="button"
                    class="btn btn--with-icon dashboard-edit-toolbar__add"
                    class:btn--active=move || state.library_open.get()
                    aria-expanded=move || state.library_open.get().to_string()
                    on:click=move |_| state.library_open.update(|o| *o = !*o)
                >
                    <span class="btn__glyph" inner_html=PLUS></span>
                    {move || dash_text(lang(), DashText::Widget)}
                </button>
                <button
                    type="button"
                    class="btn btn--round dashboard-edit-toolbar__undo"
                    aria-label=move || dash_text(lang(), DashText::Undo)
                    title=move || dash_text(lang(), DashText::Undo)
                    on:click=move |_| state.undo()
                    disabled=move || !state.can_undo() || saving.get()
                >
                    <span class="btn__glyph" inner_html=UNDO></span>
                </button>
                <button
                    type="button"
                    class="btn btn--round dashboard-edit-toolbar__redo"
                    aria-label=move || dash_text(lang(), DashText::Redo)
                    title=move || dash_text(lang(), DashText::Redo)
                    on:click=move |_| state.redo()
                    disabled=move || !state.can_redo() || saving.get()
                >
                    <span class="btn__glyph" inner_html=REDO></span>
                </button>
                <button
                    type="button"
                    class="btn btn--with-icon dashboard-edit-toolbar__discard"
                    on:click=move |_| state.discard()
                    disabled=move || !dirty.get() || saving.get()
                >
                    <span class="btn__glyph" inner_html=X_MARK></span>
                    {move || dash_text(lang(), DashText::Discard)}
                </button>
                <button
                    type="button"
                    class="btn btn--with-icon btn--primary dashboard-edit-toolbar__save"
                    on:click=move |_| {
                        if saving.get_untracked() {
                            return;
                        }
                        saving.set(true);
                        let d = state.draft.get_untracked();
                        spawn_local(async move {
                            if let Ok(saved) = api::put_dashboard(&d).await {
                                state.saved(&d, saved.clone());
                                house.store_dashboard(saved);
                            }
                            saving.set(false);
                        });
                    }
                    disabled=move || !dirty.get() || saving.get()
                >
                    <span class="btn__glyph" inner_html=CHECK></span>
                    {move || dash_text(lang(), DashText::Save)}
                </button>
            </Show>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nidoo_core::dashboard::{Span, Widget, WidgetConfig, WidgetKind};

    fn widget(id: &str, kind: WidgetKind, span: Span) -> Widget {
        Widget {
            id: id.into(),
            kind,
            span,
            config: WidgetConfig::Entity {
                entity_id: "light.a".into(),
                title: None,
            },
            pos: None,
        }
    }

    fn state(widgets: Vec<Widget>) -> EditState {
        EditState::new(
            Dashboard {
                id: "d".into(),
                name: "D".into(),
                order: 0,
                widgets,
                show_header: false,
            },
            true,
        )
    }

    #[test]
    fn dirty_memo_true_after_a_move_that_keeps_the_list_order() {
        let s = state(vec![
            widget("a", WidgetKind::Light, Span::X1x1),
            widget("b", WidgetKind::Light, Span::X1x1),
        ]);
        let dirty = s.dirty();
        assert!(!dirty.get());
        s.move_to(1, Cell { row: 1, col: 0 });
        assert!(dirty.get());
        let d = s.draft.get();
        assert_eq!(d.widgets[1].id, "b");
        assert_eq!(d.widgets[1].pos, Some(Cell { row: 1, col: 0 }));
        assert_eq!(d.widgets[0].pos, Some(Cell { row: 0, col: 0 }));
    }

    #[test]
    fn close_leaves_edit_mode_and_closes_the_sheets() {
        let s = state(vec![widget("a", WidgetKind::Light, Span::X1x1)]);
        s.selected_widget.set(Some(0));
        s.settings_open.set(true);
        s.close();
        assert!(!s.active.get());
        assert_eq!(s.selected_widget.get(), None);
        assert!(!s.settings_open.get());
    }

    #[test]
    fn a_save_reply_becomes_the_draft_and_ends_the_edit() {
        let s = state(vec![widget("a", WidgetKind::Light, Span::X1x1)]);
        s.cycle_span(0);
        let sent = s.draft.get();
        let mut reply = sent.clone();
        reply.name = "From hub".into();
        s.saved(&sent, reply.clone());
        assert_eq!(s.original.get(), reply);
        assert_eq!(s.draft.get(), reply);
        assert!(!s.active.get());
    }

    #[test]
    fn edits_made_while_a_save_is_in_flight_survive_the_reply() {
        let s = state(vec![widget("a", WidgetKind::Light, Span::X1x1)]);
        s.cycle_span(0);
        let sent = s.draft.get();
        s.selected_widget.set(Some(0));
        // Edited after the PUT went out.
        s.cycle_span(0);
        let edited = s.draft.get();
        s.saved(&sent, sent.clone());
        assert_eq!(s.original.get(), sent);
        assert_eq!(s.draft.get(), edited);
        assert!(s.dirty().get());
        assert!(s.active.get());
        assert_eq!(s.selected_widget.get(), Some(0));
    }

    #[test]
    fn a_refetched_copy_is_adopted_only_when_idle() {
        let s = state(vec![widget("a", WidgetKind::Light, Span::X1x1)]);
        let mut fresh = s.original.get();
        fresh.name = "Elsewhere".into();

        // Editing: held back.
        s.adopt(&fresh);
        assert_eq!(s.draft.get().name, "D");

        // Not editing, but an unsaved draft is left: still held back.
        s.cycle_span(0);
        s.close();
        s.adopt(&fresh);
        assert_ne!(s.original.get(), fresh);

        // Draft discarded: taken.
        s.discard();
        s.adopt(&fresh);
        assert_eq!(s.original.get(), fresh);
        assert_eq!(s.draft.get(), fresh);
    }

    #[test]
    fn pencil_label_flags_unsaved_changes_only_when_inactive() {
        assert_eq!(
            pencil_label(Lang::En, false, true),
            "Toggle edit mode (unsaved changes)"
        );
        assert_eq!(pencil_label(Lang::En, true, true), "Toggle edit mode");
        assert_eq!(pencil_label(Lang::En, false, false), "Toggle edit mode");
    }

    #[test]
    fn resize_cycles_only_allowed_spans_for_kind() {
        let s = state(vec![widget("a", WidgetKind::Light, Span::X1x1)]);
        s.cycle_span(0);
        assert_eq!(s.draft.get().widgets[0].span, Span::X2x1);
        s.cycle_span(0);
        assert_eq!(s.draft.get().widgets[0].span, Span::X1x1);
    }

    #[test]
    fn undo_steps_back_through_edits_and_redo_forward() {
        let s = state(vec![widget("a", WidgetKind::Light, Span::X1x1)]);
        assert!(!s.can_undo() && !s.can_redo());
        s.cycle_span(0);
        s.edit(|d| d.name = "Two".into());
        assert!(s.can_undo());
        s.undo();
        assert_eq!(s.draft.get().name, "D");
        assert_eq!(s.draft.get().widgets[0].span, Span::X2x1);
        s.undo();
        assert_eq!(s.draft.get().widgets[0].span, Span::X1x1);
        assert!(!s.can_undo());
        s.redo();
        s.redo();
        assert_eq!(s.draft.get().name, "Two");
        assert!(!s.can_redo());
    }

    #[test]
    fn a_new_edit_forgets_what_was_undone() {
        let s = state(vec![widget("a", WidgetKind::Light, Span::X1x1)]);
        s.edit(|d| d.name = "One".into());
        s.undo();
        assert!(s.can_redo());
        s.edit(|d| d.name = "Other".into());
        assert!(!s.can_redo());
    }

    #[test]
    fn typing_in_one_field_is_one_undo_step() {
        let s = state(vec![]);
        for name in ["N", "Ne", "New"] {
            s.edit_typing("name", |d| d.name = name.into());
        }
        s.undo();
        assert_eq!(s.draft.get().name, "D");
        assert!(!s.can_undo());
        // Another edit in between starts a new step.
        s.redo();
        s.edit(|d| d.show_header = true);
        s.edit_typing("name", |d| d.name = "X".into());
        s.undo();
        assert_eq!(s.draft.get().name, "New");
    }

    #[test]
    fn undo_can_remove_a_widget_the_sheet_is_open_on() {
        let s = state(vec![]);
        s.edit(|d| d.widgets.push(widget("a", WidgetKind::Light, Span::X1x1)));
        s.selected_widget.set(Some(0));
        s.undo();
        assert!(s.draft.get().widgets.is_empty());
        assert_eq!(s.selected_widget.get(), None);
    }

    #[test]
    fn the_history_is_bounded() {
        let s = state(vec![]);
        for i in 0..(UNDO_DEPTH + 20) {
            s.edit(|d| d.name = i.to_string());
        }
        let mut steps = 0;
        while s.can_undo() {
            s.undo();
            steps += 1;
        }
        assert_eq!(steps, UNDO_DEPTH);
    }

    #[test]
    fn discard_and_save_clear_the_history() {
        let s = state(vec![]);
        s.edit(|d| d.name = "One".into());
        s.discard();
        assert!(!s.can_undo() && !s.can_redo());
        assert_eq!(s.draft.get().name, "D");

        s.edit(|d| d.name = "Two".into());
        let sent = s.draft.get();
        s.saved(&sent, sent.clone());
        assert!(!s.can_undo());
    }

    #[test]
    fn undo_keys() {
        assert_eq!(undo_key("z", true, false), Some(UndoKey::Undo));
        assert_eq!(undo_key("Z", true, true), Some(UndoKey::Redo));
        assert_eq!(undo_key("y", true, false), Some(UndoKey::Redo));
        assert_eq!(undo_key("z", false, false), None);
        assert_eq!(undo_key("a", true, false), None);
    }

    #[test]
    fn a_change_that_changes_nothing_is_no_undo_step() {
        let s = state(vec![widget("a", WidgetKind::Light, Span::X1x1)]);
        s.edit(|d| d.name = "D".into());
        s.move_to(0, Cell { row: 0, col: 0 });
        assert!(!s.can_undo());
        // Nor does it forget what was undone.
        s.edit(|d| d.name = "One".into());
        s.undo();
        s.edit(|d| d.show_header = false);
        assert!(s.can_redo());
        s.edit_typing("name", |d| d.name = "D".into());
        assert!(s.can_redo());
    }

    #[test]
    fn typing_in_another_widget_sheet_is_a_new_undo_step() {
        let s = state(vec![
            widget("a", WidgetKind::Light, Span::X1x1),
            widget("b", WidgetKind::Light, Span::X1x1),
        ]);
        s.select_widget(Some(0));
        s.edit_typing("title", |d| d.name = "A".into());
        s.select_widget(None);
        s.select_widget(Some(1));
        s.edit_typing("title", |d| d.show_header = true);
        s.undo();
        let d = s.draft.get();
        assert_eq!(d.name, "A");
        assert!(!d.show_header);
    }

    #[test]
    fn closing_and_reopening_the_settings_sheet_ends_the_typing_run() {
        let s = state(vec![]);
        s.set_settings_open(true);
        s.edit_typing("name", |d| d.name = "One".into());
        s.set_settings_open(false);
        s.set_settings_open(true);
        s.edit_typing("name", |d| d.name = "Two".into());
        s.undo();
        assert_eq!(s.draft.get().name, "One");
    }
}
