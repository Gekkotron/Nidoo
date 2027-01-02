use super::super::template_field::TemplateField;
use super::fields::TextField;
use super::{Form, result_names, word};
use crate::i18n::flows::{FlowText, use_flow_text};
use leptos::prelude::*;
use nidoo_core::flow::{MqttPublishParams, NodeKind};

/// The `action.mqtt_publish` editor: topic, payload (with placeholders), QoS and retain.
pub(super) fn mqtt_fields(form: Form, id: String, p: MqttPublishParams) -> impl IntoView {
    let t = use_flow_text();
    let set = move |id: &str, change: &dyn Fn(&mut MqttPublishParams)| {
        form.update(id, |n| {
            if let NodeKind::MqttPublish(ref mut f) = n.kind {
                change(f);
            }
        });
    };
    let topic_id = id.clone();
    let topic_write = Callback::new(move |value: Option<String>| {
        let topic = value.unwrap_or_default();
        set(&topic_id, &|f| f.topic = topic.clone());
    });
    let payload_id = id.clone();
    let payload_write = Callback::new(move |value: Option<String>| {
        let payload = value.unwrap_or_default();
        set(&payload_id, &|f| f.payload = payload.clone());
    });
    let qos_id = id.clone();
    let on_qos = move |ev: web_sys::Event| {
        let qos = u8::from(event_target_value(&ev) == "1");
        set(&qos_id, &|f| f.qos = qos);
    };
    let on_retain = move |ev: web_sys::Event| {
        let retain = event_target_checked(&ev);
        set(&id, &|f| f.retain = retain);
    };
    let results = Signal::from(result_names(form.editor.draft));
    view! {
        <TextField
            label=word(FlowText::MqttTopicLabel)
            initial=p.topic
            placeholder=word(FlowText::MqttTopicExample)
            optional=false
            write=topic_write
        />
        <TemplateField
            label=word(FlowText::MqttPayloadLabel)
            results=results
            initial=p.payload
            placeholder=word(FlowText::MqttPayloadExample)
            optional=true
            write=payload_write
        />
        <p class="node-editor__hint">{move || t(FlowText::MqttPayloadHint)}</p>
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::MqttQosLabel)}</span>
            <select class="field mqtt-qos" on:change=on_qos>
                <option value="0" selected=p.qos == 0>
                    {move || t(FlowText::MqttQos0)}
                </option>
                <option value="1" selected=p.qos == 1>
                    {move || t(FlowText::MqttQos1)}
                </option>
            </select>
        </label>
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::MqttRetainLabel)}</span>
            <input
                type="checkbox"
                class="mqtt-retain"
                aria-label=move || t(FlowText::MqttRetainLabel)
                prop:checked=p.retain
                on:change=on_retain
            />
        </label>
    }
}
