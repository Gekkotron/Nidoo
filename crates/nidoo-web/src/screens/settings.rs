//! Settings: a short list of sub-pages (the home header settings, appearance, the Zigbee2MQTT bridge, the broker, how to
//! connect an AI assistant over MCP, about), each opened at `/settings/<slug>`.

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use nidoo_api::{ConnectionStatus, DeviceView, ReleaseView, SetupStatus, UpdateView};
use nidoo_core::model::Availability;

use crate::energy_view::{EnergyView, energy_view, set_energy_view};
use crate::house::House;
use crate::i18n::devices::availability_text;
use crate::i18n::settings::{
    CLAUDE_CODE_SNIPPET, CLAUDE_DESKTOP_SNIPPET, CODEX_SNIPPET, SettingsText as T, UPDATE_COMMAND,
    settings_text, update_available, updates_waiting,
};
use crate::i18n::setup::{SetupText, setup_text};
use crate::i18n::{Key, Lang, MobileText, mobile_text, text, use_lang};
use crate::nav::BackLink;
use crate::screens::alarm_settings::{AlarmSettingsPage, SwitchRow, settings_status};
use crate::screens::assist_settings::AssistVoicePage;
use crate::screens::assist_shortcuts::AssistShortcutsPage;
use crate::screens::assist_status;
use crate::screens::backup_settings::BackupSettingsPage;
use crate::screens::energy_preview::EnergyPreview;
use crate::screens::entity_sheet::availability_class;
use crate::screens::home_settings_panel::HomeSettingsPanel;
use crate::screens::mobile_app::MobileAppPage;
use crate::screens::network_settings::{NetworkSettingsPage, watched_label};
use crate::screens::sound_settings::{self, SoundSettingsPage};
use crate::screens::speech_input::AssistListeningPage;
use crate::screens::system_settings::{self, SystemSettingsPage};
use crate::screens::wake_up_settings::WakeUpSettingsPage;
use crate::setup::connection::{DatabaseForm, MqttForm};
use crate::setup::services::basic::WeatherForm;
use crate::setup::services::keys::{FrigateForm, HomeAssistantForm, PushForm, SolcastForm};
use crate::setup::welcome::LocationForm;
use crate::theme::Theme;

const DASH: &str = "—";

#[component]
fn Panel(title: T, children: Children) -> impl IntoView {
    let lang = use_lang();
    view! {
        <section class="sheet__panel">
            <h2 class="sheet__heading">{move || settings_text(lang(), title)}</h2>
            {children()}
        </section>
    }
}

#[component]
fn Row(label: T, #[prop(into)] value: Signal<String>) -> impl IntoView {
    let lang = use_lang();
    view! {
        <div class="sheet__row">
            <dt>{move || settings_text(lang(), label)}</dt>
            <dd>{value}</dd>
        </div>
    }
}

fn yes_no(lang: Lang, value: bool) -> String {
    settings_text(lang, if value { T::Yes } else { T::No }).to_owned()
}

/// This page's origin, where the hub lives.
fn origin() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.location().origin().ok())
            .unwrap_or_else(|| DASH.to_owned())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::i18n::settings::NO_ORIGIN.to_owned()
    }
}

fn claude_code_snippet(origin: &str) -> String {
    CLAUDE_CODE_SNIPPET.replace("{origin}", origin)
}

fn codex_snippet(origin: &str) -> String {
    CODEX_SNIPPET.replace("{origin}", origin)
}

fn claude_desktop_snippet(origin: &str) -> String {
    // Written by hand so the keys keep the order of docs/users/assistants-mcp.md (`command` before `args`).
    CLAUDE_DESKTOP_SNIPPET.replace(
        "{origin}",
        &serde_json::Value::String(origin.to_owned()).to_string(),
    )
}

/// Whether the async clipboard API is there: browsers only expose it in a secure context, so a
/// hub opened over plain http from a LAN address (`http://192.168.1.10:8081`) has none.
#[cfg(target_arch = "wasm32")]
fn clipboard_api() -> Option<web_sys::Clipboard> {
    let navigator = web_sys::window()?.navigator();
    let clipboard = js_sys::Reflect::get(&navigator, &"clipboard".into()).ok()?;
    (!clipboard.is_undefined() && !clipboard.is_null()).then(|| navigator.clipboard())
}

/// Copies `text` through a hidden textarea and `execCommand("copy")`, the path left when the
/// clipboard API is missing. Must run inside the click, while the page still has the gesture.
#[cfg(target_arch = "wasm32")]
fn copy_with_textarea(text: &str) -> bool {
    use wasm_bindgen::JsCast;
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return false;
    };
    let Some(body) = document.body() else {
        return false;
    };
    let Some(area) = document
        .create_element("textarea")
        .ok()
        .and_then(|e| e.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
    else {
        return false;
    };
    let focused = document
        .active_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
    area.set_value(text);
    let _ = area.set_attribute("readonly", "");
    let _ = area.set_attribute("aria-hidden", "true");
    let style = web_sys::HtmlElement::style(&area);
    for (name, value) in [
        ("position", "fixed"),
        ("top", "0"),
        ("left", "0"),
        ("opacity", "0"),
        ("pointer-events", "none"),
    ] {
        let _ = style.set_property(name, value);
    }
    if body.append_child(&area).is_err() {
        return false;
    }
    area.select();
    let copied = document
        .dyn_ref::<web_sys::HtmlDocument>()
        .and_then(|d| d.exec_command("copy").ok())
        .unwrap_or(false);
    area.remove();
    if let Some(focused) = focused {
        let _ = focused.focus();
    }
    copied
}

/// A copy button's state: `None` at rest, then whether the last copy worked, for a moment.
type CopyOutcome = Option<bool>;

