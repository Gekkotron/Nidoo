//! The Home room heading. Its pencil opens the room's edit mode (see `RoomSection`): the name
//! turns into a field, saved with the card order by one Save. A real room also gets Move up,
//! Move down and Delete room there; those write at once.

use leptos::prelude::*;

use crate::components::confirm::ConfirmBar;
use crate::i18n::devices::{DeviceText, use_device_text};
use crate::icons;

/// The heading's edit mode, owned by the room section, which also arranges the cards.
#[derive(Clone, Copy)]
pub struct RoomEdit {
    pub editing: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    /// The name being typed.
    pub draft: RwSignal<String>,
    /// Opens the edit mode with the room's current name and card order.
    pub start: Callback<()>,
    pub save: Callback<()>,
    pub cancel: Callback<()>,
    /// The room's own actions; `None` for Unassigned, which is not a room of its own.
    pub room: Option<RoomActions>,
}

/// Moving the room among the rooms and deleting it, offered in edit mode.
#[derive(Clone, Copy)]
pub struct RoomActions {
    pub can_move_up: Signal<bool>,
    pub can_move_down: Signal<bool>,
    /// Moves the room one place up (`-1`) or down (`1`).
    pub move_by: Callback<isize>,
    /// False while the room holds devices.
    pub can_delete: Signal<bool>,
    pub delete: Callback<()>,
}

/// The room heading. `id` is `None` for a chip that is not a room (Favorites, Unassigned): it
/// has no name field. `edit` is `None` where nothing can be edited (Favorites): no pencil.
#[component]
pub fn RoomTitle(
    #[prop(into)] id: Signal<Option<String>>,
    #[prop(into)] name: Signal<String>,
    edit: Option<RoomEdit>,
) -> impl IntoView {
    let t = use_device_text();
    let input = NodeRef::<leptos::html::Input>::new();
    let editing = move || edit.is_some_and(|e| e.editing.get());

    Effect::new(move |_| {
        if editing()
            && let Some(input) = input.get()
        {
            let _ = input.focus();
            input.select();
        }
    });

    let start = move |_| {
        if let Some(e) = edit {
            e.start.run(());
        }
    };
    let busy = move || edit.is_some_and(|e| e.busy.get());
    let room = edit.and_then(|e| e.room);
    // Delete room asks first; the question replaces the room's buttons.
    let confirming = RwSignal::new(false);
    Effect::new(move |_| {
        if !editing() {
            confirming.set(false);
        }
    });
    let cancel = move || {
        if let Some(e) = edit {
            e.cancel.run(());
        }
    };

    view! {
        <Show
            when=editing
            fallback=move || {
                view! {
                    <div class="room__heading">
                        <h1 class="room__title">{move || name.get()}</h1>
                        <Show when=move || edit.is_some()>
                            <button
                                type="button"
                                class="btn btn--round btn--icon room__rename"
                                aria-label=move || t(DeviceText::EditRoom)
                                title=move || t(DeviceText::EditRoom)
                                on:click=start
                                inner_html=icons::PENCIL
                            ></button>
                        </Show>
                    </div>
                }
            }
        >
            <form
                class="room__heading room__form"
                on:submit=move |ev| {
                    ev.prevent_default();
                    if let Some(e) = edit {
                        e.save.run(());
                    }
                }
            >
                <Show
                    when=move || id.with(Option::is_some)
                    fallback=move || view! { <h1 class="room__title">{move || name.get()}</h1> }
                >
                    <input
                        node_ref=input
                        class="field room__field"
                        type="text"
                        aria-label=move || t(DeviceText::RoomName)
                        prop:value=move || edit.map(|e| e.draft.get()).unwrap_or_default()
                        prop:disabled=busy
                        on:input=move |ev| {
                            if let Some(e) = edit {
                                e.draft.set(event_target_value(&ev));
                            }
                        }
                        on:keydown=move |ev| {
                            if ev.key() == "Escape" {
                                cancel();
                            }
                        }
                    />
                </Show>
                <span class="room__hint">{move || t(DeviceText::DragToReorder)}</span>
                <button type="submit" class="btn room__action" disabled=busy>
                    {move || t(DeviceText::Save)}
                </button>
                <button type="button" class="btn room__action" disabled=busy on:click=move |_| cancel()>
                    {move || t(DeviceText::Cancel)}
                </button>
                {room.map(|room| {
                    view! {
                        <Show
                            when=move || confirming.get()
                            fallback=move || {
                                view! {
                                    <div class="room__tools">
                                        <button
                                            type="button"
                                            class="btn btn--compact room__tool room__move-up"
                                            disabled=move || busy() || !room.can_move_up.get()
                                            on:click=move |_| room.move_by.run(-1)
                                        >
                                            <span class="room__tool-glyph" inner_html=icons::CHEVRON_UP></span>
                                            {move || t(DeviceText::MoveRoomUp)}
                                        </button>
                                        <button
                                            type="button"
                                            class="btn btn--compact room__tool room__move-down"
                                            disabled=move || busy() || !room.can_move_down.get()
                                            on:click=move |_| room.move_by.run(1)
                                        >
                                            <span class="room__tool-glyph" inner_html=icons::CHEVRON_DOWN></span>
                                            {move || t(DeviceText::MoveRoomDown)}
                                        </button>
                                        <button
                                            type="button"
                                            class="btn btn--compact btn--danger room__tool room__delete"
                                            disabled=move || busy() || !room.can_delete.get()
                                            title=move || {
                                                (!room.can_delete.get()).then(|| t(DeviceText::RoomHasDevices))
                                            }
                                            on:click=move |_| confirming.set(true)
                                        >
                                            <span class="room__tool-glyph" inner_html=icons::TRASH></span>
                                            {move || t(DeviceText::DeleteRoom)}
                                        </button>
                                    </div>
                                }
                            }
                        >
                            <div class="room__tools">
                                <ConfirmBar
                                    question=Signal::derive(move || t(DeviceText::DeleteRoomQuestion).to_owned())
                                    yes=Signal::derive(move || t(DeviceText::Delete).to_owned())
                                    on_yes=Callback::new(move |()| {
                                        confirming.set(false);
                                        room.delete.run(());
                                    })
                                    on_cancel=Callback::new(move |()| confirming.set(false))
                                />
                            </div>
                        </Show>
                    }
                })}
            </form>
        </Show>
    }
}
