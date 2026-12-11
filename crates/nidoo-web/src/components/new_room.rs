//! "New room": a button that turns into a name field and declares the room on the hub. The
//! sidebar and the setup wizard's Devices step both offer it.

use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_api::AreaView;

use crate::api::create_area;
use crate::house::House;
use crate::i18n::devices::{DeviceText, use_device_text};
use crate::icons::PLUS;

/// Adds `area` to `areas` unless the hub's echo already did; it goes last, where the hub puts a
/// room with no order, until the echo replaces the whole list.
pub fn remember(areas: &mut Vec<AreaView>, area: AreaView) {
    if !areas.iter().any(|a| a.id == area.id) {
        areas.push(area);
    }
}

/// The button, then the form while open. `button_class` styles the closed button. Once the
/// hub has the room, the house holds it and `on_created` runs with it.
#[component]
pub fn NewRoom(
    #[prop(into)] button_class: String,
    #[prop(optional)] on_created: Option<Callback<AreaView>>,
) -> impl IntoView {
    let house = expect_context::<House>();
    let t = use_device_text();
    let open = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let input = NodeRef::<leptos::html::Input>::new();

    Effect::new(move |_| {
        if open.get()
            && let Some(input) = input.get()
        {
            let _ = input.focus();
        }
    });

    let close = move || {
        open.set(false);
        draft.set(String::new());
        problem.set(None);
    };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let name = draft.get_untracked().trim().to_owned();
        if name.is_empty() {
            problem.set(Some(t(DeviceText::RoomNeedsName).to_owned()));
            return;
        }
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            match create_area(&name).await {
                Ok(area) => {
                    house.areas.try_update(|a| remember(a, area.clone()));
                    open.try_set(false);
                    draft.try_set(String::new());
                    if let Some(done) = on_created {
                        done.run(area);
                    }
                }
                Err(e) => {
                    problem.try_set(Some(e.error));
                }
            }
            busy.try_set(false);
        });
    };

    view! {
        <Show
            when=move || open.get()
            fallback=move || {
                let class = button_class.clone();
                view! {
                    <button type="button" class=class on:click=move |_| open.set(true)>
                        <span class="new-room__glyph" inner_html=PLUS></span>
                        {move || t(DeviceText::NewRoom)}
                    </button>
                }
            }
        >
            <form class="new-room" on:submit=submit>
                <input
                    node_ref=input
                    class="field__input new-room__field"
                    type="text"
                    maxlength="64"
                    aria-label=move || t(DeviceText::RoomName)
                    placeholder=move || t(DeviceText::RoomName)
                    prop:value=move || draft.get()
                    prop:disabled=move || busy.get()
                    on:input=move |ev| draft.set(event_target_value(&ev))
                    on:keydown=move |ev| {
                        if ev.key() == "Escape" {
                            close();
                        }
                    }
                />
                <div class="new-room__actions">
                    <button
                        type="submit"
                        class="btn btn--primary new-room__add"
                        disabled=move || busy.get()
                        aria-busy=move || busy.get().then_some("true")
                    >
                        {move || t(DeviceText::AddRoom)}
                    </button>
                    <button
                        type="button"
                        class="btn new-room__cancel"
                        disabled=move || busy.get()
                        on:click=move |_| close()
                    >
                        {move || t(DeviceText::Cancel)}
                    </button>
                </div>
                <p class="new-room__problem" role="alert">{move || problem.get()}</p>
            </form>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::remember;
    use nidoo_api::AreaView;

    fn area(id: &str) -> AreaView {
        AreaView {
            id: id.into(),
            name: id.into(),
            icon: None,
            order: None,
            entity_count: 0,
            primary_count: 0,
            group_names: Default::default(),
            group_favorites: Default::default(),
        }
    }

    #[test]
    fn remember_appends_once() {
        let mut areas = vec![area("living")];
        remember(&mut areas, area("attic"));
        remember(&mut areas, area("attic"));
        let ids: Vec<&str> = areas.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["living", "attic"]);
    }
}
