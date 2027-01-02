//! The fan curve card of a room: a switch and the steps, each "from a gap of X °C" with the fan
//! speed the room's climate units run at from there.
//!
//! Every change sends the whole zone settings, as the room's other controls do.

use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_climate::doc::{FAN_STEPS_MAX, FanCurveSettings, FanStep, ZoneSettings};
use nidoo_climate::view::ZoneView;

use crate::api::climate as api;
use crate::climate::fan_mode_choices;
use crate::climate::settings_sheet::{NumField, Unit};
use crate::components::toast::Toasts;
use crate::house::House;
use crate::i18n::climate::{ClimateText, could_not_save, fan_choice, use_climate_text};
use crate::i18n::use_lang;

/// The step a new row starts as: 1 °C past the last step, at the speed after the last one's
/// among `modes` (the last speed once at the end); the first row starts at 0 °C on the first
/// speed. `None` with no speed to pick.
fn next_step(steps: &[FanStep], modes: &[String]) -> Option<FanStep> {
    let first = modes.first()?;
    Some(match steps.last() {
        None => FanStep {
            above: 0.0,
            fan_mode: first.clone(),
        },
        Some(last) => {
            let at = modes.iter().position(|m| *m == last.fan_mode);
            let fan_mode = at
                .and_then(|i| modes.get(i + 1).or(modes.get(i)))
                .unwrap_or(first)
                .clone();
            FanStep {
                above: last.above + 1.0,
                fan_mode,
            }
        }
    })
}

/// Sets step `idx`'s gap and keeps the steps in increasing order of gap.
fn set_above(fan: &mut FanCurveSettings, idx: usize, above: f64) {
    if let Some(step) = fan.steps.get_mut(idx) {
        step.above = above;
    }
    fan.steps.sort_by(|a, b| a.above.total_cmp(&b.above));
}