#[component]
pub(crate) fn CopyButton(text: String) -> impl IntoView {
    let lang = use_lang();
    let outcome = RwSignal::new(None::<bool>);
    let on_click = move |_| {
        #[cfg(target_arch = "wasm32")]
        {
            let text = text.clone();
            // The fallback runs now, inside the click; the clipboard API is async.
            let api = clipboard_api();
            let sync = api.is_none().then(|| copy_with_textarea(&text));
            spawn_local(async move {
                let ok = match (sync, api) {
                    (Some(ok), _) => ok,
                    (None, Some(api)) => {
                        wasm_bindgen_futures::JsFuture::from(api.write_text(&text))
                            .await
                            .is_ok()
                            || copy_with_textarea(&text)
                    }
                    (None, None) => false,
                };
                outcome.set(Some(ok));
                gloo_timers::future::TimeoutFuture::new(if ok { 1500 } else { 3000 }).await;
                outcome.try_set(None);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = &text;
    };
    let label = move |o: CopyOutcome| match o {
        None => T::Copy,
        Some(true) => T::Copied,
        Some(false) => T::CopyFailed,
    };
    view! {
        <button
            type="button"
            class="chip snippet__copy"
            class:snippet__copy--done=move || outcome.get() == Some(true)
            class:snippet__copy--failed=move || outcome.get() == Some(false)
            on:click=on_click
        >
            <span
                class="snippet__copy-glyph"
                inner_html=move || {
                    if outcome.get() == Some(true) { crate::icons::CHECK } else { crate::icons::COPY }
                }
            ></span>
            <span aria-live="polite">{move || settings_text(lang(), label(outcome.get()))}</span>
        </button>
    }
}

/// A block of text to paste somewhere, with its copy button in the corner. Without a title the
/// button sits on the text's own line (a one-line value such as the endpoint).
#[component]
fn Snippet(#[prop(optional)] title: Option<T>, text: String) -> impl IntoView {
    let lang = use_lang();
    match title {
        Some(title) => view! {
            <div class="snippet">
                <div class="snippet__bar">
                    <h3 class="snippet__title">{move || settings_text(lang(), title)}</h3>
                    <CopyButton text=text.clone() />
                </div>
                <pre class="snippet__code">{text}</pre>
            </div>
        }
        .into_any(),
        None => view! {
            <div class="snippet snippet--inline">
                <pre class="snippet__code">{text.clone()}</pre>
                <CopyButton text=text />
            </div>
        }
        .into_any(),
    }
}

#[component]
fn ThemeSwitch() -> impl IntoView {
    let theme = expect_context::<RwSignal<Theme>>();
    let lang = use_lang();
    let segment = move |value: Theme| {
        view! {
            <button
                type="button"
                class="chip segmented__option"
                class:chip--selected=move || theme.get() == value
                aria-pressed=move || (theme.get() == value).to_string()
                on:click=move |_| theme.set(value)
            >
                {value.label()}
            </button>
        }
    };
    view! {
        <div class="segmented" role="group" aria-label=move || settings_text(lang(), T::Theme)>
            {segment(Theme::Auto)} {segment(Theme::Night)} {segment(Theme::Ivoire)}
        </div>
    }
}

#[component]
fn EnergyViewSwitch() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let segment = move |value: EnergyView, text: T| {
        view! {
            <button
                type="button"
                class="chip segmented__option"
                class:chip--selected=move || energy_view(house) == value
                aria-pressed=move || (energy_view(house) == value).to_string()
                on:click=move |_| set_energy_view(house, value)
            >
                {move || settings_text(lang(), text)}
            </button>
        }
    };
    view! {
        <div class="segmented" role="group" aria-label=move || settings_text(lang(), T::EnergyView)>
            {segment(EnergyView::Classic, T::EnergyViewClassic)}
            {segment(EnergyView::Flux, T::EnergyViewFlux)}
            {segment(EnergyView::Orbite, T::EnergyViewOrbite)}
        </div>
    }
}

/// A Settings sub-page, at `/settings/<slug>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    Home,
    Location,
    Weather,
    SolarForecast,
    Cameras,
    Push,
    MobileApp,
    Alarm,
    WakeUp,
    NetworkPresence,
    AssistantVoice,
    AssistantListening,
    AssistantShortcuts,
    Sound,
    System,
    Backup,
    Appearance,
    Zigbee2mqtt,
    HomeAssistant,
    Broker,
    Database,
    Mcp,
    About,
}

impl SettingsPage {
    /// In the order the Settings list shows them.
    pub const ALL: [SettingsPage; 22] = [
        SettingsPage::Home,
        SettingsPage::Location,
        SettingsPage::Weather,
        SettingsPage::SolarForecast,
        SettingsPage::Cameras,
        SettingsPage::Push,
        SettingsPage::MobileApp,
        SettingsPage::Alarm,
        SettingsPage::WakeUp,
        SettingsPage::NetworkPresence,
        SettingsPage::AssistantVoice,
        SettingsPage::AssistantListening,
        SettingsPage::AssistantShortcuts,
        SettingsPage::Sound,
        SettingsPage::System,
        SettingsPage::Backup,
        SettingsPage::Appearance,
        SettingsPage::Zigbee2mqtt,
        SettingsPage::HomeAssistant,
        SettingsPage::Broker,
        SettingsPage::Database,
        SettingsPage::Mcp,
        SettingsPage::About,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            SettingsPage::Home => "home",
            SettingsPage::Location => "location",
            SettingsPage::Weather => "weather",
            SettingsPage::SolarForecast => "solar-forecast",
            SettingsPage::Cameras => "cameras",
            SettingsPage::Push => "push-notifications",
            SettingsPage::MobileApp => "mobile-app",
            SettingsPage::Alarm => "alarm",
            SettingsPage::WakeUp => "wake-up",
            SettingsPage::NetworkPresence => "network-presence",
            SettingsPage::AssistantVoice => "assistant-voice",
            SettingsPage::AssistantListening => "assistant-listening",
            SettingsPage::AssistantShortcuts => "assistant-shortcuts",
            SettingsPage::Sound => "sound",
            SettingsPage::System => "system",
            SettingsPage::Backup => "backup",
            SettingsPage::Appearance => "appearance",
            SettingsPage::Zigbee2mqtt => "zigbee2mqtt",
            SettingsPage::HomeAssistant => "home-assistant",
            SettingsPage::Broker => "broker",
            SettingsPage::Database => "database",
            SettingsPage::Mcp => "mcp",
            SettingsPage::About => "about",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.slug() == slug)
    }

    /// The page's name key, shared by the breadcrumb and the screen.
    pub fn key(self) -> Key {
        match self {
            SettingsPage::Home => Key::HomeSection,
            SettingsPage::Location => Key::Location,
            SettingsPage::Weather => Key::Weather,
            SettingsPage::SolarForecast => Key::SolarForecast,
            SettingsPage::Cameras => Key::Cameras,
            SettingsPage::Push => Key::PushNotifications,
            SettingsPage::MobileApp => Key::MobileApp,
            SettingsPage::Alarm => Key::Alarm,
            SettingsPage::WakeUp => Key::WakeUp,
            SettingsPage::NetworkPresence => Key::NetworkPresence,
            SettingsPage::AssistantVoice => Key::AssistantVoice,
            SettingsPage::AssistantListening => Key::AssistantListening,
            SettingsPage::AssistantShortcuts => Key::AssistantShortcuts,
            SettingsPage::Sound => Key::Sound,
            SettingsPage::System => Key::System,
            SettingsPage::Backup => Key::Backup,
            SettingsPage::Appearance => Key::Appearance,
            SettingsPage::Zigbee2mqtt => Key::Zigbee2mqtt,
            SettingsPage::HomeAssistant => Key::HomeAssistant,
            SettingsPage::Broker => Key::Broker,
            SettingsPage::Database => Key::Database,
            SettingsPage::Mcp => Key::AiAssistants,
            SettingsPage::About => Key::About,
        }
    }

    fn title(self, lang: Lang) -> &'static str {
        text(lang, self.key())
    }

    fn hint(self, lang: Lang) -> &'static str {
        settings_text(
            lang,
            match self {
                SettingsPage::Home => T::HintHome,
                SettingsPage::Location => T::HintLocation,
                SettingsPage::Weather => T::HintWeather,
                SettingsPage::SolarForecast => T::HintSolarForecast,
                SettingsPage::Cameras => T::HintCameras,
                SettingsPage::Push => T::HintPush,
                SettingsPage::MobileApp => T::HintMobileApp,
                SettingsPage::Alarm => T::HintAlarm,
                SettingsPage::WakeUp => T::HintWakeUp,
                SettingsPage::NetworkPresence => T::HintNetworkPresence,
                SettingsPage::AssistantVoice => T::HintAssistantVoice,
                SettingsPage::AssistantListening => T::HintAssistantListening,
                SettingsPage::AssistantShortcuts => T::HintAssistantShortcuts,
                SettingsPage::Sound => T::HintSound,
                SettingsPage::System => T::HintSystem,
                SettingsPage::Backup => T::HintBackup,
                SettingsPage::Appearance => T::HintAppearance,
                SettingsPage::Zigbee2mqtt => T::HintZigbee,
                SettingsPage::HomeAssistant => T::HintHomeAssistant,
                SettingsPage::Broker => T::HintBroker,
                SettingsPage::Database => T::HintDatabase,
                SettingsPage::Mcp => T::HintMcp,
                SettingsPage::About => T::HintAbout,
            },
        )
    }

    fn href(self) -> String {
        format!("/settings/{}", self.slug())
    }

    /// The list's icon, and the accent its tile is tinted with (a `settings__icon--<tone>` class).
    fn glyph(self) -> (&'static str, &'static str) {
        use crate::icons;
        match self {
            SettingsPage::Home => (icons::HOUSE, "amber"),
            SettingsPage::Location => (icons::PIN, "rose"),
            SettingsPage::Weather => (icons::PARTLY_CLOUDY_DAY, "cyan"),
            SettingsPage::SolarForecast => (icons::SUN, "amber"),
            SettingsPage::Cameras => (icons::CAMERA, "violet"),
            SettingsPage::Push => (icons::BELL, "rose"),
            SettingsPage::MobileApp => (icons::PHONE, "blue"),
            SettingsPage::Alarm => (icons::SHIELD, "mint"),
            SettingsPage::WakeUp => (icons::ALARM_CLOCK, "amber"),
            SettingsPage::NetworkPresence => (icons::WIFI, "cyan"),
            SettingsPage::AssistantVoice => (icons::SPEECH, "cyan"),
            SettingsPage::AssistantListening => (icons::MIC, "violet"),
            SettingsPage::AssistantShortcuts => (icons::BOLT, "amber"),
            SettingsPage::Sound => (icons::SPEAKER, "rose"),
            SettingsPage::System => (icons::PULSE, "mint"),
            SettingsPage::Backup => (icons::ARCHIVE, "blue"),
            SettingsPage::Appearance => (icons::SUN_MOON, "violet"),
            SettingsPage::Zigbee2mqtt => (icons::MESH, "amber"),
            SettingsPage::HomeAssistant => (icons::HOUSE, "cyan"),
            SettingsPage::Broker => (icons::BROKER, "mint"),
            SettingsPage::Database => (icons::DATABASE, "blue"),
            SettingsPage::Mcp => (icons::SPARKLE, "violet"),
            SettingsPage::About => (icons::INFO, "muted"),
        }
    }

    /// The list section the page sits in: the house itself, the assistant's speech and sound, or
    /// the hub and what it connects to.
    fn group(self) -> T {
        match self {
            SettingsPage::Home
            | SettingsPage::Location
            | SettingsPage::Weather
            | SettingsPage::SolarForecast
            | SettingsPage::Cameras
            | SettingsPage::Push
            | SettingsPage::MobileApp
            | SettingsPage::Alarm
            | SettingsPage::WakeUp
            | SettingsPage::NetworkPresence => T::GroupHouse,
            SettingsPage::AssistantVoice
            | SettingsPage::AssistantListening
            | SettingsPage::AssistantShortcuts
            | SettingsPage::Sound => T::GroupAssistant,
            SettingsPage::System
            | SettingsPage::Backup
            | SettingsPage::Appearance
            | SettingsPage::Zigbee2mqtt
            | SettingsPage::HomeAssistant
            | SettingsPage::Broker
            | SettingsPage::Database
            | SettingsPage::Mcp
            | SettingsPage::About => T::GroupHub,
        }
    }
}

