//! The assistant's timers: kept in memory, each a task that sleeps, then says on the speaker
//! satellites of its room that it is done. A restart of the hub drops them.

use std::sync::Arc;
use std::time::Duration;

use nidoo_assist::TimerView;
use nidoo_assist::reply::timer_done;
use nidoo_core::flow::Lang;
use tokio::task::AbortHandle;

use crate::hub::Hub;
use crate::sound::{SpeakTarget, speaking_satellites};

/// A running timer and the task that rings it.
#[derive(Debug)]
pub(crate) struct Running {
    pub(crate) view: TimerView,
    abort: AbortHandle,
}

/// The running timers, soonest first.
#[derive(Debug, Default)]
pub(crate) struct Timers {
    running: std::sync::Mutex<Vec<Running>>,
}

impl Timers {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Running>> {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The running timers as the assistant plans against them, soonest first.
    pub(crate) fn views(&self) -> Vec<TimerView> {
        self.lock().iter().map(|r| r.view.clone()).collect()
    }

    fn push(&self, running: Running) {
        let mut all = self.lock();
        all.push(running);
        all.sort_by_key(|r| r.view.ends_at);
    }

    fn remove(&self, id: &str) -> Option<Running> {
        let mut all = self.lock();
        let at = all.iter().position(|r| r.view.id == id)?;
        Some(all.remove(at))
    }

    /// Stops timer `id`; `false` when it is not running.
    pub(crate) fn cancel(&self, id: &str) -> bool {
        match self.remove(id) {
            Some(running) => {
                running.abort.abort();
                true
            }
            None => false,
        }
    }
}

impl Hub {
    /// Why a timer could not ring in `area`, in `lang`: no speech set up, or no satellite that
    /// can speak there. `None` when it can.
    pub(crate) fn timer_blocked(&self, area: &str, lang: Lang) -> Option<(String, String)> {
        let fr_en = |fr: &str, en: &str| {
            let said = match lang {
                Lang::Fr => fr,
                Lang::En => en,
            };
            Some((said.to_owned(), en.to_owned()))
        };
        if self.tts().is_none() {
            return fr_en(
                "la voix du hub n'est pas configurée",
                "the hub's voice is not set up",
            );
        }
        if speaking_satellites(&self.read(), &SpeakTarget::Room(area.to_owned())).is_err() {
            return fr_en(
                "aucune enceinte ne peut parler dans cette pièce",
                "no speaker can talk in this room",
            );
        }
        None
    }

    /// Starts a timer of `secs` seconds that rings in `area`, said in `lang`; its id.
    pub(crate) fn start_timer(
        self: &Arc<Self>,
        area: &str,
        secs: u32,
        lang: Lang,
        now: u64,
    ) -> String {
        let id = super::hub::new_id();
        let hub = Arc::clone(self);
        let (ring_id, ring_area) = (id.clone(), area.to_owned());
        let task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(u64::from(secs))).await;
            hub.assist.timers.remove(&ring_id);
            hub.ring(&ring_area, secs, lang).await;
        });
        self.assist.timers.push(Running {
            view: TimerView {
                id: id.clone(),
                area: area.to_owned(),
                secs,
                ends_at: now + u64::from(secs),
            },
            abort: task.abort_handle(),
        });
        id
    }

    /// Says that a timer of `secs` seconds is done on the speakers of `area`: in English with
    /// the English voice when one is set up, else with the house voice.
    async fn ring(&self, area: &str, secs: u32, lang: Lang) {
        let text = timer_done(secs, lang);
        let target = || SpeakTarget::Room(area.to_owned());
        if lang == Lang::En {
            match self
                .speak_in(target(), &text, Some("en".into()), None)
                .await
            {
                Ok(_) => return,
                Err(e) => tracing::debug!(%area, "no English voice, the house one rings: {e}"),
            }
        }
        if let Err(e) = self.speak_in(target(), &text, None, None).await {
            tracing::warn!(%area, "a finished timer could not be said: {e}");
        }
    }
}
