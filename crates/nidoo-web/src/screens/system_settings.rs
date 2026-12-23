//! The Settings → System page: how long the hub has been up, the machine's load and storage,
//! house counters and the state of the services it depends on.

use crate::components::glyph::Glyph;
use crate::icons;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_location;
use nidoo_api::system::ids;
use nidoo_api::{
    HistoryRange, RestartView, ServiceState, ServiceView, StopKind, SystemService, SystemView,
};

use crate::api;
use crate::components::sparkline::SparklinePair;
use crate::components::system_chart::SystemChart;
use crate::i18n::format::{date_time, decimal, decimal_grouped, local_date_time};
use crate::i18n::history::range_chip;
use crate::i18n::{Lang, SystemText, system_text, task_name, use_lang, use_system_text};
use crate::screens::alarm_settings::SwitchRow;
use crate::screens::broker_logins::BrokerLogins;
use crate::screens::system_logs::LogsPanel;
use crate::screens::system_supervisor::SupervisorCard;

/// How often the view is fetched again while the page is open.
const REFRESH_MS: u32 = 60_000;

/// This page's address; the chart and restart views are `?show=` on it.
const HREF: &str = "/settings/system";

fn now_secs() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}

/// A span of `secs` seconds as "12 d 4 h", "3 h 5 min" or "4 min".
pub fn uptime_text(lang: Lang, secs: u64) -> String {
    let t = |k| system_text(lang, k);
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!(
            "{d} {} {h} {}",
            t(SystemText::UnitDay),
            t(SystemText::UnitHour)
        )
    } else if h > 0 {
        format!(
            "{h} {} {m} {}",
            t(SystemText::UnitHour),
            t(SystemText::UnitMinute)
        )
    } else {
        format!("{m} {}", t(SystemText::UnitMinute))
    }
}

/// The Settings list's status for this page: "Up 12 d 4 h"; `now` is Unix seconds.
pub fn status_label(view: &SystemView, now: u64, lang: Lang) -> String {
    format!(
        "{} {}",
        system_text(lang, SystemText::Up),
        uptime_text(lang, now.saturating_sub(view.started_at))
    )
}

/// A percentage as "23 %".
fn percent(lang: Lang, v: f64) -> String {
    format!("{} %", whole(lang, v))
}

/// `v` rounded to a whole number, never "-0".
fn whole(lang: Lang, v: f64) -> String {
    let r = v.round();
    decimal(lang, if r == 0.0 { 0.0 } else { r }, 0)
}

/// A byte count as "180 MB", or "3.2 GB" from one gigabyte up, in decimal units (like the
/// hub's sensors).
pub(crate) fn size(lang: Lang, bytes: u64) -> String {
    const GB: f64 = 1e9;
    const MB: f64 = 1e6;
    let b = bytes as f64;
    if b >= GB {
        format!(
            "{} {}",
            decimal(lang, b / GB, 1),
            system_text(lang, SystemText::UnitGb)
        )
    } else {
        format!(
            "{} {}",
            decimal(lang, (b / MB).round(), 0),
            system_text(lang, SystemText::UnitMb)
        )
    }
}

/// `used` of `total` as a whole percentage; `None` when the total is 0.
fn share(used: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| used as f64 * 100.0 / total as f64)
}

/// One tile: a caption, a big value and a small line, a link when `href` is given.
#[component]
fn Tile(
    #[prop(into)] label: Signal<String>,
    #[prop(into)] value: Signal<String>,
    #[prop(into, optional)] sub: Signal<String>,
    #[prop(optional)] href: Option<String>,
    /// Draws the value in the warning colour.
    #[prop(optional)]
    warn: bool,
    /// The entities of the tile's 24 h trend: the server's and, when there is one, the hub's.
    #[prop(optional)]
    trend: Option<(&'static str, Option<&'static str>)>,
) -> impl IntoView {
    let body = view! {
        <span class="system__label">{move || label.get()}</span>
        <span class="system__value" class:system__value--warn=warn>
            {move || value.get()}
        </span>
        <span class="system__sub">{move || sub.get()}</span>
        {trend
            .map(|(server, hub)| match hub {
                Some(hub) => {
                    view! { <SparklinePair server=server.to_owned() hub=hub.to_owned() /> }
                        .into_any()
                }
                None => view! { <SparklinePair server=server.to_owned() /> }.into_any(),
            })}
    };
    match href {
        Some(href) => {
            view! { <A href=href attr:class="system__tile system__tile--link">{body}</A> }
                .into_any()
        }
        None => view! { <div class="system__tile">{body}</div> }.into_any(),
    }
}