/// The hub's address without its scheme, for the Settings header.
fn host(origin: &str) -> &str {
    origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .unwrap_or(origin)
}

/// The class suffix of the header's connection dot.
fn connection_tone(status: &ConnectionStatus) -> &'static str {
    match status {
        ConnectionStatus::Connecting => "connecting",
        ConnectionStatus::Online => "online",
        ConnectionStatus::Offline { .. } => "offline",
    }
}

const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

fn connection_word(lang: Lang, status: &ConnectionStatus) -> String {
    settings_text(
        lang,
        match status {
            ConnectionStatus::Connecting => T::Connecting,
            ConnectionStatus::Online => T::Online,
            ConnectionStatus::Offline { .. } => T::Offline,
        },
    )
    .to_owned()
}

/// The About row on the Settings list: the version, and "update available" when one is.
fn about_status(release: Option<&ReleaseView>, lang: Lang) -> String {
    match release {
        Some(r) if r.available => {
            format!(
                "{VERSION} · {}",
                settings_text(lang, T::UpdateAvailableShort)
            )
        }
        _ => VERSION.to_owned(),
    }
}

/// The devices with a firmware update waiting, with that update.
fn pending_updates(devices: &[DeviceView]) -> Vec<(DeviceView, UpdateView)> {
    devices
        .iter()
        .filter_map(|d| {
            let u = d.update.clone().filter(|u| u.available)?;
            Some((d.clone(), u))
        })
        .collect()
}

