//! FR/EN text: the setup wizard.

use super::*;

/// Fixed words of the setup wizard. Later steps add their own entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupText {
    /// The overlay shown while the hub restarts to apply a save.
    Applying,
    /// The overlay's note when the hub did not answer again in time.
    ApplyFailed,
    /// The overlay's button that waits for the hub again.
    Retry,
    /// The accessible name of the wizard's progress line.
    Progress,
    StepWelcome,
    StepMqtt,
    StepDatabase,
    StepRestore,
    StepDevices,
    StepServices,
    StepDone,
    RestoreFromBackup,
    RestoreTitle,
    RestoreLead,
    RestoreFromFtp,
    RestoreFromUpload,
    RestoreFindBackups,
    RestoreFtpUnreachable,
    RestoreNoBackups,
    RestorePick,
    RestoreFile,
    RestorePasswordLead,
    RestoreSummaryDate,
    RestoreSummaryVersion,
    RestoreSummaryFlows,
    RestoreSummaryDashboards,
    RestoreSummaryHistory,
    RestoreNow,
    Restoring,
    RestoreFailed,
    RestoreWithoutBackup,
    /// The Welcome step's title.
    WelcomeTitle,
    WelcomeLead,
    Language,
    LangEnglish,
    LangFrench,
    /// The location form's heading.
    LocationTitle,
    City,
    Country,
    Search,
    NoPlaceFound,
    /// The disclosure that holds latitude, longitude and time zone.
    CorrectCoords,
    Latitude,
    Longitude,
    TimeZone,
    LocationUse,
    /// The first of the location form's problem messages, shown under the form.
    CityRequired,
    CountryTwoLetters,
    LatitudeRange,
    LongitudeRange,
    TimeZoneUnknown,
    Next,
    Save,
    Back,
    /// The MQTT step's title and lead line.
    MqttTitle,
    MqttLead,
    DatabaseTitle,
    DatabaseLead,
    TestConnection,
    Testing,
    /// The disclosure that holds the rarely changed fields.
    Advanced,
    Host,
    Port,
    User,
    Password,
    ClientId,
    Z2mBase,
    DatabaseName,
    /// Placeholder of a password field whose value is stored; the field stays empty to keep it.
    SecretSaved,
    /// "This database already holds Nidoo history since {date}".
    HistorySince,
    PortInvalid,
    FieldRequired,
    /// The Database step's note: it has no Skip.
    NoSkipDatabase,
    /// The Settings pages' note when the stored values could not be read.
    LoadFailed,
    /// The Devices step's title and lead line.
    DevicesTitle,
    DevicesLead,
    /// "{n} devices found", and its singular form.
    DevicesFound,
    DeviceFoundOne,
    /// Shown when no device appeared; `{base}` is the Zigbee2MQTT base topic.
    NoDevicesYet,
    BackToMqtt,
    /// The discovery prefixes block (Devices step, Zigbee2MQTT settings); `{topic}` is the
    /// discovery topic Zigbee2MQTT reports.
    DiscoveryTitle,
    DiscoveryLead,
    DiscoveryPrefixes,
    DiscoveryInvalid,
    DiscoveryZ2mMissing,
    DiscoveryZ2mListed,
    DiscoveryAdd,
    Skip,
    /// Shown when moving a device to a room failed for some of its entities; `{error}` is the hub's text.
    RoomMoveIncomplete,
    /// The Services step's title and lead line.
    ServicesTitle,
    ServicesLead,
    /// A service card's state pill.
    CardSetUp,
    CardNotSetUp,
    CardSkipped,
    CardUnknown,
    CardChecking,
    /// The service cards' titles.
    SvcWeather,
    SvcSolar,
    SvcEnergy,
    SvcCameras,
    SvcPush,
    SvcClimate,
    SvcAlarm,
    /// The service cards' one-line descriptions; `{place}` is the home's place.
    DescWeatherPlace,
    DescWeatherNoPlace,
    DescSolar,
    DescEnergy,
    DescCameras,
    DescPush,
    DescClimate,
    DescAlarm,
    /// The enabled switch's label.
    SvcEnabled,
    /// The weather and Solcast forms' "notify when unreachable" switch label.
    SvcNotifyUnreachable,
    /// The hint under that switch.
    SvcNotifyUnreachableHint,
    RefreshMinutes,
    /// The weather form's problem message.
    MinutesInvalid,
    ClimateBeta,
    /// The Alarm card's note: the rest is set up later in Settings › Alarm.
    AlarmLater,
    /// The Energy card's role pickers.
    RoleGrid,
    RoleGridExport,
    RoleSolar,
    /// Shown when changing an energy role failed; `{error}` is the hub's text.
    RoleMoveFailed,
    /// Shown when the old sensor was cleared but the new one could not be set.
    RoleClearedNotSet,
    /// The Solcast form.
    SolcastKey,
    SolcastSites,
    CallsPerDay,
    CallsInvalid,
    TestSolcast,
    /// The Frigate form.
    FrigateUrl,
    MediaUrl,
    AlertsBridge,
    AlertOn,
    LiveView,
    FrigateCameras,
    CamerasAllHint,
    /// The Home Assistant form; `{n}` is a count of entities.
    HaEnabled,
    HaUrl,
    HaToken,
    HaInclude,
    HaExclude,
    HaHelp,
    HaEntities,
    /// The Push form; `{project}` is the stored key's project id.
    PushFile,
    NotAServiceAccount,
    FileReadFailed,
    PushProject,
    /// The ntfy form under the push key.
    NtfyTitle,
    NtfyHelp,
    NtfyUrl,
    NtfyTopic,
    NtfyToken,
    NtfyRemoveToken,
    NtfyHubUrl,
    NtfyHubHint,
    NtfySends,
    NtfyAlarm,
    NtfyCamera,
    NtfyFlow,
    NtfyHealth,
    DoneTitle,
    DoneLead,
    OpenHouse,
    RunSetupAgain,
    RowLocation,
    RowMqtt,
    RowDatabase,
    RowDevices,
    DevicesInRooms,
}

