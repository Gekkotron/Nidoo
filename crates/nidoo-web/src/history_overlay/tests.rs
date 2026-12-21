use super::*;
use crate::history_period::Unit;
use chrono::NaiveDate;
use nidoo_api::{FieldTrack, HistoryFields, TrackData};
use nidoo_core::model::{Capabilities, EntityCategory, EntityState, StateValue, UiOverride};

fn s(v: &str) -> String {
    v.to_owned()
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| s(x)).collect()
}

fn entity(kind: Kind, unit: Option<&str>, value: StateValue) -> EntityView {
    EntityView {
        id: "e".into(),
        device_id: None,
        name: "e".into(),
        device_name: None,
        label: None,
        kind,
        component: kind.component().to_string(),
        protocol_kind: kind,
        device_class: None,
        unit: unit.map(Into::into),
        icon: None,
        category: EntityCategory::Primary,
        enabled_by_default: true,
        area: "living".into(),
        part_of: None,
        capabilities: Capabilities::default(),
        ui: UiOverride::default(),
        state: EntityState {
            value,
            ..EntityState::default()
        },
    }
}

fn state(unit: Unit, at: Option<NaiveDate>) -> PeriodState {
    PeriodState {
        unit,
        at,
        custom: None,
        vs: None,
        show: None,
    }
}

fn day(d: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(2026, 12, d)
}

#[test]
fn parse_ids_keeps_order_and_drops_blanks_and_duplicates() {
    let got = parse_ids(&ids(&["b", "", "a", "b", "  ", "c"]));
    assert_eq!(got, ids(&["b", "a", "c"]));
}

#[test]
fn parse_ids_caps_at_eight() {
    let many: Vec<String> = (0..12).map(|i| format!("e{i}")).collect();
    let got = parse_ids(&many);
    assert_eq!(got.len(), MAX_IDS);
    assert_eq!(got[7], "e7");
}

#[test]
fn overlay_path_without_ids() {
    assert_eq!(
        overlay_path(&[], &state(Unit::Day, day(4))),
        "/history?period=day&at=2026-12-04"
    );
}

#[test]
fn overlay_path_encodes_each_id() {
    assert_eq!(
        overlay_path(&ids(&["a b", "c,d"]), &state(Unit::Hour6, None)),
        "/history?period=6h&id=a%20b&id=c%2Cd"
    );
}

#[test]
fn overlay_path_custom_span_and_no_vs_or_show() {
    let mut st = state(Unit::Custom, None);
    st.custom = Some(crate::history_period::Span {
        from: day(1).unwrap(),
        to: day(3).unwrap(),
    });
    st.vs = Some(2);
    st.show = Some(s("x"));
    let p = overlay_path(&ids(&["a"]), &st);
    assert_eq!(
        p,
        "/history?period=custom&from=2026-12-01&to=2026-12-03&id=a"
    );
    assert!(!p.contains("vs=") && !p.contains("show="));
}

#[test]
fn overlay_path_hours_have_no_at() {
    let p = overlay_path(&ids(&["a"]), &state(Unit::Hour1, None));
    assert!(!p.contains("at="), "{p}");
}

#[test]
fn chartable_by_kind() {
    let num = StateValue::Number(21.0);
    for k in [
        Kind::Climate,
        Kind::WaterHeater,
        Kind::Cover,
        Kind::Light,
        Kind::Switch,
        Kind::BinarySensor,
    ] {
        assert!(chartable(&entity(k, None, StateValue::Unknown)), "{k:?}");
    }
    for k in [
        Kind::AlarmPanel,
        Kind::Select,
        Kind::Button,
        Kind::MediaPlayer,
    ] {
        assert!(!chartable(&entity(k, None, num.clone())), "{k:?}");
    }
}

#[test]
fn chartable_sensors_need_a_number_and_no_energy_unit() {
    let w = entity(Kind::Sensor, Some("W"), StateValue::Number(120.0));
    assert!(chartable(&w));
    let kwh = entity(Kind::Sensor, Some("kWh"), StateValue::Number(120.0));
    assert!(!chartable(&kwh));
    let text = entity(Kind::Sensor, None, StateValue::Text("hello".into()));
    assert!(!chartable(&text));
    assert!(chartable(&entity(
        Kind::Number,
        None,
        StateValue::Number(1.0)
    )));
}