/// The Zigbee2MQTT row's status: the waiting updates when there are any, else the bridge state.
fn zigbee_status(lang: Lang, updates: usize, state: Availability) -> String {
    match updates {
        0 => availability_text(lang, state).to_owned(),
        n => updates_waiting(lang, n),
    }
}

/// The Settings list: one row per sub-page, with its status on the right.
#[component]
pub fn SettingsScreen() -> impl IntoView {
    let house = expect_context::<House>();
    let theme = expect_context::<RwSignal<Theme>>();
    let lang = use_lang();
    let alarm = RwSignal::new(None::<nidoo_alarm::view::AlarmView>);
    Effect::new(move |_| {
        house.alarm_rev.track();
        spawn_local(async move {
            if let Ok(v) = crate::api::alarm::get_alarm().await {
                alarm.try_set(Some(v));
            }
        });
    });
    let watches = RwSignal::new(None::<Vec<nidoo_api::NetworkWatchView>>);
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(v) = crate::api::list_network_watches().await {
                watches.try_set(Some(v));
            }
        });
    });
    let tts = RwSignal::new(None::<nidoo_api::TtsStatus>);
    let stt = RwSignal::new(None::<nidoo_api::SttStatus>);
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(v) = crate::api::tts::get_status().await {
                tts.try_set(Some(v));
            }
        });
        spawn_local(async move {
            if let Ok(v) = crate::api::stt::get_status().await {
                stt.try_set(Some(v));
            }
        });
    });
    let system = RwSignal::new(None::<nidoo_api::SystemView>);
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(v) = crate::api::get_system().await {
                system.try_set(Some(v));
            }
        });
    });
    let release = RwSignal::new(None::<ReleaseView>);
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(v) = crate::api::get_system_update().await {
                release.try_set(Some(v));
            }
        });
    });
    let mobile = RwSignal::new(None::<nidoo_api::MobileView>);
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(v) = crate::api::setup::get_mobile().await {
                mobile.try_set(Some(v));
            }
        });
    });
    let status = move |page: SettingsPage| match page {
        SettingsPage::Home
        | SettingsPage::Location
        | SettingsPage::Weather
        | SettingsPage::SolarForecast
        | SettingsPage::Cameras
        | SettingsPage::Push
        | SettingsPage::WakeUp => String::new(),
        SettingsPage::MobileApp => mobile
            .with(|m| {
                m.as_ref().map(|m| {
                    let k = if m.gateway_ready {
                        MobileText::HomeAndAway
                    } else {
                        MobileText::HomeOnly
                    };
                    mobile_text(lang(), k).to_owned()
                })
            })
            .unwrap_or_default(),
        SettingsPage::Alarm => alarm
            .get()
            .map(|v| settings_status(&v, lang()))
            .unwrap_or_default(),
        SettingsPage::NetworkPresence => watches
            .with(|w| w.as_ref().map(|w| watched_label(w, lang())))
            .unwrap_or_default(),
        SettingsPage::AssistantVoice => tts
            .with(|s| s.as_ref().map(|s| assist_status::tts_row_status(s, lang())))
            .unwrap_or_default(),
        SettingsPage::AssistantShortcuts => String::new(),
        SettingsPage::AssistantListening => stt
            .with(|s| s.as_ref().map(|s| assist_status::stt_row_status(s, lang())))
            .unwrap_or_default(),
        SettingsPage::Sound => house
            .entities
            .with(|e| sound_settings::status_label(&sound_settings::satellites(e), lang())),
        SettingsPage::System => system
            .with(|s| {
                s.as_ref().map(|s| {
                    system_settings::status_label(s, (js_sys::Date::now() / 1000.0) as u64, lang())
                })
            })
            .unwrap_or_default(),
        SettingsPage::Appearance => theme.get().label().to_owned(),
        SettingsPage::Zigbee2mqtt => zigbee_status(
            lang(),
            house.devices.with(|ds| pending_updates(ds).len()),
            house.bridge.with(|b| b.state),
        ),
        SettingsPage::Broker => house.connection.with(|c| connection_word(lang(), c)),
        SettingsPage::Backup
        | SettingsPage::HomeAssistant
        | SettingsPage::Database
        | SettingsPage::Mcp => String::new(),
        SettingsPage::About => release.with(|r| about_status(r.as_ref(), lang())),
    };

    let item = move |page: SettingsPage| {
        let (glyph, tone) = page.glyph();
        view! {
            <li>
                <A href=page.href() attr:class="settings__item">
                    <span class=format!("settings__icon settings__icon--{tone}") inner_html=glyph></span>
                    <span class="settings__item-text">
                        <span class="settings__item-title">{move || page.title(lang())}</span>
                        <span class="settings__item-hint">{move || page.hint(lang())}</span>
                    </span>
                    <span class="settings__item-status">{move || status(page)}</span>
                    <span class="settings__item-chevron" aria-hidden="true">
                        "›"
                    </span>
                </A>
            </li>
        }
    };
    let group = move |key: T| {
        let id = (key == T::GroupAssistant).then_some("assistant");
        view! {
            <section class="settings__group" id=id>
                <h2 class="settings__group-title">{move || settings_text(lang(), key)}</h2>
                <ul class="settings__list">
                    {SettingsPage::ALL
                        .into_iter()
                        .filter(|p| p.group() == key)
                        .map(item)
                        .collect_view()}
                </ul>
            </section>
        }
    };
    let origin = origin();
    // The Assistant page's gear opens `/settings#assistant`: bring that group into view.
    Effect::new(move |_| scroll_to_hash());

    view! {
        <div class="sheet settings">
            <header class="settings-hero">
                <div class="settings-hero__mark" aria-hidden="true">
                    <img
                        class="settings-hero__bird settings-hero__bird--night"
                        src="/assets/mark-animated.svg"
                        alt=""
                        width="88"
                        height="88"
                        draggable="false"
                    />
                    <img
                        class="settings-hero__bird settings-hero__bird--ivoire"
                        src="/assets/mark-animated-ivoire.svg"
                        alt=""
                        width="88"
                        height="88"
                        draggable="false"
                    />
                </div>
                <div class="settings-hero__text">
                    <h1 class="settings__title">{move || text(lang(), Key::Settings)}</h1>
                    <p class="settings-hero__brand">
                        <span class="settings-hero__wordmark">"Nidoo."</span>
                        <span class="settings-hero__version">{VERSION}</span>
                    </p>
                    <p class="settings-hero__meta">
                        <span class=move || {
                            format!(
                                "settings-hero__dot settings-hero__dot--{}",
                                house.connection.with(connection_tone),
                            )
                        }></span>
                        <span>{move || house.connection.with(|c| connection_word(lang(), c))}</span>
                        <span class="settings-hero__sep" aria-hidden="true">
                            "·"
                        </span>
                        <span class="settings-hero__host">{host(&origin).to_owned()}</span>
                    </p>
                </div>
                <A href="/setup" attr:class="chip settings__all">
                    {move || setup_text(lang(), SetupText::RunSetupAgain)}
                </A>
            </header>
            <div class="settings__groups">{group(T::GroupHouse)} {group(T::GroupAssistant)} {group(T::GroupHub)}</div>
        </div>
    }
}

