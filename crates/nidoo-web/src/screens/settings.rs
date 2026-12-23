//! Settings: a short list of sub-pages (the home header settings, appearance, the Zigbee2MQTT bridge, the broker, how to
//! connect an AI assistant over MCP, about), each opened at `/settings/<slug>`.

use crate::components::glyph::Glyph;
use crate::icons;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use nidoo_api::{ConnectionStatus, DeviceView, ReleaseView, UpdateView};
use nidoo_core::model::Availability;

use crate::house::House;
use crate::i18n::devices::availability_text;
use crate::i18n::settings::{SettingsText as T, settings_text, updates_waiting};
use crate::i18n::setup::{SetupText, setup_text};
use crate::i18n::{Key, Lang, MobileText, mobile_text, text, use_lang};
use crate::nav::BackLink;
use crate::screens::alarm_settings::{AlarmSettingsPage, settings_status};
use crate::screens::assist_settings::AssistVoicePage;
use crate::screens::assist_shortcuts::AssistShortcutsPage;
use crate::screens::assist_status;
use crate::screens::backup_settings::BackupSettingsPage;
use crate::screens::home_settings_panel::HomeSettingsPanel;
use crate::screens::mobile_app::MobileAppPage;
use crate::screens::network_settings::{NetworkSettingsPage, watched_label};
use crate::screens::sound_settings::{self, SoundSettingsPage};
use crate::screens::speech_input::AssistListeningPage;
use crate::screens::system_settings::{self, SystemSettingsPage};
use crate::screens::wake_up_settings::WakeUpSettingsPage;
use crate::theme::Theme;

mod page;
mod pages;
mod snippets;
mod widgets;

pub use page::SettingsPage;
use pages::*;
pub use pages::{AboutPage, ZigbeePage};
pub(crate) use snippets::CopyButton;
use snippets::*;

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
                        <Glyph svg=icons::CHEVRON_RIGHT />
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