/// A service's tile: a status dot, its state in words and since when.
#[component]
fn ServiceTile(service: ServiceView) -> impl IntoView {
    let lang = use_lang();
    let name = match service.service {
        SystemService::Broker => SystemText::Broker,
        SystemService::Zigbee2mqtt => SystemText::Zigbee,
        SystemService::Database => SystemText::Database,
    };
    let (dot, word) = match service.state {
        ServiceState::Up => ("dot dot--online", SystemText::Up),
        ServiceState::Down => ("dot dot--offline", SystemText::Down),
        ServiceState::Unknown => ("dot dot--unknown", SystemText::Unknown),
    };
    let since = move || {
        service
            .since
            .map(|s| {
                format!(
                    "{} {}",
                    system_text(lang(), SystemText::Since),
                    date_time(lang(), local_date_time(s))
                )
            })
            .unwrap_or_default()
    };
    view! {
        <div class="system__tile">
            <span class="system__label">{move || system_text(lang(), name)}</span>
            <span class="system__value system__value--service">
                <span class=dot></span>
                {move || system_text(lang(), word)}
            </span>
            <span class="system__sub">{since}</span>
        </div>
    }
}

/// One internals tile: its caption, count, small line and whether it draws in the warning colour.
struct InternalsTile {
    label: SystemText,
    value: String,
    sub: String,
    warn: bool,
    href: Option<&'static str>,
}

/// The hub's own counters as tiles. History drops are left out when history is off, and each
/// counter turns amber once it is above zero.
fn internals_tiles(view: &SystemView, lang: Lang) -> Vec<InternalsTile> {
    let internals = &view.internals;
    let count = |n: u64| decimal_grouped(lang, n as f64, 0);
    let last = |n: u64, at: Option<u64>| match at {
        Some(at) => date_time(lang, local_date_time(at)),
        None if n > 0 => system_text(lang, SystemText::SinceStart).to_owned(),
        None => system_text(lang, SystemText::NoneYet).to_owned(),
    };
    let mut tiles = Vec::new();
    if let Some(n) = internals.history_dropped {
        tiles.push(InternalsTile {
            label: SystemText::HistoryDrops,
            value: count(n),
            sub: last(n, internals.history_dropped_at),
            warn: n > 0,
            href: None,
        });
    }
    tiles.push(InternalsTile {
        label: SystemText::EngineLag,
        value: count(internals.engine_lag_events),
        sub: last(internals.engine_lag_events, internals.engine_lag_at),
        warn: internals.engine_lag_events > 0,
        href: None,
    });
    tiles.push(InternalsTile {
        label: SystemText::FlowFailures,
        value: count(internals.flow_failures_today),
        sub: String::new(),
        warn: internals.flow_failures_today > 0,
        href: Some("/flows"),
    });
    tiles
}