/// Scrolls the element the address's `#id` names into view, when there is one.
fn scroll_to_hash() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let id = window.location().hash().unwrap_or_default();
    let Some(id) = id.strip_prefix('#').filter(|id| !id.is_empty()) else {
        return;
    };
    if let Some(el) = window.document().and_then(|d| d.get_element_by_id(id)) {
        el.scroll_into_view();
    }
}

/// A Settings sub-page (`/settings/:page`), with a Back link to where it was opened from.
#[component]
pub fn SettingsPageScreen() -> impl IntoView {
    let lang = use_lang();
    let params = use_params_map();
    let page = Memo::new(move |_| {
        params
            .read()
            .get("page")
            .as_deref()
            .and_then(SettingsPage::from_slug)
    });
    view! {
        <div class="sheet">
            <header class="sheet__header">
                <BackLink />
                <div class="sheet__titles">
                    <h1 class="sheet__title">
                        {move || {
                            page.get()
                                .map_or_else(
                                    || text(lang(), Key::Settings),
                                    |p| p.title(lang()),
                                )
                        }}
                    </h1>
                </div>
            </header>
            {move || match page.get() {
                Some(SettingsPage::Home) => view! { <HomeSettingsPanel /> }.into_any(),
                Some(SettingsPage::Location) => view! { <LocationPage /> }.into_any(),
                Some(SettingsPage::Weather) => view! { <WeatherPage /> }.into_any(),
                Some(SettingsPage::SolarForecast) => view! { <SolarPage /> }.into_any(),
                Some(SettingsPage::Cameras) => view! { <CamerasPage /> }.into_any(),
                Some(SettingsPage::Push) => view! { <PushPage /> }.into_any(),
                Some(SettingsPage::MobileApp) => view! { <MobileAppPage /> }.into_any(),
                Some(SettingsPage::Alarm) => view! { <AlarmSettingsPage /> }.into_any(),
                Some(SettingsPage::WakeUp) => view! { <WakeUpSettingsPage /> }.into_any(),
                Some(SettingsPage::NetworkPresence) => {
                    view! { <NetworkSettingsPage /> }.into_any()
                }
                Some(SettingsPage::AssistantVoice) => view! { <AssistVoicePage /> }.into_any(),
                Some(SettingsPage::AssistantListening) => {
                    view! { <AssistListeningPage /> }.into_any()
                }
                Some(SettingsPage::AssistantShortcuts) => {
                    view! { <AssistShortcutsPage /> }.into_any()
                }
                Some(SettingsPage::Sound) => view! { <SoundSettingsPage /> }.into_any(),
                Some(SettingsPage::System) => view! { <SystemSettingsPage /> }.into_any(),
                Some(SettingsPage::Backup) => view! { <BackupSettingsPage /> }.into_any(),
                Some(SettingsPage::Appearance) => view! { <AppearancePage /> }.into_any(),
                Some(SettingsPage::Zigbee2mqtt) => view! { <ZigbeePage /> }.into_any(),
                Some(SettingsPage::HomeAssistant) => view! { <HomeAssistantPage /> }.into_any(),
                Some(SettingsPage::Broker) => view! { <BrokerPage /> }.into_any(),
                Some(SettingsPage::Database) => view! { <DatabasePage /> }.into_any(),
                Some(SettingsPage::Mcp) => view! { <McpPage /> }.into_any(),
                Some(SettingsPage::About) => view! { <AboutPage /> }.into_any(),
                None => {
                    view! {
                        <p class="settings__empty">{move || settings_text(lang(), T::NoSuchPage)}</p>
                        <A href="/settings" attr:class="chip settings__all">
                            {move || settings_text(lang(), T::AllSettings)}
                        </A>
                    }
                        .into_any()
                }
            }}
        </div>
    }
}