#[component]
pub fn FanCurveCard(zone: Signal<ZoneView>, on_changed: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let house = expect_context::<House>();
    let lang = use_lang();
    let t = use_climate_text();
    let id = zone.with_untracked(|z| z.zone.clone());

    let enabled = Memo::new(move |_| zone.with(|z| z.settings.fan.enabled));
    let steps = Memo::new(move |_| zone.with(|z| z.settings.fan.steps.clone()));
    // The fan speeds the room's climate units list, with how many list each.
    let choices = Memo::new(move |_| {
        let ids = zone.with(|z| z.entities.clone());
        house
            .entities
            .with(|m| fan_mode_choices(ids.iter().filter_map(|id| m.get(id))))
    });
    let modes =
        move || choices.with(|(list, _)| list.iter().map(|(m, _)| m.clone()).collect::<Vec<_>>());

    // Applies `edit` to the zone's fan curve and saves the whole settings.
    let save = move |edit: Box<dyn FnOnce(&mut FanCurveSettings)>| {
        let mut next: ZoneSettings = zone.with_untracked(|z| z.settings.clone());
        edit(&mut next.fan);
        if let Err(e) = next.validate() {
            toasts.push(could_not_save(untrack(lang), &e));
            return;
        }
        let id = id.clone();
        spawn_local(async move {
            match api::put_zone(&id, &next).await {
                Ok(()) => on_changed.run(()),
                Err(e) => toasts.push(could_not_save(untrack(lang), &e.error)),
            }
        });
    };
    let save = StoredValue::new(save);
    let save = move |edit: Box<dyn FnOnce(&mut FanCurveSettings)>| save.with_value(|s| s(edit));

    // Turning it on with no step starts with the first speed, so the curve is valid.
    let toggle = move |_| {
        let on = !enabled.get_untracked();
        let first = untrack(|| next_step(&steps.get(), &modes()));
        save(Box::new(move |f| {
            f.enabled = on;
            if on && f.steps.is_empty() {
                f.steps.extend(first);
            }
        }));
    };

    let rows = move || {
        let (list, units) = choices.get();
        steps
            .get()
            .into_iter()
            .enumerate()
            .map(|(idx, step)| {
                let above = step.above;
                let options = list
                    .iter()
                    .map(|(mode, n)| {
                        let label = fan_choice(lang(), mode, *n, units);
                        let selected = *mode == step.fan_mode;
                        view! { <option value=mode.clone() selected=selected>{label}</option> }
                    })
                    .collect_view();
                view! {
                    <div class="climate-fan-step">
                        <NumField
                            label=ClimateText::FanCurveFrom
                            unit=Unit::Celsius
                            value=Signal::derive(move || above)
                            on_change=Callback::new(move |v: f64| {
                                save(Box::new(move |f| set_above(f, idx, v)))
                            })
                        />
                        <select
                            class="field"
                            aria-label=move || t(ClimateText::FanSpeed)
                            on:change=move |ev| {
                                let mode = event_target_value(&ev);
                                save(
                                    Box::new(move |f| {
                                        if let Some(s) = f.steps.get_mut(idx) {
                                            s.fan_mode = mode;
                                        }
                                    }),
                                )
                            }
                        >
                            {options}
                        </select>
                        <button
                            type="button"
                            class="btn btn--compact"
                            aria-label=move || t(ClimateText::Remove)
                            on:click=move |_| {
                                save(
                                    Box::new(move |f| {
                                        if idx < f.steps.len() {
                                            f.steps.remove(idx);
                                        }
                                        if f.steps.is_empty() {
                                            f.enabled = false;
                                        }
                                    }),
                                )
                            }
                        >
                            "✕"
                        </button>
                    </div>
                }
            })
            .collect_view()
    };

    let can_add = move || steps.with(|s| s.len() < FAN_STEPS_MAX) && !modes().is_empty();
    let add = move |_| {
        let next = untrack(|| next_step(&steps.get(), &modes()));
        save(Box::new(move |f| f.steps.extend(next)));
    };
    let no_fan = move || choices.with(|(list, _)| list.is_empty());

    view! {
        <div class="card climate-fan-card">
            <label class="override__flag">
                <span class="override__label">{move || t(ClimateText::FanCurveTitle)}</span>
                <button
                    type="button"
                    role="switch"
                    class="switch"
                    class:switch--on=move || enabled.get()
                    aria-checked=move || enabled.get().to_string()
                    disabled=move || no_fan() && !enabled.get()
                    on:click=toggle
                >
                    <span class="switch__knob"></span>
                </button>
            </label>
            <p class="climate-field__hint">
                {move || {
                    if no_fan() { t(ClimateText::FanCurveNoFan) } else { t(ClimateText::FanCurveHint) }
                }}
            </p>
            <Show when=move || enabled.get()>
                {rows}
                <Show when=can_add>
                    <button type="button" class="btn btn--compact" on:click=add>
                        {move || t(ClimateText::FanCurveAddStep)}
                    </button>
                </Show>
            </Show>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modes() -> Vec<String> {
        ["1", "2", "3"].iter().map(|m| m.to_string()).collect()
    }

    fn step(above: f64, m: &str) -> FanStep {
        FanStep {
            above,
            fan_mode: m.into(),
        }
    }

    #[test]
    fn a_new_step_goes_one_degree_and_one_speed_further() {
        assert_eq!(next_step(&[], &modes()), Some(step(0.0, "1")));
        assert_eq!(next_step(&[step(0.0, "1")], &modes()), Some(step(1.0, "2")));
        // At the last speed, it stays there.
        assert_eq!(next_step(&[step(2.5, "3")], &modes()), Some(step(3.5, "3")));
        // A speed no unit lists any more: the first.
        assert_eq!(next_step(&[step(0.0, "x")], &modes()), Some(step(1.0, "1")));
        assert_eq!(next_step(&[], &[]), None);
    }

    #[test]
    fn editing_a_gap_keeps_the_steps_in_order() {
        let mut fan = FanCurveSettings {
            enabled: true,
            steps: vec![step(0.0, "1"), step(1.0, "2"), step(2.0, "3")],
        };
        set_above(&mut fan, 0, 1.5);
        assert_eq!(
            fan.steps,
            vec![step(1.0, "2"), step(1.5, "1"), step(2.0, "3")]
        );
        set_above(&mut fan, 9, 0.0);
        assert_eq!(fan.steps.len(), 3);
    }
}