/// The chart tiles and counters, in the order the page shows them.
fn tiles(view: &SystemView, lang: Lang) -> impl IntoView + use<> {
    let t = move |k| system_text(lang, k).to_owned();
    let unknown = t(SystemText::Unknown);
    let link = |show: &str| format!("{HREF}?show={show}");
    let cpu = match &view.cpu {
        Some(c) => view! {
            <Tile
                label=t(SystemText::Cpu)
                value=percent(lang, c.server_pct)
                sub=format!("{} {}", t(SystemText::Hub), percent(lang, c.hub_pct))
                href=link("cpu")
                trend=(ids::CPU, Some(ids::CPU_HUB))
            />
        }
        .into_any(),
        None => view! { <Tile label=t(SystemText::Cpu) value=unknown.clone() /> }.into_any(),
    };
    let ram = match &view.ram {
        Some(r) => view! {
            <Tile
                label=t(SystemText::Ram)
                value=share(r.used_bytes, r.total_bytes)
                    .map_or_else(|| unknown.clone(), |p| percent(lang, p))
                sub=format!("{} {}", t(SystemText::Hub), size(lang, r.hub_bytes))
                href=link("ram")
                trend=(ids::RAM_USED, Some(ids::RAM_HUB))
            />
        }
        .into_any(),
        None => view! { <Tile label=t(SystemText::Ram) value=unknown.clone() /> }.into_any(),
    };
    let disk = match &view.disk {
        Some(d) => view! {
            <Tile
                label=t(SystemText::Disk)
                value=share(d.used_bytes, d.total_bytes)
                    .map_or_else(|| unknown.clone(), |p| percent(lang, p))
                sub=match d.db_bytes {
                    Some(b) => format!("{} {}", t(SystemText::DatabaseSize), size(lang, b)),
                    None => format!("{} / {}", size(lang, d.used_bytes), size(lang, d.total_bytes)),
                }
                href=link("disk")
                trend=(ids::DISK_USED, Some(ids::DB_SIZE))
            />
        }
        .into_any(),
        None => view! { <Tile label=t(SystemText::Disk) value=unknown.clone() /> }.into_any(),
    };
    let temperature = view.temperature_c.map(|c| {
        view! {
            <Tile
                label=t(SystemText::Temperature)
                value=format!("{} °C", whole(lang, c))
                href=link("temperature")
                trend=(ids::TEMPERATURE, None)
            />
        }
    });
    let retained = view
        .retained
        .map_or_else(|| unknown.clone(), |n| decimal_grouped(lang, n as f64, 0));
    let services = view
        .services
        .iter()
        .cloned()
        .map(|service| view! { <ServiceTile service /> })
        .collect_view();
    let internals = internals_tiles(view, lang)
        .into_iter()
        .map(|tile| match tile.href {
            Some(href) => view! {
                <Tile
                    label=t(tile.label)
                    value=tile.value
                    sub=tile.sub
                    warn=tile.warn
                    href=href.to_owned()
                />
            }
            .into_any(),
            None => view! {
                <Tile label=t(tile.label) value=tile.value sub=tile.sub warn=tile.warn />
            }
            .into_any(),
        })
        .collect_view();
    view! {
        {cpu}
        {ram}
        {disk}
        {temperature}
        <Tile
            label=t(SystemText::Devices)
            value=decimal_grouped(lang, f64::from(view.devices), 0)
            sub=format!(
                "{} {}",
                decimal_grouped(lang, f64::from(view.entities), 0),
                t(SystemText::Entities)
            )
        />
        <Tile label=t(SystemText::Retained) value=retained />
        <Tile
            label=t(SystemText::CommandsToday)
            value=decimal_grouped(lang, view.commands_today as f64, 0)
        />
        {internals}
        {services}
    }
}

/// The uptime card: "Up 12 d 4 h", when the hub started, its 30-day availability and restarts.
fn hero(view: &SystemView, lang: Lang) -> impl IntoView + use<> {
    let t = move |k| system_text(lang, k);
    let restarts = view
        .restarts
        .iter()
        .filter(|r| r.stop != StopKind::First)
        .count();
    let word = if restarts == 1 {
        SystemText::Restart
    } else {
        SystemText::Restarts
    };
    let up = status_label(view, now_secs(), lang);
    let started = date_time(lang, local_date_time(view.started_at));
    let uptime_pct = format!("{} %", decimal(lang, view.uptime_pct, 1));
    view! {
        <A href=format!("{HREF}?show=restarts") attr:class="system__hero">
            <span class="system__label">{t(SystemText::Hub)}</span>
            <span class="system__up">{up}</span>
            <span class="system__sub">
                {format!("{} {started}", t(SystemText::Since))}
            </span>
            <span class="system__sub">
                {format!("{uptime_pct} {} · {restarts} {}", t(SystemText::UpOver30Days), t(word))}
            </span>
        </A>
    }
}