#[test]
fn info_of_picks_the_panel() {
    let t = entity(Kind::Sensor, Some(" °C "), StateValue::Number(20.0));
    assert_eq!(info_of("t", Some(&t)).key, PanelKey::Unit(s("°C")));
    let c = entity(Kind::Cover, None, StateValue::Unknown);
    assert_eq!(info_of("c", Some(&c)).key, PanelKey::Unit(s("%")));
    let sw = info_of("s", Some(&entity(Kind::Switch, None, StateValue::Unknown)));
    assert_eq!(sw.key, PanelKey::OnOff);
    assert!(sw.discrete);
    let bare = entity(Kind::Sensor, Some("  "), StateValue::Number(1.0));
    assert_eq!(info_of("b", Some(&bare)).key, PanelKey::NoUnit);
    let none = info_of("x", None);
    assert_eq!(
        (none.key, none.discrete, none.id),
        (PanelKey::NoUnit, false, s("x"))
    );
}

#[test]
fn a_climate_without_a_unit_shares_the_thermometers_panel() {
    // A climate entity's series is its current temperature, and AC units report no unit.
    let ac = entity(Kind::Climate, None, StateValue::Unknown);
    assert_eq!(info_of("ac", Some(&ac)).key, PanelKey::Unit(s("°C")));
    let tank = entity(Kind::WaterHeater, Some("  "), StateValue::Unknown);
    assert_eq!(info_of("wh", Some(&tank)).key, PanelKey::Unit(s("°C")));
    let f = entity(Kind::Climate, Some("°F"), StateValue::Unknown);
    assert_eq!(info_of("f", Some(&f)).key, PanelKey::Unit(s("°F")));
}

fn info(key: PanelKey) -> SeriesInfo {
    let discrete = key == PanelKey::OnOff;
    SeriesInfo {
        id: s("i"),
        key,
        discrete,
        field: None,
    }
}

#[test]
fn a_vacuum_is_offered_and_drawn_by_its_battery() {
    let robot = entity(Kind::Vacuum, None, StateValue::Unknown);
    assert!(chartable(&robot));
    let info = info_of("robot", Some(&robot));
    assert_eq!(info.key, PanelKey::Unit(s("%")));
    assert!(!info.discrete);
    assert_eq!(info.field, Some(BATTERY));
    let t = entity(Kind::Sensor, Some("°C"), StateValue::Number(20.0));
    assert_eq!(info_of("t", Some(&t)).field, None);
    assert_eq!(info_of("x", None).field, None);
}

fn track(field: Option<&str>, data: TrackData) -> FieldTrack {
    FieldTrack {
        field: field.map(Into::into),
        unit: None,
        data,
    }
}

#[test]
fn field_points_takes_the_named_number_track() {
    let fields = HistoryFields {
        from: 100,
        to: 200,
        tracks: vec![
            track(None, TrackData::Steps { changes: vec![] }),
            track(
                Some("battery"),
                TrackData::Number {
                    window: 60,
                    points: vec![(100, 80.0, 79.0, 81.0)],
                },
            ),
            track(Some("fan_speed"), TrackData::Steps { changes: vec![] }),
        ],
    };
    assert_eq!(
        field_points(&fields, "battery"),
        Some((vec![(100, 80.0, 79.0, 81.0)], 60))
    );
    assert_eq!(field_points(&fields, "fan_speed"), None);
    assert_eq!(field_points(&fields, "missing"), None);
}

#[test]
fn panels_group_in_first_appearance_order() {
    let c = PanelKey::Unit(s("°C"));
    let w = PanelKey::Unit(s("W"));
    let infos = vec![
        info(w.clone()),
        info(c.clone()),
        info(w.clone()),
        info(PanelKey::OnOff),
    ];
    assert_eq!(
        panels(&infos),
        vec![
            Panel {
                key: w,
                members: vec![0, 2]
            },
            Panel {
                key: c,
                members: vec![1]
            },
            Panel {
                key: PanelKey::OnOff,
                members: vec![3]
            },
        ]
    );
    assert!(panels(&[]).is_empty());
}

#[test]
fn color_slot_wraps() {
    assert_eq!(color_slot(0), 0);
    assert_eq!(color_slot(7), 7);
    assert_eq!(color_slot(8), 0);
    assert_eq!(color_slot(9), 1);
}

fn pts(vals: &[(i64, f64)]) -> Vec<Pt> {
    vals.iter()
        .map(|&(t, v)| (t, v, v - 1.0, v + 1.0))
        .collect()
}

