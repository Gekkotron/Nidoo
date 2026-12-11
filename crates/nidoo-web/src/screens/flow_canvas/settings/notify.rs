use super::super::template_field::{NotifyPreview, TemplateField};
use super::{Form, result_names, word};
use crate::house::House;
use crate::i18n::flows::{FlowText, flow_text, use_flow_text};
use crate::i18n::{Lang, use_lang};
use leptos::prelude::*;
use nidoo_core::flow::NodeKind;

/// The `notify` editor: title and body text, the channel and severity of the alert, and
/// whether it arrives silently.
/// A severity as a word; one the table does not know stays as the hub names it.
pub(super) fn severity_word(lang: Lang, severity: &str) -> String {
    let word = match severity {
        "info" => FlowText::SevInfo,
        "warning" => FlowText::SevWarning,
        "critical" => FlowText::SevCritical,
        other => return other.to_owned(),
    };
    flow_text(lang, word).to_owned()
}

/// A `speak` card: the sentence (with placeholders, as a notification title) and the room whose
/// satellites say it: every room, or one of the rooms that hold a satellite.
pub(super) fn speak_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::SpeakParams,
) -> impl IntoView {
    let text_id = id.clone();
    let text_write = Callback::new(move |value: Option<String>| {
        form.update(&text_id, |n| {
            if let NodeKind::Speak(ref mut f) = n.kind {
                f.text = value.unwrap_or_default();
            }
        });
    });
    let room_id = id;
    let room_write = Callback::new(move |room: Option<String>| {
        form.update(&room_id, |n| {
            if let NodeKind::Speak(ref mut f) = n.kind {
                f.room = room;
            }
        });
    });
    let results = Signal::from(result_names(form.editor.draft));
    view! {
        <TemplateField
            label=word(FlowText::SpeakTextLabel)
            results=results
            initial=p.text
            placeholder=word(FlowText::SpeakTextExample)
            optional=false
            write=text_write
        />
        {room_field(p.room, room_write)}
    }
}

/// The room picker of Speak and Ask: every room with a satellite, "All rooms" first. A room
/// chosen earlier stays listed even once its satellites are gone.
pub(super) fn room_field(chosen: Option<String>, write: Callback<Option<String>>) -> impl IntoView {
    let t = use_flow_text();
    let house = expect_context::<House>();
    let on_room = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        write.run((!value.is_empty()).then_some(value));
    };
    let current = chosen.clone().unwrap_or_default();
    let chosen = current.clone();
    let rooms = move || {
        let mut rooms = house.entities.with(|m| {
            let found = crate::screens::sound_settings::satellites(m);
            house
                .areas
                .with(|areas| crate::screens::sound_settings::satellite_rooms(&found, areas))
        });
        if !chosen.is_empty() && !rooms.iter().any(|(id, _)| *id == chosen) {
            let name = house.areas.with(|areas| {
                areas
                    .iter()
                    .find(|a| a.id == chosen)
                    .map_or_else(|| chosen.clone(), |a| a.name.clone())
            });
            rooms.push((chosen.clone(), name));
        }
        rooms
    };
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::SpeakRoomLabel)}</span>
            <select class="field speak-room" on:change=on_room>
                <option value="" selected=current.is_empty()>
                    {move || t(FlowText::SpeakAllRooms)}
                </option>
                {move || {
                    rooms()
                        .into_iter()
                        .map(|(id, name)| {
                            let selected = id == current;
                            view! { <option value=id selected=selected>{name}</option> }
                        })
                        .collect_view()
                }}
            </select>
        </label>
    }
}

pub(super) fn notify_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::NotifyParams,
) -> impl IntoView {
    let t = use_flow_text();
    let lang = use_lang();
    let title_id = id.clone();
    let title_write = Callback::new(move |value: Option<String>| {
        form.update(&title_id, |n| {
            if let NodeKind::Notify(ref mut f) = n.kind {
                f.title = value.unwrap_or_default();
            }
        });
    });
    let body_id = id.clone();
    let body_write = Callback::new(move |value: Option<String>| {
        form.update(&body_id, |n| {
            if let NodeKind::Notify(ref mut f) = n.kind {
                f.body = value;
            }
        });
    });
    let channel_id = id.clone();
    let on_channel = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        form.update(&channel_id, |n| {
            if let NodeKind::Notify(ref mut f) = n.kind {
                f.channel = (value != "misc").then_some(value);
            }
        });
    };
    let severity_id = id.clone();
    let on_severity = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        form.update(&severity_id, |n| {
            if let NodeKind::Notify(ref mut f) = n.kind {
                f.severity = (value != "info").then_some(value);
            }
        });
    };
    let draft = form.editor.draft;
    let results = Signal::from(result_names(draft));
    let notify_of = move |id: &str, read: fn(&nidoo_core::flow::NotifyParams) -> String| {
        draft.with(|f| match f.node(id).map(|n| &n.kind) {
            Some(NodeKind::Notify(p)) => read(p),
            _ => String::new(),
        })
    };
    let preview_id = id.clone();
    let preview_title = Signal::derive(move || notify_of(&preview_id, |p| p.title.clone()));
    let preview_id = id.clone();
    let preview_body = Signal::derive(move || {
        Some(notify_of(&preview_id, |p| {
            p.body.clone().unwrap_or_default()
        }))
        .filter(|b| !b.is_empty())
    });
    let trigger_entity = Signal::derive(move || {
        draft.with(|f| {
            f.nodes.iter().find_map(|n| match &n.kind {
                NodeKind::TriggerState(t) => Some(t.entity.clone()),
                _ => None,
            })
        })
    });
    let on_silent = move |ev: web_sys::Event| {
        let silent = event_target_checked(&ev);
        form.update(&id, |n| {
            if let NodeKind::Notify(ref mut f) = n.kind {
                f.silent = silent.then_some(true);
            }
        });
    };
    let channel = p.channel.clone().unwrap_or_else(|| "misc".to_owned());
    let severity = p.severity.clone().unwrap_or_else(|| "info".to_owned());
    let silent = p.silent.unwrap_or(false);
    view! {
        <TemplateField
            label=word(FlowText::TitleLabel)
            results=results
            initial=p.title
            placeholder=word(FlowText::TitleExample)
            optional=false
            write=title_write
        />
        <TemplateField
            label=word(FlowText::BodyLabel)
            results=results
            initial=p.body.unwrap_or_default()
            placeholder=word(FlowText::NoneParen)
            optional=true
            write=body_write
        />
        <NotifyPreview title=preview_title body=preview_body trigger_entity=trigger_entity />
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::Channel)}</span>
            <select class="field" on:change=on_channel>
                {nidoo_core::flow::NOTIFY_CHANNELS
                    .iter()
                    .map(|c| {
                        let chosen = *c == channel;
                        view! { <option value=*c selected=chosen>{*c}</option> }
                    })
                    .collect_view()}
            </select>
        </label>
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::Severity)}</span>
            <select class="field" on:change=on_severity>
                {nidoo_core::flow::NOTIFY_SEVERITIES
                    .iter()
                    .map(|s| {
                        let chosen = *s == severity;
                        view! {
                            <option value=*s selected=chosen>
                                {move || severity_word(lang(), s)}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
        </label>
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::Silent)}</span>
            <input
                type="checkbox"
                aria-label=move || t(FlowText::Silent)
                prop:checked=silent
                on:change=on_silent
            />
        </label>
    }
}
