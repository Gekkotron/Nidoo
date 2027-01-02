//! FR/EN text: Settings › System, the hub's uptime, machine figures and services.

use super::*;

/// A fixed word or sentence of the system page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemText {
    Up,
    Down,
    Unknown,
    Since,
    UpOver30Days,
    Restart,
    Restarts,
    Cpu,
    Ram,
    Disk,
    Temperature,
    Devices,
    Entities,
    Retained,
    CommandsToday,
    HistoryDrops,
    EngineLag,
    FlowFailures,
    NoneYet,
    SinceStart,
    Broker,
    Zigbee,
    Database,
    Hub,
    DatabaseSize,
    NotifyMe,
    NotifyHint,
    Loading,
    CouldNotLoad,
    UnitDay,
    UnitHour,
    UnitMinute,
    UnitGb,
    UnitMb,
    Back,
    Server,
    HubLine,
    RestartsHeading,
    NoRestarts,
    DownFor,
    StopClean,
    StopUnexpected,
    StopTaskFailed,
    TaskSeparator,
    StopFirst,
    UnitSecond,
    SupervisorTitle,
    SupervisorHint,
    Supervise,
    SupervisorRecovered,
    WatchDiagnostic,
    Sensitivity,
    SensitivityLow,
    SensitivityNormal,
    SensitivityHigh,
    IgnoredSensors,
    AddSensor,
    Unignore,
    OpenProblems,
    NoProblems,
    Mute,
    NeedsDatabase,
    CheckStuck,
    CheckSilent,
    CheckImpossible,
    For,
    LogsHeading,
    NoLogs,
    LevelError,
    LevelWarn,
    LevelInfo,
    LevelDebug,
    Refresh,
}