#[test]
fn panel_geometry_shares_one_scale() {
    let a = pts(&[(0, 18.0), (50, 20.0), (100, 22.0)]);
    let b = pts(&[(0, 24.0), (50, 25.0), (100, 26.0)]);
    let g = panel_geometry(
        Lang::En,
        false,
        &[(0, &a), (3, &b)],
        (0, 100),
        None,
        400.0,
        100.0,
    );
    assert_eq!(g.lines.len(), 2);
    assert_eq!((g.lines[0].0, g.lines[1].0), (0, 3));
    assert!(g.lines.iter().all(|(_, d)| !d.is_empty()));
    assert_eq!(g.labels.len(), g.grid.len());
    assert!(g.labels.len() >= 2);
    // Higher values sit higher up: the fraction from the top falls as the numbers rise.
    assert!(g.labels.windows(2).all(|w| w[0].0 > w[1].0));
}

#[test]
fn panel_geometry_omits_members_without_points() {
    let a = pts(&[(0, 18.0), (100, 22.0)]);
    let empty: Vec<Pt> = Vec::new();
    let g = panel_geometry(
        Lang::En,
        false,
        &[(0, &empty), (1, &a)],
        (0, 100),
        None,
        400.0,
        100.0,
    );
    assert_eq!(g.lines.len(), 1);
    assert_eq!(g.lines[0].0, 1);
}

#[test]
fn panel_geometry_flat_series_still_has_a_scale() {
    let a = pts(&[(0, 5.0), (100, 5.0)]);
    let g = panel_geometry(Lang::En, false, &[(0, &a)], (0, 100), None, 400.0, 100.0);
    assert_eq!(g.lines.len(), 1);
    assert!(!g.labels.is_empty());
}

#[test]
fn panel_geometry_discrete_has_two_labels() {
    let a = pts(&[(0, 0.0), (50, 1.0), (100, 0.0)]);
    let g = panel_geometry(Lang::En, true, &[(0, &a)], (0, 100), None, 400.0, 100.0);
    assert_eq!(g.lines.len(), 1);
    assert_eq!(g.labels.len(), 2);
    assert_eq!(g.labels[0].1, states::on_off(Lang::En, false, true));
    assert_eq!(g.labels[1].1, states::on_off(Lang::En, false, false));
}

#[test]
fn time_at_clamps() {
    assert_eq!(time_at(0.5, 100, 200), 150);
    assert_eq!(time_at(-1.0, 100, 200), 100);
    assert_eq!(time_at(2.0, 100, 200), 200);
}

#[test]
fn value_at_nearest_within_window() {
    let p = pts(&[(0, 1.0), (60, 2.0), (120, 3.0)]);
    assert_eq!(value_at(&p, 50, 30), Some(2.0));
    assert_eq!(value_at(&p, 119, 30), Some(3.0));
    assert_eq!(value_at(&p, 500, 30), None);
    assert_eq!(value_at(&[], 0, 30), None);
}

#[test]
fn value_text_numbers_and_words() {
    let c = info(PanelKey::Unit(s("°C")));
    assert_eq!(value_text(Lang::En, 21.54, &c), "21.5\u{a0}°C");
    assert_eq!(
        value_text(Lang::En, 1234.4, &info(PanelKey::Unit(s("W")))),
        "1\u{2009}234\u{a0}W"
    );
    assert_eq!(value_text(Lang::En, 3.0, &info(PanelKey::NoUnit)), "3.0");
    let o = info(PanelKey::OnOff);
    assert_eq!(
        value_text(Lang::En, 1.0, &o),
        states::on_off(Lang::En, false, true)
    );
    assert_eq!(
        value_text(Lang::Fr, 0.2, &o),
        states::on_off(Lang::Fr, false, false)
    );
    assert_ne!(value_text(Lang::En, 1.0, &o), value_text(Lang::Fr, 1.0, &o));
}

#[test]
fn y_frac_runs_from_the_top_down() {
    let scale = YScale {
        min: 10.0,
        max: 20.0,
    };
    assert_eq!(y_frac(scale, 20.0), 0.0);
    assert_eq!(y_frac(scale, 10.0), 1.0);
    assert_eq!(y_frac(scale, 15.0), 0.5);
}

#[test]
fn panel_geometry_exposes_its_scale() {
    let a = pts(&[(0, 0.0), (10, 10.0)]);
    let g = panel_geometry(Lang::En, false, &[(0, &a)], (0, 10), None, 400.0, 150.0);
    assert!(g.scale.min <= 0.0 && g.scale.max >= 10.0);
    let d = panel_geometry(Lang::En, true, &[(0, &a)], (0, 10), None, 400.0, 150.0);
    assert_eq!((d.scale.min, d.scale.max), (0.0, 1.0));
}

