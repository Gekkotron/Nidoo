use super::*;
use crate::decide::DeviceCaps;
use crate::doc::{DeviceTarget, FanStep, Mode, Setpoint};

const MODES: [&str; 6] = ["auto", "1", "2", "3", "4", "5"];

fn unit(id: &str, fan: Option<&str>) -> Device {
    Device {
        id: id.into(),
        caps: DeviceCaps {
            hvac_modes: vec!["heat".into(), "cool".into(), "off".into()],
            fan_modes: MODES.iter().map(|m| m.to_string()).collect(),
            min_temp: None,
            max_temp: None,
            temp_step: None,
        },
        target: Some(20.0),
        mode: Some("heat".into()),
        fan_mode: fan.map(str::to_owned),
    }
}

fn curve() -> FanCurveSettings {
    let step = |above: f64, m: &str| FanStep {
        above,
        fan_mode: m.into(),
    };
    FanCurveSettings {
        enabled: true,
        steps: vec![
            step(0.0, "1"),
            step(0.5, "2"),
            step(1.0, "3"),
            step(2.0, "4"),
            step(3.0, "5"),
        ],
    }
}

/// A decision with room target `target` and reading `reading`, driving unit "a".
fn decision(source: Source, mode: Mode, target: f64, reading: f64) -> Decision {
    let hvac = match mode {
        Mode::Heat => "heat",
        Mode::Cool => "cool",
    };
    Decision {
        zone: "z".into(),
        mode: Some(mode),
        setpoint: Some(Setpoint::Temp(target)),
        source,
        cause: None,
        reason: String::new(),
        reading: Some(reading),
        reading_age_s: Some(0),
        outdoor_mean: None,
        home: true,
        holiday: false,
        applied: false,
        at: 0,
        entities: BTreeMap::from([(
            "a".to_string(),
            DeviceTarget {
                setpoint: Some(target),
                mode: hvac.into(),
                held: false,
            },
        )]),
        eco_restore: BTreeMap::new(),
        fan_curve: BTreeMap::new(),
        adjust: None,
        heaters: BTreeMap::new(),
    }
}

fn heat(target: f64, reading: f64) -> Decision {
    decision(Source::Schedule, Mode::Heat, target, reading)
}

fn run(was: &str, set: &str, state: FanState, step: usize, target: f64) -> Memory {
    BTreeMap::from([(
        "a".to_string(),
        FanCurveRun {
            was: was.into(),
            set: set.into(),
            state,
            step,
            target,
        },
    )])
}

fn cmd(m: &str) -> Vec<FanCommand> {
    vec![FanCommand {
        entity: "a".into(),
        fan_mode: m.into(),
    }]
}

fn plan(previous: &Memory, d: &Decision, fan: &str) -> (Memory, Vec<FanCommand>) {
    curve_plan(previous, d, &[unit("a", Some(fan))], &curve(), true, &[])
}

#[test]
fn a_cold_room_gets_the_step_of_its_gap() {
    // 1.2 °C under the target: step "3".
    let (mem, cmds) = plan(&BTreeMap::new(), &heat(20.0, 18.8), "auto");
    assert_eq!(cmds, cmd("3"));
    assert_eq!(
        mem,
        run(
            "auto",
            "3",
            FanState::Sent {
                from: "auto".into()
            },
            2,
            20.0
        )
    );
}

#[test]
fn cool_measures_the_gap_the_other_way() {
    let d = decision(Source::Schedule, Mode::Cool, 24.0, 27.5);
    let (_, cmds) = plan(&BTreeMap::new(), &d, "auto");
    assert_eq!(cmds, cmd("5"));
    // A room under its cool target is past it: the first step.
    let d = decision(Source::Schedule, Mode::Cool, 24.0, 23.0);
    let (_, cmds) = plan(&BTreeMap::new(), &d, "auto");
    assert_eq!(cmds, cmd("1"));
}

