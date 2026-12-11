use crate::i18n::settings::{SettingsText as T, settings_text};
use crate::i18n::{Key, Lang, text};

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
    pub const ALL: [SettingsPage; 23] = [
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

    pub(super) fn title(self, lang: Lang) -> &'static str {
        text(lang, self.key())
    }

    pub(super) fn hint(self, lang: Lang) -> &'static str {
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

    pub(super) fn href(self) -> String {
        format!("/settings/{}", self.slug())
    }

    /// The list's icon, and the accent its tile is tinted with (a `settings__icon--<tone>` class).
    pub(super) fn glyph(self) -> (&'static str, &'static str) {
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
    pub(super) fn group(self) -> T {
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