/// The hub's setup status, read once. A failed read keeps the hub's wording so the page can
/// show it instead of a form that would save over the stored values.
fn load_status() -> RwSignal<Option<Result<SetupStatus, String>>> {
    let status = RwSignal::new(None);
    spawn_local(async move {
        let result = crate::api::setup::get_setup().await.map_err(|e| e.error);
        status.try_set(Some(result));
    });
    status
}

/// Why the stored values could not be read.
fn load_failed(lang: Lang, error: String) -> impl IntoView {
    view! {
        <p class="settings__empty" role="alert">
            {format!("{} {error}", setup_text(lang, SetupText::LoadFailed))}
        </p>
    }
}

/// The home's place, edited with the wizard's form. A running hub restarts on every save, so
/// the overlay reloads this page and `on_saved` has nothing to do.
#[component]
fn LocationPage() -> impl IntoView {
    let lang = use_lang();
    let status = load_status();
    view! {
        <section class="sheet__panel">
            {move || {
                status
                    .get()
                    .map(|loaded| match loaded {
                        Ok(s) => {
                            view! {
                                <LocationForm
                                    initial=s.location
                                    applying_target="/settings/location".to_owned()
                                    on_saved=|_| {}
                                />
                            }
                                .into_any()
                        }
                        Err(e) => load_failed(lang(), e).into_any(),
                    })
            }}
        </section>
    }
}

/// The weather switch and refresh interval, edited with the wizard's form.
#[component]
fn WeatherPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <WeatherForm applying_target="/settings/weather".to_owned() />
        </section>
    }
}

/// The Solcast forecast, edited with the wizard's form.
#[component]
fn SolarPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <SolcastForm applying_target="/settings/solar-forecast".to_owned() />
        </section>
    }
}

/// The Frigate connection, edited with the wizard's form.
#[component]
fn CamerasPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <FrigateForm applying_target="/settings/cameras".to_owned() />
        </section>
    }
}

/// The Home Assistant bridge, edited with the wizard's form.
#[component]
fn HomeAssistantPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <HomeAssistantForm applying_target="/settings/home-assistant".to_owned() />
        </section>
    }
}

/// The push service-account key, edited with the wizard's form.
#[component]
fn PushPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <PushForm applying_target="/settings/push-notifications".to_owned() />
        </section>
    }
}

/// The database connection, edited with the wizard's form.
#[component]
fn DatabasePage() -> impl IntoView {
    let lang = use_lang();
    let status = load_status();
    view! {
        <section class="sheet__panel">
            {move || {
                status
                    .get()
                    .map(|loaded| match loaded {
                        Ok(s) => {
                            view! {
                                <DatabaseForm
                                    initial=s.database
                                    applying_target="/settings/database".to_owned()
                                    on_saved=|_| {}
                                />
                            }
                                .into_any()
                        }
                        Err(e) => load_failed(lang(), e).into_any(),
                    })
            }}
        </section>
    }
}

#[component]
fn AppearancePage() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    view! {
        <Panel title=T::Theme>
            <ThemeSwitch />
            <p class="settings__hint">{move || settings_text(lang(), T::ThemeHint)}</p>
        </Panel>
        <Panel title=T::EnergyView>
            <EnergyViewSwitch />
            <EnergyPreview view=Signal::derive(move || energy_view(house)) />
            <p class="settings__hint">{move || settings_text(lang(), T::EnergyViewHint)}</p>
        </Panel>
    }
}