/// A fixed word of the system page.
pub fn system_text(lang: Lang, k: SystemText) -> &'static str {
    use SystemText::*;
    let (en, fr) = match k {
        Up => ("Up", "En marche"),
        Down => ("Down", "Arrêté"),
        Unknown => ("unknown", "inconnu"),
        Since => ("since", "depuis"),
        UpOver30Days => ("up over 30 days", "de disponibilité sur 30 jours"),
        Restart => ("restart", "redémarrage"),
        Restarts => ("restarts", "redémarrages"),
        Cpu => ("CPU", "Processeur"),
        Ram => ("RAM", "Mémoire"),
        Disk => ("Disk", "Disque"),
        Temperature => ("Temperature", "Température"),
        Devices => ("Devices", "Appareils"),
        Entities => ("entities", "entités"),
        Retained => ("Retained", "Retenus"),
        CommandsToday => ("Commands today", "Commandes du jour"),
        HistoryDrops => ("History drops", "Pertes d'historique"),
        EngineLag => ("Engine lag", "Retards du moteur"),
        FlowFailures => ("Flow failures", "Échecs de flows"),
        NoneYet => ("never", "jamais"),
        SinceStart => ("since start", "depuis le démarrage"),
        Broker => ("Broker", "Broker MQTT"),
        Zigbee => ("Zigbee2MQTT", "Zigbee2MQTT"),
        Database => ("Database", "Base de données"),
        Hub => ("hub", "hub"),
        DatabaseSize => ("database", "base"),
        NotifyMe => ("Notify me", "Me prévenir"),
        NotifyHint => (
            "Send a push when the broker, Zigbee2MQTT or the database stays down, or the hub restarts unexpectedly.",
            "Envoie une alerte quand le broker, Zigbee2MQTT ou la base reste hors service, ou que le hub redémarre sans prévenir.",
        ),
        Loading => ("Loading…", "Chargement…"),
        CouldNotLoad => (
            "Could not load the system health",
            "Impossible de charger la santé du système",
        ),
        UnitDay => ("d", "j"),
        UnitHour => ("h", "h"),
        UnitMinute => ("min", "min"),
        UnitGb => ("GB", "Go"),
        UnitMb => ("MB", "Mo"),
        Back => ("Back", "Retour"),
        Server => ("Server", "Serveur"),
        HubLine => ("Hub", "Hub"),
        RestartsHeading => ("Restarts", "Redémarrages"),
        NoRestarts => ("No restart recorded", "Aucun redémarrage enregistré"),
        DownFor => ("down", "arrêt de"),
        StopClean => ("Clean stop", "Arrêt propre"),
        StopUnexpected => ("Unexpected stop", "Arrêt inattendu"),
        StopTaskFailed => ("Task failed", "Tâche en échec"),
        TaskSeparator => (": ", " : "),
        StopFirst => ("First start", "Premier démarrage"),
        UnitSecond => ("s", "s"),
        SupervisorTitle => ("Sensor supervisor", "Surveillance des capteurs"),
        SupervisorHint => (
            "Flags numeric sensors that look stuck, stop reporting or read an impossible value. Diagnostic sensors, such as a Zigbee link quality, are left out unless you watch them. Each sensor learns its own normal from 14 days of history.",
            "Repère les capteurs numériques qui semblent bloqués, ne donnent plus de nouvelles ou affichent une valeur impossible. Les capteurs de diagnostic, comme la qualité de liaison Zigbee, sont exclus sauf si vous les surveillez. Chaque capteur apprend son fonctionnement normal sur 14 jours d'historique.",
        ),
        Supervise => ("Supervise sensors", "Surveiller les capteurs"),
        SupervisorRecovered => (
            "Tell me when it is back to normal",
            "M'avertir du retour à la normale",
        ),
        WatchDiagnostic => (
            "Watch diagnostic sensors",
            "Surveiller les capteurs de diagnostic",
        ),
        Sensitivity => ("Sensitivity", "Sensibilité"),
        SensitivityLow => ("Low", "Faible"),
        SensitivityNormal => ("Normal", "Normale"),
        SensitivityHigh => ("High", "Élevée"),
        IgnoredSensors => ("Ignored sensors", "Capteurs ignorés"),
        AddSensor => ("Add", "Ajouter"),
        Unignore => ("Stop ignoring", "Ne plus ignorer"),
        OpenProblems => ("Open problems", "Problèmes en cours"),
        NoProblems => (
            "Every sensor looks fine",
            "Tous les capteurs semblent normaux",
        ),
        Mute => ("Mute", "Ignorer"),
        NeedsDatabase => ("Needs the database", "Nécessite la base de données"),
        CheckStuck => ("stuck", "bloquée"),
        CheckSilent => ("silent", "muette"),
        CheckImpossible => ("impossible value", "valeur impossible"),
        For => ("for", "depuis"),
        LogsHeading => ("Logs", "Journal"),
        NoLogs => (
            "No log line at this level yet",
            "Aucune ligne de journal à ce niveau",
        ),
        LevelError => ("Errors", "Erreurs"),
        LevelWarn => ("Warnings", "Alertes"),
        LevelInfo => ("Info", "Infos"),
        LevelDebug => ("Debug", "Debug"),
        Refresh => ("Refresh", "Actualiser"),
    };
    if lang == Lang::Fr { fr } else { en }
}

/// A core task's display name for the restart list; an unknown id is shown as is.
pub fn task_name(lang: Lang, id: &str) -> String {
    let (en, fr) = match id {
        "mqtt link" => ("MQTT link", "Liaison MQTT"),
        "http server" => ("Web server", "Serveur web"),
        "flow engine" => ("Flow engine", "Moteur de flows"),
        "alarm" => ("Alarm", "Alarme"),
        "push retry" => ("Push sender", "Envoi des alertes"),
        "climate" => ("Climate controller", "Régulation du climat"),
        "network" => ("Network monitor", "Surveillance du réseau"),
        "weather" => ("Weather feed", "Flux météo"),
        "solar" => ("Solar forecast", "Prévision solaire"),
        "outage watch" => ("Outage watch", "Suivi des pannes"),
        "system" => ("System monitor", "Suivi du système"),
        "supervisor" => ("Sensor supervisor", "Surveillance des capteurs"),
        "acl tail" => ("Broker log watch", "Suivi du journal du broker"),
        "history writer" => ("History writer", "Écriture de l'historique"),
        "history rollup" => ("History rollup", "Agrégation de l'historique"),
        other => return other.to_owned(),
    };
    if lang == Lang::Fr { fr } else { en }.to_owned()
}