/// What `?show=` asks the page to draw instead of the overview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Show {
    Cpu,
    Ram,
    Disk,
    Temperature,
    Restarts,
    Logs,
}

impl Show {
    fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "cpu" => Self::Cpu,
            "ram" => Self::Ram,
            "disk" => Self::Disk,
            "temperature" => Self::Temperature,
            "restarts" => Self::Restarts,
            "logs" => Self::Logs,
            _ => return None,
        })
    }

    /// The page's heading.
    fn title(self) -> SystemText {
        match self {
            Self::Cpu => SystemText::Cpu,
            Self::Ram => SystemText::Ram,
            Self::Disk => SystemText::Disk,
            Self::Temperature => SystemText::Temperature,
            Self::Restarts => SystemText::RestartsHeading,
            Self::Logs => SystemText::LogsHeading,
        }
    }

    /// The unit of the chart's values.
    fn unit(self, lang: Lang) -> Option<&'static str> {
        match self {
            Self::Cpu => Some("%"),
            Self::Ram => Some(system_text(lang, SystemText::UnitMb)),
            Self::Disk => Some(system_text(lang, SystemText::UnitGb)),
            Self::Temperature => Some("°C"),
            Self::Restarts | Self::Logs => None,
        }
    }

    /// The server's and the hub's entities, and the words that name them in the key.
    fn lines(self) -> Option<(&'static str, Option<&'static str>, SystemText, SystemText)> {
        use SystemText::*;
        match self {
            Self::Cpu => Some((ids::CPU, Some(ids::CPU_HUB), Server, HubLine)),
            Self::Ram => Some((ids::RAM_USED, Some(ids::RAM_HUB), Server, HubLine)),
            Self::Disk => Some((ids::DISK_USED, Some(ids::DB_SIZE), Disk, Database)),
            Self::Temperature => Some((ids::TEMPERATURE, None, Server, HubLine)),
            Self::Restarts | Self::Logs => None,
        }
    }
}

/// The ranges a system chart offers.
const RANGES: [HistoryRange; 3] = [HistoryRange::Day, HistoryRange::Week, HistoryRange::Month];

/// A downtime as "30 s", "2 min" or "1 h 5 min".
fn down_text(lang: Lang, secs: u64) -> String {
    if secs < 60 {
        format!("{secs} {}", system_text(lang, SystemText::UnitSecond))
    } else {
        uptime_text(lang, secs)
    }
}

/// One line of the restart list: when the hub started, how long it was down, how the run before
/// ended.
#[component]
fn RestartRow(restart: RestartView) -> impl IntoView {
    let lang = use_lang();
    let first = restart.stop == StopKind::First;
    let stop = match restart.stop {
        StopKind::First => SystemText::StopFirst,
        StopKind::Clean => SystemText::StopClean,
        StopKind::Unexpected => SystemText::StopUnexpected,
        StopKind::TaskFailed => SystemText::StopTaskFailed,
    };
    let task = restart.task.clone();
    let down = move || {
        let l = lang();
        let how_long = restart
            .down_secs
            .map_or_else(|| "?".to_owned(), |s| down_text(l, s));
        format!("{} {how_long}", system_text(l, SystemText::DownFor))
    };
    view! {
        <li class="system__restart">
            <span class="system__restart-when">
                {move || date_time(lang(), local_date_time(restart.started_at))}
            </span>
            <span class="system__restart-stop">{move || {
                let l = lang();
                let text = system_text(l, stop);
                match &task {
                    Some(task) => format!(
                        "{text}{}{}",
                        system_text(l, SystemText::TaskSeparator),
                        task_name(l, task)
                    ),
                    None => text.to_owned(),
                }
            }}</span>
            <span class="system__restart-down">{move || (!first).then(down)}</span>
        </li>
    }
}