/// The Zigbee2MQTT sub-page: the bridge, the firmware updates waiting, the counts and the way
/// to the devices list.
#[component]
pub fn ZigbeePage() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let bridge = house.bridge;
    let primary = move || {
        house
            .areas
            .with(|areas| areas.iter().map(|a| a.primary_count).sum::<usize>())
    };
    view! {
        <Panel title=T::Bridge>
            <dl class="sheet__rows">
                <Row
                    label=T::Version
                    value=move || bridge.with(|b| b.version.clone().unwrap_or_else(|| DASH.to_owned()))
                />
                <Row
                    label=T::Coordinator
                    value=move || {
                        bridge.with(|b| b.coordinator.clone().unwrap_or_else(|| DASH.to_owned()))
                    }
                />
                <Row
                    label=T::PermitJoin
                    value=move || yes_no(lang(), bridge.with(|b| b.permit_join))
                />
                <div class="sheet__row">
                    <dt>{move || settings_text(lang(), T::State)}</dt>
                    <dd>
                        <span class="settings__state">
                            <span class=move || availability_class(bridge.with(|b| b.state))></span>
                            {move || availability_text(lang(), bridge.with(|b| b.state))}
                        </span>
                    </dd>
                </div>
            </dl>
        </Panel>
        <Panel title=T::UpdatesAvailable>
            {move || {
                let pending = house.devices.with(|ds| pending_updates(ds));
                if pending.is_empty() {
                    view! {
                        <p class="settings__empty">{move || settings_text(lang(), T::AllUpToDate)}</p>
                    }
                        .into_any()
                } else {
                    view! {
                        <ul class="settings__updates">
                            {pending
                                .into_iter()
                                .map(|(d, u)| {
                                    view! {
                                        <li>
                                            <A href="/devices">{d.friendly_name.clone()}</A>
                                            <span>
                                                {format!(
                                                    "{} → {}",
                                                    u.installed.unwrap_or_default(),
                                                    u.latest.unwrap_or_default(),
                                                )}
                                            </span>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    }
                        .into_any()
                }
            }}
        </Panel>
        <Panel title=T::Counts>
            <dl class="sheet__rows">
                <Row label=T::Devices value=move || house.devices.with(Vec::len).to_string() />
                <Row label=T::Entities value=move || house.entities.with(|m| m.len()).to_string() />
                <Row label=T::PrimaryEntities value=move || primary().to_string() />
                <Row label=T::Areas value=move || house.areas.with(Vec::len).to_string() />
                <Row label=T::IgnoredTopics value=move || house.ignored.with(Vec::len).to_string() />
            </dl>
        </Panel>
        <Panel title=T::Devices>
            <p class="settings__hint">{move || settings_text(lang(), T::DevicesHint)}</p>
            <A href="/devices" attr:class="chip">
                {move || settings_text(lang(), T::OpenZ2mDevices)}
            </A>
        </Panel>
    }
}

#[component]
fn BrokerPage() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let status = load_status();
    let reason = move || match house.connection.get() {
        ConnectionStatus::Offline { reason } => Some(reason),
        _ => None,
    };
    view! {
        <Panel title=T::Connection>
            <dl class="sheet__rows">
                <Row
                    label=T::Status
                    value=move || house.connection.with(|c| connection_word(lang(), c))
                />
                {move || {
                    reason()
                        .map(|r| {
                            view! { <Row label=T::Reason value=r /> }
                        })
                }}
            </dl>
        </Panel>
        <section class="sheet__panel">
            {move || {
                status
                    .get()
                    .map(|loaded| match loaded {
                        Ok(s) => {
                            view! {
                                <MqttForm
                                    initial=s.mqtt
                                    applying_target="/settings/broker".to_owned()
                                    on_saved=|_| {}
                                />
                            }
                                .into_any()
                        }
                        Err(e) => load_failed(lang(), e).into_any(),
                    })
            }}
        </section>
    }
}

#[component]
fn McpPage() -> impl IntoView {
    let lang = use_lang();
    let origin = origin();
    let endpoint = format!("{origin}/mcp");
    view! {
        <Panel title=T::Endpoint>
            <Snippet text=endpoint />
            <dl class="sheet__rows">
                <Row
                    label=T::Transport
                    value=move || settings_text(lang(), T::TransportValue).to_owned()
                />
            </dl>
        </Panel>
        <Panel title=T::SetUpAssistant>
            <div class="snippet__list">
                <Snippet title=T::ClaudeCode text=claude_code_snippet(&origin) />
                <Snippet title=T::CodexCli text=codex_snippet(&origin) />
                <Snippet title=T::ClaudeDesktop text=claude_desktop_snippet(&origin) />
            </div>
        </Panel>
    }
}

/// Settings → About: the hub, the newest release and the release-check switch.
#[component]
pub fn AboutPage() -> impl IntoView {
    let lang = use_lang();
    let release = RwSignal::new(None::<ReleaseView>);
    let saving = RwSignal::new(false);
    let save_error = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(v) = crate::api::get_system_update().await
                && saving.try_get_untracked() == Some(false)
            {
                release.try_set(Some(v));
            }
        });
    });
    let enabled = Signal::derive(move || release.with(|r| r.as_ref().is_some_and(|r| r.enabled)));
    let toggle = Callback::new(move |on: bool| {
        if saving.get_untracked() {
            return;
        }
        let before = release.get_untracked();
        release.update(|r| {
            if let Some(r) = r {
                r.enabled = on;
                r.available &= on;
            }
        });
        saving.set(true);
        save_error.set(None);
        spawn_local(async move {
            match crate::api::set_update_check(on).await {
                Ok(saved) => {
                    release.try_set(Some(saved));
                }
                Err(e) => {
                    release.try_set(before);
                    save_error.try_set(Some(e.error));
                }
            }
            saving.try_set(false);
        });
    });
    let latest = move || {
        release
            .with(|r| r.as_ref().and_then(|r| r.latest.clone()))
            .map_or_else(|| DASH.to_owned(), |v| format!("v{v}"))
    };
    view! {
        <Panel title=T::Hub>
            <dl class="sheet__rows">
                <Row label=T::Product value=settings_text(Lang::En, T::ProductName) />
                <Row label=T::Version value=VERSION />
                <Row label=T::LatestRelease value=Signal::derive(latest) />
                <Row label=T::HubOrigin value=origin() />
            </dl>
            {move || {
                release
                    .get()
                    .filter(|r| r.available)
                    .map(|r| {
                        let version = r.latest.clone().unwrap_or_default();
                        view! {
                            <div class="about__update">
                                <p class="about__update-title">
                                    {move || update_available(lang(), &version)}
                                </p>
                                <p class="about__update-how">
                                    {move || settings_text(lang(), T::UpdateHow)}
                                </p>
                                <Snippet text=UPDATE_COMMAND.to_owned() />
                                {r
                                    .url
                                    .map(|url| {
                                        view! {
                                            <a
                                                class="about__notes"
                                                href=url
                                                target="_blank"
                                                rel="noopener"
                                            >
                                                {move || settings_text(lang(), T::ReleaseNotes)}
                                            </a>
                                        }
                                    })}
                            </div>
                        }
                    })
            }}
        </Panel>
        <Panel title=T::Updates>
            <SwitchRow
                label=Signal::derive(move || settings_text(lang(), T::CheckUpdates).to_owned())
                on=enabled
                on_toggle=toggle
                busy=saving
            />
            <p class="about__hint">{move || settings_text(lang(), T::CheckUpdatesHint)}</p>
            {move || {
                save_error.get().map(|e| view! { <p class="home-settings__error">{e}</p> })
            }}
        </Panel>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "http://192.168.1.10:8081";

    fn release(enabled: bool, available: bool) -> ReleaseView {
        ReleaseView {
            current: "0.1.25".into(),
            enabled,
            latest: Some("0.1.30".into()),
            available,
            url: None,
            checked_at: Some(1),
            error: None,
        }
    }

    #[test]
    fn about_status_says_when_an_update_is_out() {
        assert_eq!(about_status(None, Lang::En), VERSION);
        assert_eq!(about_status(Some(&release(true, false)), Lang::En), VERSION);
        assert_eq!(
            about_status(Some(&release(true, true)), Lang::En),
            format!("{VERSION} · update available")
        );
        assert_eq!(
            about_status(Some(&release(true, true)), Lang::Fr),
            format!("{VERSION} · mise à jour disponible")
        );
    }

    #[test]
    fn claude_code_snippet_has_endpoint() {
        let s = claude_code_snippet(ORIGIN);
        assert_eq!(
            s,
            "claude mcp add --transport http nidoo http://192.168.1.10:8081/mcp"
        );
    }

    #[test]
    fn codex_snippet_has_endpoint() {
        let s = codex_snippet(ORIGIN);
        assert!(s.starts_with("[mcp_servers.nidoo]\n"));
        assert!(s.contains("url = \"http://192.168.1.10:8081/mcp\""));
    }

    #[test]
    fn claude_desktop_snippet_is_json_with_origin() {
        let s = claude_desktop_snippet(ORIGIN);
        assert!(s.lines().count() > 1);
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["mcpServers"]["nidoo"]["args"][2], ORIGIN);
        assert_eq!(v["mcpServers"]["nidoo"]["command"], "<path>/nidoo");
    }

    #[test]
    fn host_drops_the_scheme() {
        assert_eq!(host(ORIGIN), "192.168.1.10:8081");
        assert_eq!(host("https://hub.local"), "hub.local");
        assert_eq!(host("—"), "—");
    }

    #[test]
    fn every_page_has_a_group() {
        let house = SettingsPage::ALL
            .iter()
            .filter(|p| p.group() == T::GroupHouse)
            .count();
        let hub = SettingsPage::ALL
            .iter()
            .filter(|p| p.group() == T::GroupHub)
            .count();
        let assistant = SettingsPage::ALL
            .iter()
            .filter(|p| p.group() == T::GroupAssistant)
            .count();
        assert_eq!(house + assistant + hub, SettingsPage::ALL.len());
        assert!(house > 0 && assistant > 0 && hub > 0);
    }

    #[test]
    fn assistant_pages_sit_in_the_assistant_group() {
        for p in [
            SettingsPage::AssistantVoice,
            SettingsPage::AssistantListening,
            SettingsPage::AssistantShortcuts,
            SettingsPage::Sound,
        ] {
            assert_eq!(p.group(), T::GroupAssistant);
        }
        assert_eq!(
            SettingsPage::from_slug("assistant-voice"),
            Some(SettingsPage::AssistantVoice)
        );
        assert_eq!(
            SettingsPage::from_slug("assistant-listening"),
            Some(SettingsPage::AssistantListening)
        );
        assert_eq!(
            SettingsPage::from_slug("assistant-shortcuts"),
            Some(SettingsPage::AssistantShortcuts)
        );
        assert_eq!(
            SettingsPage::AssistantShortcuts.title(Lang::Fr),
            "Raccourcis"
        );
        assert_eq!(
            SettingsPage::AssistantShortcuts.title(Lang::En),
            "Shortcuts"
        );
        assert_eq!(SettingsPage::from_slug("sound"), Some(SettingsPage::Sound));
        assert_eq!(SettingsPage::AssistantVoice.title(Lang::Fr), "Voix");
        assert_eq!(
            SettingsPage::AssistantListening.title(Lang::En),
            "Listening"
        );
    }

    #[test]
    fn every_page_round_trips_its_slug() {
        for page in SettingsPage::ALL {
            assert_eq!(SettingsPage::from_slug(page.slug()), Some(page));
            assert_eq!(page.href(), format!("/settings/{}", page.slug()));
        }
        assert_eq!(SettingsPage::from_slug("nope"), None);
        assert_eq!(SettingsPage::Zigbee2mqtt.title(Lang::En), "Zigbee2MQTT");
        assert_eq!(SettingsPage::About.title(Lang::Fr), "À propos");
    }

    #[test]
    fn zigbee_status_prefers_updates_over_the_bridge_state() {
        let en = |n, state| zigbee_status(Lang::En, n, state);
        assert_eq!(en(0, Availability::Online), "Online");
        assert_eq!(en(0, Availability::Offline), "Offline");
        assert_eq!(en(1, Availability::Online), "1 update");
        assert_eq!(en(3, Availability::Offline), "3 updates");
        assert_eq!(zigbee_status(Lang::Fr, 0, Availability::Online), "En ligne");
        assert_eq!(
            zigbee_status(Lang::Fr, 1, Availability::Online),
            "1 mise à jour"
        );
        assert_eq!(
            zigbee_status(Lang::Fr, 3, Availability::Offline),
            "3 mises à jour"
        );
    }
}
