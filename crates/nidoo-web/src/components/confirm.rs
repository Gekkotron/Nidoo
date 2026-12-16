//! The inline "are you sure?" that replaces a card's controls before a door opens or a siren
//! rings (`ConfirmBar`), and the labelled delete question the sheets and menus ask
//! (`ConfirmDialog`).

use std::sync::atomic::{AtomicUsize, Ordering};

use leptos::prelude::*;

/// The entity whose card is asking "are you sure?", if any. Kept above the cards: a card is
/// rebuilt on every state echo, and a question held in the card would vanish with it.
#[derive(Clone, Copy)]
pub struct Confirming(RwSignal<Option<String>>);

impl Confirming {
    pub fn new() -> Self {
        Self(RwSignal::new(None))
    }

    /// Opens the question on `id`'s card, closing any other.
    pub fn ask(&self, id: &str) {
        self.0.set(Some(id.to_owned()));
    }

    /// True while `id`'s card is asking (tracked).
    pub fn is_asking(&self, id: &str) -> bool {
        self.0.with(|c| c.as_deref() == Some(id))
    }

    /// True while `id`'s card is asking, without tracking.
    pub fn is_asking_untracked(&self, id: &str) -> bool {
        self.0.with_untracked(|c| c.as_deref() == Some(id))
    }

    pub fn clear(&self) {
        self.0.set(None);
    }
}

impl Default for Confirming {
    fn default() -> Self {
        Self::new()
    }
}

#[component]
pub fn ConfirmBar(
    #[prop(into)] question: Signal<String>,
    #[prop(into)] yes: Signal<String>,
    on_yes: Callback<()>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let t = crate::i18n::devices::use_device_text();
    view! {
        <div class="confirm" role="group" aria-label=move || question.get()>
            <span class="confirm__question">{move || question.get()}</span>
            <span class="confirm__buttons">
                <button type="button" class="btn btn--compact" on:click=move |_| on_yes.run(())>
                    {move || yes.get()}
                </button>
                <button type="button" class="btn btn--compact" on:click=move |_| on_cancel.run(())>
                    {move || t(crate::i18n::devices::DeviceText::Cancel)}
                </button>
            </span>
        </div>
    }
}

/// A fresh DOM id for a dialog's prompt, so `aria-labelledby` never points at a twin.
pub fn next_prompt_id() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    format!("confirm-prompt-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// The inline destructive question: a `role="alertdialog"` named by its prompt, with a Cancel
/// and a danger button. It is not modal (it sits in the page, beside what it would remove), so
/// it carries no `aria-modal`. `class` is the layout hook for the host (a sheet panel, a menu).
#[component]
pub fn ConfirmDialog(
    /// Extra classes on the dialog, for the host's layout.
    #[prop(into)]
    class: String,
    /// Classes on the row holding Cancel and the confirm button.
    #[prop(into)]
    actions_class: String,
    /// The bold question, e.g. `Delete "Porch"?`; it names the dialog.
    #[prop(into)]
    prompt: Signal<String>,
    /// Cancel's label.
    #[prop(into)]
    cancel: Signal<String>,
    /// The confirming button's label.
    #[prop(into)]
    confirm: Signal<String>,
    on_confirm: Callback<()>,
    on_cancel: Callback<()>,
    /// Class of the paragraph holding the prompt and the note.
    #[prop(into, optional)]
    prompt_class: String,
    /// Disables the confirm button while its action runs.
    #[prop(into, optional)]
    busy: Signal<bool>,
    /// Takes focus when the host wants it on Cancel (a menu that opens on the question).
    #[prop(optional)]
    cancel_ref: Option<NodeRef<leptos::html::Button>>,
    /// What follows the prompt: the consequence, in a sentence.
    #[prop(optional)]
    children: Option<Children>,
) -> impl IntoView {
    let prompt_id = next_prompt_id();
    view! {
        <div class=class role="alertdialog" aria-labelledby=prompt_id.clone()>
            <p class=prompt_class>
                <strong id=prompt_id.clone()>{move || prompt.get()}</strong>
                {children.map(|c| view! { " " {c()} })}
            </p>
            <div class=actions_class>
                <button
                    type="button"
                    class="btn btn--ghost"
                    node_ref=cancel_ref.unwrap_or_default()
                    on:click=move |_| on_cancel.run(())
                >
                    {move || cancel.get()}
                </button>
                <button
                    type="button"
                    class="btn btn--danger"
                    disabled=move || busy.get()
                    on:click=move |_| on_confirm.run(())
                >
                    {move || confirm.get()}
                </button>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{Confirming, next_prompt_id};

    #[test]
    fn prompt_ids_are_unique() {
        assert_ne!(next_prompt_id(), next_prompt_id());
    }

    #[test]
    fn question_outlives_a_card_rebuild() {
        let confirming = Confirming::new();
        confirming.ask("gate");
        // A card rebuilt by a state echo reads the same context: the question is still open.
        let rebuilt = confirming;
        assert!(rebuilt.is_asking("gate"));
        assert!(!rebuilt.is_asking("siren"));
        rebuilt.ask("siren");
        assert!(!rebuilt.is_asking("gate"), "one question at a time");
        rebuilt.clear();
        assert!(!rebuilt.is_asking("siren"));
    }
}