/// The chart or the restart list the page shows for `?show=`, under a link back to the tiles.
#[component]
fn Detail(show: Show, data: RwSignal<Option<SystemView>>) -> impl IntoView {
    let t = use_system_text();
    let lang = use_lang();
    let range = RwSignal::new(HistoryRange::Day);
    let body = match show.lines() {
        Some((server, hub, server_label, hub_label)) => view! {
            <div class="chips system__chips">
                {RANGES
                    .iter()
                    .map(|&r| {
                        view! {
                            <button
                                type="button"
                                class="chip"
                                class:chip--selected=move || range.get() == r
                                aria-pressed=move || (range.get() == r).to_string()
                                on:click=move |_| range.set(r)
                            >
                                {move || range_chip(lang(), r)}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
            <SystemChart
                server=server.to_owned()
                hub=hub.map(str::to_owned)
                range=range
                server_label=Signal::derive(move || t(server_label).to_owned())
                hub_label=Signal::derive(move || t(hub_label).to_owned())
            />
        }
        .into_any(),
        None if show == Show::Logs => view! { <LogsPanel /> }.into_any(),
        None => view! {
            {move || {
                data.get()
                    .map(|v| {
                        if v.restarts.is_empty() {
                            view! { <p class="system__hint">{move || t(SystemText::NoRestarts)}</p> }
                                .into_any()
                        } else {
                            view! {
                                <ul class="system__restarts">
                                    {v
                                        .restarts
                                        .into_iter()
                                        .map(|restart| view! { <RestartRow restart /> })
                                        .collect_view()}
                                </ul>
                            }
                                .into_any()
                        }
                    })
            }}
        }
        .into_any(),
    };
    view! {
        <div class="system__detail">
            <A href=HREF attr:class="system__back">
                <Glyph svg=icons::ARROW_LEFT />
                <span>{move || t(SystemText::Back)}</span>
            </A>
            <h2 class="system__heading">
                {move || match show.unit(lang()) {
                    Some(unit) => format!("{} ({unit})", t(show.title())),
                    None => t(show.title()).to_owned(),
                }}
            </h2>
            {body}
        </div>
    }
}

/// The Settings → System page. The view is fetched on mount and every minute while it is open.
#[component]
pub fn SystemSettingsPage() -> impl IntoView {
    let lang = use_lang();
    let t = use_system_text();
    let data = RwSignal::new(None::<SystemView>);
    let failed = RwSignal::new(None::<String>);
    let notify = RwSignal::new(false);
    let saving = RwSignal::new(false);
    // Bumped by every toggle, so a read that started before one cannot overwrite it.
    let epoch = RwSignal::new(0u32);
    let save_error = RwSignal::new(None::<String>);
    // The location's own query: it follows a link to this same page with another `?show=`.
    let query = use_location().query;
    let show = Memo::new(move |_| query.read().get("show").and_then(|raw| Show::parse(&raw)));
    let reload = Callback::new(move |()| {
        let started = epoch.get_untracked();
        spawn_local(async move {
            match api::get_system().await {
                Ok(v) => {
                    failed.try_set(None);
                    if !saving.get_untracked() && epoch.get_untracked() == started {
                        notify.try_set(v.notify);
                    }
                    data.try_set(Some(v));
                }
                Err(e) => {
                    failed.try_set(Some(e.error));
                }
            }
        });
    });
    Effect::new(move |_| reload.run(()));
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        spawn_local(async move {
            loop {
                gloo_timers::future::TimeoutFuture::new(REFRESH_MS).await;
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                reload.run(());
            }
        });
    }
    on_cleanup(move || stop.store(true, Ordering::Relaxed));
    let toggle = Callback::new(move |on: bool| {
        if saving.get_untracked() {
            return;
        }
        let before = notify.get_untracked();
        notify.set(on);
        saving.set(true);
        epoch.update(|e| *e += 1);
        save_error.set(None);
        spawn_local(async move {
            match api::set_system_notify(on).await {
                Ok(saved) => {
                    notify.try_set(saved.notify);
                }
                Err(e) => {
                    notify.try_set(before);
                    save_error.try_set(Some(e.error));
                }
            }
            epoch.try_update(|e| *e += 1);
            saving.try_set(false);
        });
    });
    view! {
        <div class="system">
            {move || {
                failed
                    .get()
                    .map(|e| {
                        view! {
                            <p class="home-settings__error">
                                {format!("{}: {e}", t(SystemText::CouldNotLoad))}
                            </p>
                        }
                    })
            }}
            {move || match show.get() {
                Some(show) => view! { <Detail show data /> }.into_any(),
                None => {
                    view! {
                        {move || match data.get() {
                            Some(v) => {
                                let l = lang();
                                view! {
                                    {hero(&v, l)}
                                    <div class="system__tiles">{tiles(&v, l)}</div>
                                }
                                    .into_any()
                            }
                            None if failed.with(Option::is_none) => {
                                view! {
                                    <p class="system__loading">{move || t(SystemText::Loading)}</p>
                                }
                                    .into_any()
                            }
                            None => ().into_any(),
                        }}
                        <div class="system__notify">
                            <SwitchRow
                                label=Signal::derive(move || t(SystemText::NotifyMe).to_owned())
                                on=notify
                                on_toggle=toggle
                                busy=saving
                            />
                            <p class="system__hint">{move || t(SystemText::NotifyHint)}</p>
                            {move || {
                                save_error
                                    .get()
                                    .map(|e| view! { <p class="home-settings__error">{e}</p> })
                            }}
                        </div>
                        <A href=format!("{HREF}?show=logs") attr:class="system__logs-link">
                            <span class="system__label">{move || t(SystemText::LogsHeading)}</span>
                        </A>
                        <BrokerLogins />
                        <SupervisorCard />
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

    #[test]
    fn uptime_text_formats() {
        let secs = 86_400 * 12 + 4 * 3600;
        assert_eq!(uptime_text(Lang::En, secs), "12 d 4 h");
        assert_eq!(uptime_text(Lang::Fr, secs), "12 j 4 h");
        assert_eq!(uptime_text(Lang::En, 3 * 3600 + 5 * 60), "3 h 5 min");
        assert_eq!(uptime_text(Lang::En, 240), "4 min");
        assert_eq!(uptime_text(Lang::En, 30), "0 min");
    }

    #[test]
    fn sizes_switch_unit_at_one_gigabyte() {
        // Decimal units, as the hub's sensors publish them.
        assert_eq!(size(Lang::En, 180_000_000), "180 MB");
        assert_eq!(size(Lang::En, 999_000_000), "999 MB");
        assert_eq!(size(Lang::En, 1_500_000_000), "1.5 GB");
        assert_eq!(size(Lang::En, 3_200_000_000), "3.2 GB");
        assert_eq!(size(Lang::Fr, 3_200_000_000), "3,2 Go");
    }

    #[test]
    fn whole_never_prints_negative_zero() {
        assert_eq!(whole(Lang::En, -0.4), "0");
        assert_eq!(whole(Lang::En, -1.6), "-2");
    }

    fn view_with(history_dropped: Option<u64>, flow_failures_today: u64) -> SystemView {
        let mut view: SystemView = serde_json::from_value(serde_json::json!({
            "startedAt": 0, "uptimePct": 100.0, "restarts": [], "devices": 0, "entities": 0,
            "commandsToday": 0, "services": [], "notify": false
        }))
        .expect("a system view");
        view.internals.history_dropped = history_dropped;
        view.internals.flow_failures_today = flow_failures_today;
        view
    }

    #[test]
    fn internals_tiles_hide_history_drops_without_history() {
        let tiles = internals_tiles(&view_with(None, 0), Lang::En);
        let labels: Vec<_> = tiles.iter().map(|t| t.label).collect();
        assert_eq!(labels, [SystemText::EngineLag, SystemText::FlowFailures]);
        assert!(tiles.iter().all(|t| !t.warn));

        let tiles = internals_tiles(&view_with(Some(3), 2), Lang::En);
        assert_eq!(tiles[0].label, SystemText::HistoryDrops);
        assert!(tiles[0].warn);
        let failures = tiles.last().expect("flow failures");
        assert_eq!(failures.value, "2");
        assert!(failures.warn);
    }

    #[test]
    fn share_is_none_without_a_total() {
        assert_eq!(share(5, 0), None);
        assert_eq!(share(1, 4), Some(25.0));
    }
}