#[test]
fn a_fan_already_at_the_step_needs_no_command() {
    let (mem, cmds) = plan(&BTreeMap::new(), &heat(20.0, 18.8), "3");
    assert!(cmds.is_empty());
    assert_eq!(mem, run("3", "3", FanState::Set, 2, 20.0));
}

#[test]
fn a_landed_command_becomes_set_then_follows_the_gap() {
    let prev = run(
        "auto",
        "3",
        FanState::Sent {
            from: "auto".into(),
        },
        2,
        20.0,
    );
    let (mem, cmds) = plan(&prev, &heat(20.0, 18.8), "3");
    assert!(cmds.is_empty());
    assert_eq!(mem, run("auto", "3", FanState::Set, 2, 20.0));
    // The room warms to 0.6 under: down to "2" (0.6 < 1.0 − 0.2).
    let (mem, cmds) = plan(&mem, &heat(20.0, 19.4), "3");
    assert_eq!(cmds, cmd("2"));
    assert_eq!(
        mem,
        run("auto", "2", FanState::Sent { from: "3".into() }, 1, 20.0)
    );
}

#[test]
fn hysteresis_holds_the_step_near_its_threshold() {
    let prev = run("auto", "3", FanState::Set, 2, 20.0);
    // 0.9 under: under step "3" (1.0) but within the 0.2 margin.
    let (mem, cmds) = plan(&prev, &heat(20.0, 19.1), "3");
    assert!(cmds.is_empty());
    assert_eq!(mem, prev);
}

#[test]
fn a_command_that_did_not_land_is_sent_again() {
    let prev = run(
        "auto",
        "3",
        FanState::Sent {
            from: "auto".into(),
        },
        2,
        20.0,
    );
    let (mem, cmds) = plan(&prev, &heat(20.0, 18.8), "auto");
    assert_eq!(cmds, cmd("3"));
    assert_eq!(mem, prev);
}

#[test]
fn a_fan_moved_by_hand_is_left_alone_until_the_target_changes() {
    let prev = run("auto", "3", FanState::Set, 2, 20.0);
    let (mem, cmds) = plan(&prev, &heat(20.0, 18.8), "5");
    assert!(cmds.is_empty());
    assert_eq!(mem, run("auto", "3", FanState::Released, 2, 20.0));
    // The gap moves: still left alone.
    let (mem, cmds) = plan(&mem, &heat(20.0, 17.5), "5");
    assert!(cmds.is_empty());
    assert_eq!(mem["a"].state, FanState::Released);
    // A new target: the curve takes the fan again.
    let (mem, cmds) = plan(&mem, &heat(21.0, 20.4), "5");
    assert_eq!(cmds, cmd("2"));
    assert_eq!(
        mem,
        run("auto", "2", FanState::Sent { from: "5".into() }, 1, 21.0)
    );
}

#[test]
fn every_running_source_drives_the_fan() {
    for source in [Source::Schedule, Source::Empty, Source::Boost] {
        let d = decision(source, Mode::Heat, 20.0, 18.8);
        let (_, cmds) = plan(&BTreeMap::new(), &d, "auto");
        assert_eq!(cmds, cmd("3"), "{source:?}");
    }
}

#[test]
fn other_sources_pause_the_curve() {
    let prev = run("auto", "3", FanState::Set, 2, 20.0);
    for source in [
        Source::Eco,
        Source::Away,
        Source::Holiday,
        Source::Safety,
        Source::Override,
        Source::Idle,
    ] {
        let d = decision(source, Mode::Heat, 20.0, 18.8);
        // Eco may have moved the fan: nothing is sent, nothing is forgotten.
        let (mem, cmds) = plan(&prev, &d, "1");
        assert!(cmds.is_empty(), "{source:?}");
        assert_eq!(mem, prev, "{source:?}");
    }
}