/// The largest x that the path `d` reaches: the x of each pair after `M`, `L` and `C` (smooth
/// lines: `M x y C x1 y1 x2 y2 x y`), and every number after `H` (steps: `Mx,yHx Vy`).
fn max_x(d: &str) -> f64 {
    fn xs_of(cmd: char, nums: &[f64]) -> Vec<f64> {
        match cmd {
            'H' => nums.to_vec(),
            'M' | 'L' | 'C' => nums.iter().step_by(2).copied().collect(),
            _ => Vec::new(),
        }
    }
    let (mut best, mut cmd) = (f64::NEG_INFINITY, ' ');
    let (mut nums, mut tok) = (Vec::new(), String::new());
    for c in d.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphabetic() || c == ' ' || c == ',' {
            if let Ok(v) = tok.parse::<f64>() {
                nums.push(v);
            }
            tok.clear();
        } else {
            tok.push(c);
        }
        if c.is_ascii_alphabetic() {
            best = xs_of(cmd, &nums).into_iter().fold(best, f64::max);
            nums.clear();
            cmd = c;
        }
    }
    xs_of(cmd, &nums).into_iter().fold(best, f64::max)
}

#[test]
fn a_running_period_stops_its_lines_at_now() {
    // Data up to t = 50 of 0..100, and now at half the window: the last value is held to now,
    // not to the end of the day.
    let a = pts(&[(0, 18.0), (25, 19.0), (50, 20.0)]);
    let held = panel_geometry(
        Lang::En,
        false,
        &[(0, &a)],
        (0, 100),
        Some(0.5),
        400.0,
        100.0,
    );
    assert!(
        max_x(&held.lines[0].1) <= 200.0 + 1e-6,
        "{}",
        held.lines[0].1
    );
    // A period that is over runs on to the edge.
    let open = panel_geometry(Lang::En, false, &[(0, &a)], (0, 100), None, 400.0, 100.0);
    assert!(
        (max_x(&open.lines[0].1) - 400.0).abs() < 1e-6,
        "{}",
        open.lines[0].1
    );
    // The on/off panel's steps stop at now too.
    let sw = pts(&[(0, 1.0), (25, 0.0)]);
    let on = panel_geometry(
        Lang::En,
        true,
        &[(0, &sw)],
        (0, 100),
        Some(0.5),
        400.0,
        100.0,
    );
    assert!(max_x(&on.lines[0].1) <= 200.0 + 1e-6, "{}", on.lines[0].1);
}

#[test]
fn a_series_label_names_the_room_first() {
    // Two thermometers both named "thermometer" stay apart in the key and the tooltip.
    assert_eq!(
        series_label("thermometer", Some("Salon")),
        "Salon\u{a0}· thermometer"
    );
    assert_eq!(series_label("thermometer", None), "thermometer");
    assert_eq!(series_label("thermometer", Some("  ")), "thermometer");
}

fn member(id: &str, device: &str, kind: Kind, class: Option<&str>, num: f64) -> EntityView {
    let mut e = entity(kind, Some("%"), StateValue::Number(num));
    e.id = id.into();
    e.device_id = Some(device.into());
    e.device_class = class.map(Into::into);
    e
}

#[test]
fn a_diagnostic_battery_is_listed_without_the_chip() {
    let mut battery = member("b", "d", Kind::Sensor, Some("battery"), 90.0);
    battery.category = EntityCategory::Diagnostic;
    let mut link = member("l", "d", Kind::Sensor, Some("signal_strength"), 80.0);
    link.category = EntityCategory::Diagnostic;
    assert!(diagnostic_ok(&battery));
    assert!(!diagnostic_ok(&link));
    let mut text = battery;
    text.state.value = StateValue::Text("n/a".into());
    assert!(!diagnostic_ok(&text), "needs a number to be chartable");
}

#[test]
fn siblings_are_the_same_devices_other_chartable_entities_battery_first() {
    let entities: std::collections::BTreeMap<String, EntityView> = [
        member("smoke", "d", Kind::BinarySensor, Some("smoke"), 0.0),
        member("a_link", "d", Kind::Sensor, Some("signal_strength"), 80.0),
        member("z_batt", "d", Kind::Sensor, Some("battery"), 90.0),
        member("other", "x", Kind::Sensor, Some("battery"), 50.0),
        member("btn", "d", Kind::Button, None, 0.0),
    ]
    .into_iter()
    .map(|e| (e.id.clone(), e))
    .collect();
    assert_eq!(
        siblings(&entities, "smoke"),
        ["z_batt", "a_link"],
        "battery first, own id, other devices and unchartable ones left out"
    );
    assert!(siblings(&entities, "gone").is_empty());
}
