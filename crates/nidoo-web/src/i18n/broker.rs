//! FR/EN text: the broker logins panel in Settings → System.

use super::*;

/// A fixed word or sentence of the broker logins panel. Sentences that name a shell command or a
/// file are split around it: the command is shown as code, outside the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrokerText {
    Title,
    /// Before `log_dest topic`.
    NoLogBefore,
    /// After `log_dest topic`.
    NoLogAfter,
    NoSharedClients,
    SharedClients,
    /// "Clients connected before {date} show up once they reconnect:", up to the command.
    ReconnectBefore,
    /// After the date, up to the command.
    ReconnectMid,
    /// Same sentence when the hub has no watch start to name.
    ReconnectEarlier,
    /// After `docker compose restart mosquitto`.
    ReconnectAfter,
    /// Before `data/bundled.json`.
    LoginsBefore,
    /// After `data/bundled.json`, up to the list of logins.
    LoginsAfter,
    Change,
    ConfirmChange,
    ConfirmYes,
    ConfirmNo,
    /// Before `docker compose kill -s HUP mosquitto`.
    ReloadBefore,
    /// After `docker compose kill -s HUP mosquitto`.
    ReloadAfter,
    Cancel,
}

/// A fixed word or sentence of the broker logins panel.
pub fn broker_text(lang: Lang, k: BrokerText) -> &'static str {
    use BrokerText::*;
    let (en, fr) = match k {
        Title => ("Broker logins", "Accès au broker"),
        NoLogBefore => (
            "The broker sends the hub no log. Add",
            "Le broker n'envoie aucun journal au hub. Ajoutez",
        ),
        NoLogAfter => (
            "to mosquitto.conf, then restart the broker.",
            "à mosquitto.conf, puis redémarrez le broker.",
        ),
        NoSharedClients => (
            "No other client uses the hub's login.",
            "Aucun autre client n'utilise l'accès du hub.",
        ),
        SharedClients => (
            "These clients still connect with the hub's own login:",
            "Ces clients se connectent encore avec l'accès propre du hub :",
        ),
        ReconnectBefore => ("Clients connected before", "Les clients connectés avant le"),
        ReconnectMid => (
            "show up once they reconnect:",
            "apparaissent dès leur reconnexion :",
        ),
        ReconnectEarlier => (
            "Clients connected earlier show up once they reconnect:",
            "Les clients déjà connectés apparaissent dès leur reconnexion :",
        ),
        ReconnectAfter => ("makes them all reconnect.", "les fait tous se reconnecter."),
        LoginsBefore => (
            "Each client's own login and password are in",
            "L'identifiant et le mot de passe propres à chaque client sont dans",
        ),
        LoginsAfter => ("on the host:", "sur l'hôte :"),
        Change => (
            "Change the hub's password",
            "Changer le mot de passe du hub",
        ),
        ConfirmChange => (
            "Every client still listed loses the broker at its next reload. Change the password?",
            "Chaque client encore listé perd le broker à son prochain rechargement. Changer le mot de passe ?",
        ),
        ConfirmYes => ("Change", "Changer"),
        ConfirmNo => ("Keep", "Garder"),
        ReloadBefore => (
            "Reload the broker on the host:",
            "Rechargez le broker sur l'hôte :",
        ),
        ReloadAfter => (
            "The hub switches to the new password by itself and restarts.",
            "Le hub passe seul au nouveau mot de passe et redémarre.",
        ),
        Cancel => ("Cancel", "Annuler"),
    };
    if lang == Lang::Fr { fr } else { en }
}

/// The text table for the current language.
pub fn use_broker_text() -> impl Fn(BrokerText) -> &'static str + Copy + 'static {
    let lang = use_lang();
    move |k| broker_text(lang(), k)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adding a variant without listing it in `ALL` fails to compile here.
    const fn listed(k: BrokerText) -> bool {
        use BrokerText::*;
        match k {
            Title | NoLogBefore | NoLogAfter | NoSharedClients | SharedClients
            | ReconnectBefore | ReconnectMid | ReconnectEarlier | ReconnectAfter | LoginsBefore
            | LoginsAfter | Change | ConfirmChange | ConfirmYes | ConfirmNo | ReloadBefore
            | ReloadAfter | Cancel => true,
        }
    }

    const ALL: &[BrokerText] = {
        use BrokerText::*;
        &[
            Title,
            NoLogBefore,
            NoLogAfter,
            NoSharedClients,
            SharedClients,
            ReconnectBefore,
            ReconnectMid,
            ReconnectEarlier,
            ReconnectAfter,
            LoginsBefore,
            LoginsAfter,
            Change,
            ConfirmChange,
            ConfirmYes,
            ConfirmNo,
            ReloadBefore,
            ReloadAfter,
            Cancel,
        ]
    };

    #[test]
    fn broker_copy_has_both_languages() {
        assert!(ALL.iter().all(|&k| listed(k)));
        crate::i18n::assert_table(ALL, broker_text, &[]);
    }
}