#[test]
fn no_reading_or_no_temperature_pauses_the_curve() {
    let prev = run("auto", "3", FanState::Set, 2, 20.0);
    let mut d = heat(20.0, 18.8);
    d.reading = None;
    assert_eq!(plan(&prev, &d, "3"), (prev.clone(), vec![]));
    let mut d = heat(20.0, 18.8);
    d.setpoint = Some(Setpoint::Off);
    assert_eq!(plan(&prev, &d, "3"), (prev.clone(), vec![]));
}

#[test]
fn a_held_or_off_unit_keeps_its_memory_and_gets_nothing() {
    let prev = run("auto", "3", FanState::Set, 2, 20.0);
    let mut d = heat(20.0, 17.0);
    d.entities.get_mut("a").unwrap().held = true;
    assert_eq!(plan(&prev, &d, "3"), (prev.clone(), vec![]));
    let mut d = heat(20.0, 17.0);
    d.entities.get_mut("a").unwrap().mode = "off".into();
    assert_eq!(plan(&prev, &d, "3"), (prev.clone(), vec![]));
    // Not driven at all: nothing either.
    let mut d = heat(20.0, 17.0);
    d.entities.clear();
    assert_eq!(
        plan(&BTreeMap::new(), &d, "auto"),
        (BTreeMap::new(), vec![])
    );
}

#[test]
fn a_unit_eco_commanded_this_pass_is_skipped() {
    let prev = run("auto", "3", FanState::Set, 2, 20.0);
    let (mem, cmds) = curve_plan(
        &prev,
        &heat(20.0, 17.0),
        &[unit("a", Some("1"))],
        &curve(),
        true,
        &["a".to_string()],
    );
    assert!(cmds.is_empty());
    assert_eq!(mem, prev);
}

#[test]
fn a_unit_without_the_step_mode_is_left_alone() {
    let mut d = unit("a", Some("low"));
    d.caps.fan_modes = vec!["low".into(), "high".into()];
    let (mem, cmds) = curve_plan(
        &BTreeMap::new(),
        &heat(20.0, 18.8),
        &[d],
        &curve(),
        true,
        &[],
    );
    assert!(cmds.is_empty());
    assert!(mem.is_empty());
}

#[test]
fn an_unknown_fan_keeps_the_memory() {
    let prev = run("auto", "3", FanState::Set, 2, 20.0);
    let (mem, cmds) = curve_plan(
        &prev,
        &heat(20.0, 17.0),
        &[unit("a", None)],
        &curve(),
        true,
        &[],
    );
    assert!(cmds.is_empty());
    assert_eq!(mem, prev);
}

#[test]
fn turning_the_curve_off_puts_back_the_fan_it_found() {
    let prev = run("auto", "3", FanState::Set, 2, 20.0);
    let off = FanCurveSettings {
        enabled: false,
        ..curve()
    };
    let (mem, cmds) = curve_plan(
        &prev,
        &heat(20.0, 18.8),
        &[unit("a", Some("3"))],
        &off,
        true,
        &[],
    );
    assert_eq!(cmds, cmd("auto"));
    assert!(mem.is_empty());
    // A zone that is no longer active does the same.
    let (mem, cmds) = curve_plan(
        &prev,
        &heat(20.0, 18.8),
        &[unit("a", Some("3"))],
        &curve(),
        false,
        &[],
    );
    assert_eq!(cmds, cmd("auto"));
    assert!(mem.is_empty());
}

#[test]
fn turning_off_leaves_a_fan_moved_since_alone() {
    let off = FanCurveSettings::default();
    for prev in [
        run("auto", "3", FanState::Set, 2, 20.0),
        run("auto", "3", FanState::Released, 2, 20.0),
    ] {
        let fan = if prev["a"].state == FanState::Set {
            "5"
        } else {
            "3"
        };
        let (mem, cmds) = curve_plan(
            &prev,
            &heat(20.0, 18.8),
            &[unit("a", Some(fan))],
            &off,
            true,
            &[],
        );
        assert!(cmds.is_empty());
        assert!(mem.is_empty());
    }
}