pub fn setup_text(lang: Lang, k: SetupText) -> &'static str {
    let (en, fr) = match k {
        SetupText::Applying => ("Applying…", "Application…"),
        SetupText::ApplyFailed => (
            "The hub did not come back. Check its log.",
            "Le hub n'est pas revenu. Consultez son journal.",
        ),
        SetupText::Retry => ("Retry", "Réessayer"),
        SetupText::Progress => ("Setup progress", "Progression de la configuration"),
        SetupText::StepWelcome => ("Welcome", "Bienvenue"),
        SetupText::StepMqtt => ("MQTT broker", "Broker MQTT"),
        SetupText::StepDatabase => ("Database", "Base de données"),
        SetupText::StepRestore => ("Restore", "Restauration"),
        SetupText::StepDevices => ("Devices", "Appareils"),
        SetupText::StepServices => ("Services", "Services"),
        SetupText::StepDone => ("Done", "Terminé"),
        SetupText::WelcomeTitle => ("Welcome to Nidoo", "Bienvenue dans Nidoo"),
        SetupText::WelcomeLead => (
            "A few questions and your home is ready. Everything can be changed later in Settings.",
            "Quelques questions et votre maison est prête. Tout peut être modifié plus tard dans les Réglages.",
        ),
        SetupText::Language => ("Language", "Langue"),
        SetupText::LangEnglish => ("English", "English"),
        SetupText::LangFrench => ("Français", "Français"),
        SetupText::LocationTitle => ("Where is your home?", "Où est votre maison ?"),
        SetupText::City => ("City", "Ville"),
        SetupText::Country => ("Country", "Pays"),
        SetupText::Search => ("Search", "Rechercher"),
        SetupText::NoPlaceFound => (
            "No place found. Enter the coordinates by hand.",
            "Aucun lieu trouvé. Saisissez les coordonnées à la main.",
        ),
        SetupText::CorrectCoords => ("Coordinates and time zone", "Coordonnées et fuseau horaire"),
        SetupText::Latitude => ("Latitude", "Latitude"),
        SetupText::Longitude => ("Longitude", "Longitude"),
        SetupText::TimeZone => ("Time zone", "Fuseau horaire"),
        SetupText::LocationUse => (
            "Used for sunrise and sunset in flows, and for the weather.",
            "Sert au lever et au coucher du soleil dans les flux, et à la météo.",
        ),
        SetupText::CityRequired => ("Enter a city.", "Saisissez une ville."),
        SetupText::CountryTwoLetters => (
            "The country is a two-letter code, such as FR.",
            "Le pays est un code à deux lettres, comme FR.",
        ),
        SetupText::LatitudeRange => (
            "Latitude is between -90 and 90.",
            "La latitude est comprise entre -90 et 90.",
        ),
        SetupText::LongitudeRange => (
            "Longitude is between -180 and 180.",
            "La longitude est comprise entre -180 et 180.",
        ),
        SetupText::TimeZoneUnknown => (
            "Unknown time zone. Use a name such as Europe/Paris.",
            "Fuseau horaire inconnu. Utilisez un nom comme Europe/Paris.",
        ),
        SetupText::Next => ("Next", "Suivant"),
        SetupText::Save => ("Save", "Enregistrer"),
        SetupText::Back => ("Back", "Retour"),
        SetupText::MqttTitle => ("Connect to your MQTT broker", "Connectez votre broker MQTT"),
        SetupText::MqttLead => (
            "Nidoo talks to your devices through MQTT. Filled in for the broker that came with Nidoo.",
            "Nidoo parle à vos appareils via MQTT. Pré-rempli pour le broker fourni avec Nidoo.",
        ),
        SetupText::DatabaseTitle => ("Connect to the database", "Connectez la base de données"),
        SetupText::DatabaseLead => (
            "TimescaleDB keeps your history and settings. Filled in for the database that came with Nidoo.",
            "TimescaleDB conserve votre historique et vos réglages. Pré-rempli pour la base fournie avec Nidoo.",
        ),
        SetupText::TestConnection => ("Test connection", "Tester la connexion"),
        SetupText::Testing => ("Testing…", "Test en cours…"),
        SetupText::Advanced => ("Advanced", "Avancé"),
        SetupText::Host => ("Host", "Hôte"),
        SetupText::Port => ("Port", "Port"),
        SetupText::User => ("User", "Utilisateur"),
        SetupText::Password => ("Password", "Mot de passe"),
        SetupText::ClientId => ("Client id", "Identifiant client"),
        SetupText::Z2mBase => ("Zigbee2MQTT base topic", "Topic de base Zigbee2MQTT"),
        SetupText::DatabaseName => ("Database", "Base de données"),
        SetupText::SecretSaved => (
            "Saved, enter a new one to replace it",
            "Enregistré, saisissez-en un nouveau pour le remplacer",
        ),
        SetupText::HistorySince => (
            "This database already holds Nidoo history since {date}.",
            "Cette base contient déjà l'historique de Nidoo depuis le {date}.",
        ),
        SetupText::PortInvalid => (
            "The port is a number from 1 to 65535.",
            "Le port est un nombre de 1 à 65535.",
        ),
        SetupText::FieldRequired => (
            "Fill in the host, the database and the user.",
            "Renseignez l'hôte, la base et l'utilisateur.",
        ),
        SetupText::NoSkipDatabase => (
            "No Skip here: the database is required.",
            "Pas de Passer ici : la base de données est obligatoire.",
        ),
        SetupText::LoadFailed => (
            "Could not read the current values:",
            "Impossible de lire les valeurs actuelles :",
        ),
        SetupText::DevicesTitle => ("Your devices", "Vos appareils"),
        SetupText::DevicesLead => (
            "Pick a room for each device. You can change this later in Settings.",
            "Choisissez une pièce pour chaque appareil. Vous pourrez la modifier plus tard dans les Réglages.",
        ),
        SetupText::DevicesFound => ("{n} devices found", "{n} appareils trouvés"),
        SetupText::DeviceFoundOne => ("1 device found", "1 appareil trouvé"),
        SetupText::NoDevicesYet => (
            "No devices yet. Check that Zigbee2MQTT publishes to this broker under {base}",
            "Aucun appareil pour l'instant. Vérifiez que Zigbee2MQTT publie sur ce broker sous {base}",
        ),
        SetupText::BackToMqtt => ("Back to MQTT settings", "Retour aux réglages MQTT"),
        SetupText::DiscoveryTitle => ("Discovery topics", "Sujets de découverte"),
        SetupText::DiscoveryLead => (
            "The hub finds devices in the Home Assistant discovery published under these prefixes. Zigbee2MQTT and most bridges use homeassistant by default.",
            "Le hub trouve les appareils dans la découverte Home Assistant publiée sous ces préfixes. Zigbee2MQTT et la plupart des passerelles utilisent homeassistant par défaut.",
        ),
        SetupText::DiscoveryPrefixes => (
            "Prefixes, separated by commas",
            "Préfixes, séparés par des virgules",
        ),
        SetupText::DiscoveryInvalid => (
            "List at least one prefix, without + or #.",
            "Indiquez au moins un préfixe, sans + ni #.",
        ),
        SetupText::DiscoveryZ2mMissing => (
            "Zigbee2MQTT publishes its discovery under {topic}, which is not in this list: its devices will have no entities.",
            "Zigbee2MQTT publie sa découverte sous {topic}, absent de cette liste : ses appareils n'auront aucune entité.",
        ),
        SetupText::DiscoveryZ2mListed => (
            "Zigbee2MQTT publishes its discovery under {topic}: the hub reads it.",
            "Zigbee2MQTT publie sa découverte sous {topic} : le hub la lit.",
        ),
        SetupText::DiscoveryAdd => ("Add {topic}", "Ajouter {topic}"),
        SetupText::Skip => ("Skip", "Passer"),
        SetupText::RoomMoveIncomplete => (
            "The move is incomplete, some entities were not moved: {error}",
            "Le déplacement est incomplet, certaines entités n'ont pas été déplacées : {error}",
        ),
        SetupText::ServicesTitle => ("Services", "Services"),
        SetupText::ServicesLead => (
            "Turn on what you use. Each one can be set up later in Settings.",
            "Activez ce que vous utilisez. Chacun pourra être configuré plus tard dans les Réglages.",
        ),
        SetupText::CardSetUp => ("Set up", "Configuré"),
        SetupText::CardNotSetUp => ("Not set up", "Non configuré"),
        SetupText::CardSkipped => ("Skipped", "Passé"),
        SetupText::CardUnknown => ("Couldn't check", "Vérification impossible"),
        SetupText::CardChecking => ("Checking…", "Vérification…"),
        SetupText::SvcWeather => ("Weather", "Météo"),
        SetupText::SvcSolar => ("Solar forecast", "Prévision solaire"),
        SetupText::SvcEnergy => ("Energy", "Énergie"),
        SetupText::SvcCameras => ("Cameras", "Caméras"),
        SetupText::SvcPush => ("Notifications", "Notifications"),
        SetupText::SvcClimate => ("Climate", "Climat"),
        SetupText::SvcAlarm => ("Alarm", "Alarme"),
        SetupText::DescWeatherPlace => (
            "Uses your home location: {place}",
            "Utilise l'emplacement de votre maison : {place}",
        ),
        SetupText::DescWeatherNoPlace => (
            "Needs your home location",
            "Nécessite l'emplacement de votre maison",
        ),
        SetupText::DescSolar => (
            "Solcast forecast for your panels",
            "Prévision Solcast pour vos panneaux",
        ),
        SetupText::DescEnergy => (
            "Which devices measure your house",
            "Quels appareils mesurent votre maison",
        ),
        SetupText::DescCameras => (
            "Frigate events and snapshots",
            "Événements et images de Frigate",
        ),
        SetupText::DescPush => ("Alerts on your phone", "Alertes sur votre téléphone"),
        SetupText::DescClimate => (
            "Heating schedules and eco mode",
            "Programmes de chauffage et mode éco",
        ),
        SetupText::DescAlarm => (
            "Sensors, sirens and remotes",
            "Capteurs, sirènes et télécommandes",
        ),
        SetupText::SvcEnabled => ("Enabled", "Activé"),
        SetupText::SvcNotifyUnreachable => {
            ("Notify me when unreachable", "Me prévenir si injoignable")
        }
        SetupText::SvcNotifyUnreachableHint => (
            "A notification after 30 minutes without an answer, and another when it is back.",
            "Une notification après 30 minutes sans réponse, puis une autre à son retour.",
        ),
        SetupText::RefreshMinutes => ("Refresh every (minutes)", "Actualiser toutes les (minutes)"),
        SetupText::MinutesInvalid => (
            "Enter a whole number of minutes, 1 or more.",
            "Saisissez un nombre entier de minutes, 1 ou plus.",
        ),
        SetupText::ClimateBeta => (
            "Beta: it drives your heating. Check your schedules before turning it on.",
            "Bêta : il pilote votre chauffage. Vérifiez vos programmes avant de l'activer.",
        ),
        SetupText::AlarmLater => (
            "Choose its sensors, sirens and delays later in Settings › Alarm.",
            "Choisissez ses capteurs, sirènes et délais plus tard dans Réglages › Alarme.",
        ),
        SetupText::RoleGrid => ("Grid, bought", "Réseau, acheté"),
        SetupText::RoleGridExport => ("Grid, sold", "Réseau, vendu"),
        SetupText::RoleSolar => ("Solar production", "Production solaire"),
        SetupText::RoleClearedNotSet => (
            "The old sensor no longer holds this role, so it is now empty. The new sensor could not be set: {error}",
            "L'ancien capteur ne porte plus ce rôle, il est donc vide. Le nouveau capteur n'a pas pu être défini : {error}",
        ),
        SetupText::RoleMoveFailed => (
            "Could not change the sensor: {error}",
            "Impossible de changer le capteur : {error}",
        ),
        SetupText::SolcastKey => ("API key", "Clé d'API"),
        SetupText::SolcastSites => ("Rooftop site ids", "Identifiants des sites de toiture"),
        SetupText::CallsPerDay => ("Calls per day", "Appels par jour"),
        SetupText::CallsInvalid => (
            "Enter a whole number of calls, 1 or more.",
            "Saisissez un nombre entier d'appels, 1 ou plus.",
        ),
        SetupText::TestSolcast => ("Test (uses 1 call)", "Tester (utilise 1 appel)"),
        SetupText::FrigateUrl => ("Frigate address", "Adresse de Frigate"),
        SetupText::HaEnabled => (
            "Bring in Home Assistant devices",
            "Importer les appareils Home Assistant",
        ),
        SetupText::HaUrl => ("Home Assistant address", "Adresse de Home Assistant"),
        SetupText::HaToken => ("Long-lived access token", "Jeton d'accès longue durée"),
        SetupText::HaInclude => (
            "Only these entities (e.g. light.*, switch.*)",
            "Seulement ces entités (ex. light.*, switch.*)",
        ),
        SetupText::HaExclude => ("Never these entities", "Jamais ces entités"),
        SetupText::HaHelp => (
            "Create the token in Home Assistant under your profile, Security tab. Devices Home Assistant reads from MQTT are skipped, so they never show twice.",
            "Créez le jeton dans Home Assistant, dans votre profil, onglet Sécurité. Les appareils que Home Assistant lit depuis MQTT sont ignorés, pour ne jamais apparaître deux fois.",
        ),
        SetupText::HaEntities => ("{n} entities to bring in", "{n} entités à importer"),
        SetupText::MediaUrl => (
            "Media URL for the phone",
            "URL des médias pour le téléphone",
        ),
        SetupText::AlertsBridge => ("Alerts", "Alertes"),
        SetupText::AlertOn => ("Alert on", "Alerter pour"),
        SetupText::LiveView => ("Live view", "Vue en direct"),
        SetupText::FrigateCameras => ("Cameras", "Caméras"),
        SetupText::CamerasAllHint => (
            "None selected means every camera.",
            "Aucune sélection signifie toutes les caméras.",
        ),
        SetupText::PushFile => (
            "Service-account key (.json)",
            "Clé de compte de service (.json)",
        ),
        SetupText::NotAServiceAccount => (
            "This file is not a service-account key: it has no project_id.",
            "Ce fichier n'est pas une clé de compte de service : il n'a pas de project_id.",
        ),
        SetupText::FileReadFailed => (
            "Could not read this file.",
            "Impossible de lire ce fichier.",
        ),
        SetupText::PushProject => ("Project: {project}", "Projet : {project}"),
        SetupText::NtfyTitle => ("ntfy", "ntfy"),
        SetupText::NtfyHelp => (
            "Also send notifications to an ntfy topic, which works without the Android app and on iPhone. Anyone who knows a topic on a public server can read it: pick a long, random one.",
            "Envoyez aussi les notifications vers un sujet ntfy, sans l'application Android et jusque sur iPhone. Sur un serveur public, qui connaît le sujet peut le lire : choisissez-en un long et aléatoire.",
        ),
        SetupText::NtfyUrl => ("Server address", "Adresse du serveur"),
        SetupText::NtfyTopic => ("Topic", "Sujet"),
        SetupText::NtfyToken => ("Access token (optional)", "Jeton d'accès (facultatif)"),
        SetupText::NtfyRemoveToken => ("Remove the saved token", "Supprimer le jeton enregistré"),
        SetupText::NtfyHubUrl => (
            "Hub address for your phone (optional)",
            "Adresse du hub pour le téléphone (facultatif)",
        ),
        SetupText::NtfyHubHint => (
            "With the hub address set, a notification opens it and a camera alert attaches its snapshot. Left empty, neither is sent.",
            "Avec l'adresse du hub, une notification l'ouvre et une alerte caméra joint son image. Sinon, ni l'une ni l'autre n'est envoyée.",
        ),
        SetupText::NtfySends => ("Send to ntfy", "Envoyer vers ntfy"),
        SetupText::NtfyAlarm => ("Alarm", "Alarme"),
        SetupText::NtfyCamera => ("Camera alerts", "Alertes caméra"),
        SetupText::NtfyFlow => (
            "Automations and other notifications",
            "Automatisations et autres notifications",
        ),
        SetupText::NtfyHealth => (
            "Device and system health",
            "État des appareils et du système",
        ),
        SetupText::DoneTitle => ("Your home is ready", "Votre maison est prête"),
        SetupText::DoneLead => (
            "Here is what is set up. You can change any of it later in Settings.",
            "Voici ce qui est configuré. Vous pourrez tout modifier plus tard dans les Réglages.",
        ),
        SetupText::OpenHouse => ("Open my house", "Ouvrir ma maison"),
        SetupText::RunSetupAgain => ("Run setup again", "Relancer la configuration"),
        SetupText::RowLocation => ("Location", "Localisation"),
        SetupText::RowMqtt => ("MQTT broker", "Broker MQTT"),
        SetupText::RowDatabase => ("Database", "Base de données"),
        SetupText::RowDevices => ("Devices", "Appareils"),
        SetupText::RestoreFromBackup => ("Restore from a backup", "Restaurer une sauvegarde"),
        SetupText::RestoreTitle => ("Restore a backup", "Restaurer une sauvegarde"),
        SetupText::RestoreLead => (
            "Choose where your backup is. The hub restores it, then restarts.",
            "Choisissez où se trouve votre sauvegarde. Le hub la restaure, puis redémarre.",
        ),
        SetupText::RestoreFromFtp => ("From an FTP server", "Depuis un serveur FTP"),
        SetupText::RestoreFromUpload => ("Upload a file", "Envoyer un fichier"),
        SetupText::RestoreFindBackups => ("Find backups", "Chercher les sauvegardes"),
        SetupText::RestoreFtpUnreachable => (
            "Can't reach the FTP server. Is it switched on?",
            "Impossible de joindre le serveur FTP. Est-il allumé ?",
        ),
        SetupText::RestoreNoBackups => (
            "No backup found in this folder.",
            "Aucune sauvegarde dans ce dossier.",
        ),
        SetupText::RestorePick => ("Choose a backup", "Choisissez une sauvegarde"),
        SetupText::RestoreFile => ("Backup file", "Fichier de sauvegarde"),
        SetupText::RestorePasswordLead => (
            "Enter the password the backup was made with.",
            "Saisissez le mot de passe avec lequel la sauvegarde a été faite.",
        ),
        SetupText::RestoreSummaryDate => ("Backup date", "Date de la sauvegarde"),
        SetupText::RestoreSummaryVersion => ("Nidoo version", "Version de Nidoo"),
        SetupText::RestoreSummaryFlows => ("Automations", "Automatisations"),
        SetupText::RestoreSummaryDashboards => ("Dashboards", "Tableaux de bord"),
        SetupText::RestoreSummaryHistory => ("History", "Historique"),
        SetupText::RestoreNow => ("Restore", "Restaurer"),
        SetupText::Restoring => ("Restoring…", "Restauration en cours…"),
        SetupText::RestoreFailed => ("The restore failed", "La restauration a échoué"),
        SetupText::RestoreWithoutBackup => {
            ("Set up without a backup", "Configurer sans sauvegarde")
        }
        SetupText::DevicesInRooms => (
            "{n} found, {m} in rooms",
            "{n} trouvés, {m} dans des pièces",
        ),
    };
    match lang {
        Lang::En => en,
        Lang::Fr => fr,
    }
}