/// The supervisor card's learning line: "Learning: 3 sensors have less than 7 days of history".
pub fn learning_line(lang: Lang, n: u32) -> String {
    match (lang, n) {
        (Lang::Fr, 1) => "Apprentissage : 1 capteur a moins de 7 jours d'historique".to_owned(),
        (Lang::Fr, n) => format!("Apprentissage : {n} capteurs ont moins de 7 jours d'historique"),
        (_, 1) => "Learning: 1 sensor has less than 7 days of history".to_owned(),
        (_, n) => format!("Learning: {n} sensors have less than 7 days of history"),
    }
}

/// The text table for the current language.
pub fn use_system_text() -> impl Fn(SystemText) -> &'static str + Copy + 'static {
    let lang = use_lang();
    move |k| system_text(lang(), k)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adding a variant without listing it in `ALL` fails to compile here.
    const fn listed(k: SystemText) -> bool {
        use SystemText::*;
        match k {
            Up | Down | Unknown | Since | UpOver30Days | Restart | Restarts | Cpu | Ram | Disk
            | Temperature | Devices | Entities | Retained | CommandsToday | HistoryDrops
            | EngineLag | FlowFailures | NoneYet | SinceStart | Broker | Zigbee | Database
            | Hub | DatabaseSize | NotifyMe | NotifyHint | Loading | CouldNotLoad | UnitDay
            | UnitHour | UnitMinute | UnitGb | UnitMb | Back | Server | HubLine
            | RestartsHeading | NoRestarts | DownFor | StopClean | StopUnexpected
            | StopTaskFailed | TaskSeparator | StopFirst | UnitSecond | SupervisorTitle
            | SupervisorHint | Supervise | SupervisorRecovered | WatchDiagnostic | Sensitivity
            | SensitivityLow | SensitivityNormal | SensitivityHigh | IgnoredSensors | AddSensor
            | Unignore | OpenProblems | NoProblems | Mute | NeedsDatabase | CheckStuck
            | CheckSilent | CheckImpossible | For | LogsHeading | NoLogs | LevelError
            | LevelWarn | LevelInfo | LevelDebug | Refresh => true,
        }
    }

    const ALL: &[SystemText] = {
        use SystemText::*;
        &[
            Up,
            Down,
            Unknown,
            Since,
            UpOver30Days,
            Restart,
            Restarts,
            Cpu,
            Ram,
            Disk,
            Temperature,
            Devices,
            Entities,
            Retained,
            CommandsToday,
            HistoryDrops,
            EngineLag,
            FlowFailures,
            NoneYet,
            SinceStart,
            Broker,
            Zigbee,
            Database,
            Hub,
            DatabaseSize,
            NotifyMe,
            NotifyHint,
            Loading,
            CouldNotLoad,
            UnitDay,
            UnitHour,
            UnitMinute,
            UnitGb,
            UnitMb,
            Back,
            Server,
            HubLine,
            RestartsHeading,
            NoRestarts,
            DownFor,
            StopClean,
            StopUnexpected,
            StopTaskFailed,
            TaskSeparator,
            StopFirst,
            UnitSecond,
            SupervisorTitle,
            SupervisorHint,
            Supervise,
            SupervisorRecovered,
            WatchDiagnostic,
            Sensitivity,
            SensitivityLow,
            SensitivityNormal,
            SensitivityHigh,
            IgnoredSensors,
            AddSensor,
            Unignore,
            OpenProblems,
            NoProblems,
            Mute,
            NeedsDatabase,
            CheckStuck,
            CheckSilent,
            CheckImpossible,
            For,
            LogsHeading,
            NoLogs,
            LevelError,
            LevelWarn,
            LevelInfo,
            LevelDebug,
            Refresh,
        ]
    };

    #[test]
    fn task_names_are_translated_and_unknown_ids_pass_through() {
        assert_eq!(task_name(Lang::En, "flow engine"), "Flow engine");
        assert_eq!(task_name(Lang::Fr, "flow engine"), "Moteur de flows");
        assert_eq!(task_name(Lang::Fr, "mystery"), "mystery");
    }

    #[test]
    fn system_copy_has_both_languages() {
        assert!(ALL.iter().all(|&k| listed(k)));
        crate::i18n::assert_table(
            ALL,
            system_text,
            &[
                SystemText::Zigbee,
                SystemText::Hub,
                SystemText::UnitHour,
                SystemText::UnitMinute,
                SystemText::HubLine,
                SystemText::UnitSecond,
                SystemText::LevelDebug,
            ],
        );
    }
}