/// A translator for [`SetupText`] bound to the language in context (reactive).
pub fn use_setup_text() -> impl Fn(SetupText) -> &'static str + Copy + 'static {
    let lang = use_lang();
    move |k| setup_text(lang(), k)
}

/// The restore summary's line for Zigbee2MQTT data of `size` (already formatted) in the backup.
pub fn restore_includes_z2m(lang: Lang, size: &str) -> String {
    match lang {
        Lang::En => format!(
            "Includes Zigbee2MQTT data ({size}). You can download it from Settings → Backup once restored. To bring your Zigbee network back, put the Zigbee2MQTT data into its folder before starting it — see the backup guide."
        ),
        Lang::Fr => format!(
            "Contient les données Zigbee2MQTT ({size}). Vous pourrez les télécharger dans Réglages → Sauvegarde après la restauration. Pour retrouver votre réseau Zigbee, remettez les données Zigbee2MQTT dans son dossier avant de le démarrer — voir le guide des sauvegardes."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_translated() {
        assert_table(
            &[
                SetupText::Applying,
                SetupText::ApplyFailed,
                SetupText::Retry,
                SetupText::Progress,
                SetupText::StepWelcome,
                SetupText::StepMqtt,
                SetupText::StepDatabase,
                SetupText::StepRestore,
                SetupText::StepDevices,
                SetupText::StepServices,
                SetupText::StepDone,
                SetupText::WelcomeTitle,
                SetupText::WelcomeLead,
                SetupText::Language,
                SetupText::LangEnglish,
                SetupText::LangFrench,
                SetupText::LocationTitle,
                SetupText::City,
                SetupText::Country,
                SetupText::Search,
                SetupText::NoPlaceFound,
                SetupText::CorrectCoords,
                SetupText::Latitude,
                SetupText::Longitude,
                SetupText::TimeZone,
                SetupText::LocationUse,
                SetupText::CityRequired,
                SetupText::CountryTwoLetters,
                SetupText::LatitudeRange,
                SetupText::LongitudeRange,
                SetupText::TimeZoneUnknown,
                SetupText::Next,
                SetupText::Save,
                SetupText::Back,
                SetupText::MqttTitle,
                SetupText::MqttLead,
                SetupText::DatabaseTitle,
                SetupText::DatabaseLead,
                SetupText::TestConnection,
                SetupText::Testing,
                SetupText::Advanced,
                SetupText::Host,
                SetupText::Port,
                SetupText::User,
                SetupText::Password,
                SetupText::ClientId,
                SetupText::Z2mBase,
                SetupText::DatabaseName,
                SetupText::SecretSaved,
                SetupText::HistorySince,
                SetupText::PortInvalid,
                SetupText::FieldRequired,
                SetupText::NoSkipDatabase,
                SetupText::LoadFailed,
                SetupText::DevicesTitle,
                SetupText::DevicesLead,
                SetupText::DevicesFound,
                SetupText::DeviceFoundOne,
                SetupText::NoDevicesYet,
                SetupText::BackToMqtt,
                SetupText::DiscoveryTitle,
                SetupText::DiscoveryLead,
                SetupText::DiscoveryPrefixes,
                SetupText::DiscoveryInvalid,
                SetupText::DiscoveryZ2mMissing,
                SetupText::DiscoveryZ2mListed,
                SetupText::DiscoveryAdd,
                SetupText::Skip,
                SetupText::RoomMoveIncomplete,
                SetupText::ServicesTitle,
                SetupText::ServicesLead,
                SetupText::CardSetUp,
                SetupText::CardNotSetUp,
                SetupText::CardSkipped,
                SetupText::CardUnknown,
                SetupText::CardChecking,
                SetupText::SvcWeather,
                SetupText::SvcSolar,
                SetupText::SvcEnergy,
                SetupText::SvcCameras,
                SetupText::SvcPush,
                SetupText::SvcClimate,
                SetupText::SvcAlarm,
                SetupText::DescWeatherPlace,
                SetupText::DescWeatherNoPlace,
                SetupText::DescSolar,
                SetupText::DescEnergy,
                SetupText::DescCameras,
                SetupText::DescPush,
                SetupText::DescClimate,
                SetupText::DescAlarm,
                SetupText::SvcEnabled,
                SetupText::SvcNotifyUnreachable,
                SetupText::SvcNotifyUnreachableHint,
                SetupText::RefreshMinutes,
                SetupText::MinutesInvalid,
                SetupText::ClimateBeta,
                SetupText::AlarmLater,
                SetupText::RoleGrid,
                SetupText::RoleGridExport,
                SetupText::RoleSolar,
                SetupText::RoleMoveFailed,
                SetupText::RoleClearedNotSet,
                SetupText::SolcastKey,
                SetupText::SolcastSites,
                SetupText::CallsPerDay,
                SetupText::CallsInvalid,
                SetupText::TestSolcast,
                SetupText::FrigateUrl,
                SetupText::MediaUrl,
                SetupText::AlertsBridge,
                SetupText::AlertOn,
                SetupText::LiveView,
                SetupText::FrigateCameras,
                SetupText::CamerasAllHint,
                SetupText::HaEnabled,
                SetupText::HaUrl,
                SetupText::HaToken,
                SetupText::HaInclude,
                SetupText::HaExclude,
                SetupText::HaHelp,
                SetupText::HaEntities,
                SetupText::PushFile,
                SetupText::NotAServiceAccount,
                SetupText::FileReadFailed,
                SetupText::PushProject,
                SetupText::NtfyTitle,
                SetupText::NtfyHelp,
                SetupText::NtfyUrl,
                SetupText::NtfyTopic,
                SetupText::NtfyToken,
                SetupText::NtfyRemoveToken,
                SetupText::NtfyHubUrl,
                SetupText::NtfyHubHint,
                SetupText::NtfySends,
                SetupText::NtfyAlarm,
                SetupText::NtfyCamera,
                SetupText::NtfyFlow,
                SetupText::NtfyHealth,
                SetupText::DoneTitle,
                SetupText::DoneLead,
                SetupText::OpenHouse,
                SetupText::RunSetupAgain,
                SetupText::RowLocation,
                SetupText::RowMqtt,
                SetupText::RowDatabase,
                SetupText::RowDevices,
                SetupText::DevicesInRooms,
                SetupText::RestoreFromBackup,
                SetupText::RestoreTitle,
                SetupText::RestoreLead,
                SetupText::RestoreFromFtp,
                SetupText::RestoreFromUpload,
                SetupText::RestoreFindBackups,
                SetupText::RestoreFtpUnreachable,
                SetupText::RestoreNoBackups,
                SetupText::RestorePick,
                SetupText::RestoreFile,
                SetupText::RestorePasswordLead,
                SetupText::RestoreSummaryDate,
                SetupText::RestoreSummaryVersion,
                SetupText::RestoreSummaryFlows,
                SetupText::RestoreSummaryDashboards,
                SetupText::RestoreSummaryHistory,
                SetupText::RestoreNow,
                SetupText::Restoring,
                SetupText::RestoreFailed,
                SetupText::RestoreWithoutBackup,
            ],
            setup_text,
            &[
                SetupText::StepServices,
                SetupText::LangEnglish,
                SetupText::LangFrench,
                SetupText::Latitude,
                SetupText::Longitude,
                SetupText::Port,
                SetupText::Z2mBase,
                SetupText::ServicesTitle,
                SetupText::SvcPush,
                SetupText::FrigateCameras,
                SetupText::NtfyTitle,
            ],
        );
    }
}

#[cfg(test)]
mod restore_z2m_tests {
    use super::*;

    #[test]
    fn the_summary_line_names_the_size_in_both_languages() {
        assert_eq!(
            restore_includes_z2m(Lang::En, "2 MB"),
            "Includes Zigbee2MQTT data (2 MB). You can download it from Settings → Backup once restored. To bring your Zigbee network back, put the Zigbee2MQTT data into its folder before starting it — see the backup guide."
        );
        let fr = restore_includes_z2m(Lang::Fr, "2 Mo");
        assert!(fr.starts_with("Contient les données Zigbee2MQTT (2 Mo)."));
        assert!(fr.ends_with("voir le guide des sauvegardes."), "{fr}");
    }
}
