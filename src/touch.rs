//! Scrolling with a finger: turns a finger drag on a view into wheel scrolling with momentum,
//! while keeping taps as clicks and press-and-hold as drags by holding back the initial press.

use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TouchPhase, Vec2};

const SLOP: f32 = 8.0;
const HOLD: f64 = 0.4;
const MIN_FLING: f32 = 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State { #[default] Idle, Waiting { start: Pos2, at: f64 }, Scrolling { last: Pos2, lock: Vec2 }, Flinging { velocity: Vec2 }, Pressed, Multi }

#[derive(Clone, Debug, Default)]
pub struct TouchScroll {
    state: State,
    fingers: usize,
    recent: Vec<(f64, Vec2)>,
    release: Option<Pos2>,
    last_time: f64,
}

fn primary(pos: Pos2, pressed: bool) -> Event { Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE } }
fn wheel(delta: Vec2, phase: TouchPhase) -> Event { Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase, modifiers: Modifiers::NONE } }

impl TouchScroll {
    fn stop_scroll(&mut self, out: &mut Vec<Event>) { out.extend([wheel(Vec2::ZERO, TouchPhase::End), Event::PointerGone]); self.state = State::Idle; }

    /// Rewrite this frame's input. `scrolls_at` says whether a finger put down at a point
    /// should scroll (it is over a view). Returns true while it needs more frames.
    pub fn process(&mut self, raw: &mut RawInput, scrolls_at: impl Fn(Pos2) -> bool) -> bool {
        let now = raw.time.unwrap_or(self.last_time);
        let dt = (now - self.last_time).clamp(0.0, 0.1) as f32;
        self.last_time = now;

        let mut out = Vec::with_capacity(raw.events.len() + 2);
        if let Some(pos) = self.release.take() { out.extend([primary(pos, false), Event::PointerGone]); }

        let events = std::mem::take(&mut raw.events);
        // pointer events come from a finger when the frame also has touch events
        if !events.iter().any(|e| matches!(e, Event::Touch { .. })) {
            out.extend(events);
        } else {
            for e in &events { match e {
                Event::Touch { phase: TouchPhase::Start, .. } => self.fingers += 1,
                Event::Touch { phase: TouchPhase::End | TouchPhase::Cancel, .. } => self.fingers = self.fingers.saturating_sub(1),
                _ => {}
            } }
            for e in events {
                match e {
                    Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => {
                        if matches!(self.state, State::Flinging { .. }) { out.push(wheel(Vec2::ZERO, TouchPhase::End)); }
                        if self.fingers > 1 { self.state = State::Multi; }
                        else if scrolls_at(pos) { self.state = State::Waiting { start: pos, at: now }; self.recent.clear(); out.push(Event::PointerMoved(pos)); }
                        else { self.state = State::Pressed; out.push(e); }
                    }
                    Event::PointerMoved(pos) => match self.state {
                        State::Waiting { start, .. } if (pos - start).length() > SLOP => {
                            let m = pos - start;
                            let lock = if m.x.abs() > 2.0 * m.y.abs() { Vec2::X } else if m.y.abs() > 2.0 * m.x.abs() { Vec2::Y } else { Vec2::splat(1.0) };
                            out.extend([wheel(Vec2::ZERO, TouchPhase::Start), wheel(m * lock, TouchPhase::Move)]);
                            self.state = State::Scrolling { last: pos, lock };
                        }
                        State::Waiting { .. } | State::Multi => {}
                        State::Scrolling { last, lock } => {
                            let d = (pos - last) * lock;
                            out.push(wheel(d, TouchPhase::Move));
                            self.recent.push((now, d));
                            self.state = State::Scrolling { last: pos, lock };
                        }
                        _ => out.push(e),
                    },
                    Event::PointerButton { button: PointerButton::Primary, pressed: false, .. } => match self.state {
                        State::Waiting { start, .. } => { out.push(primary(start, true)); self.release = Some(start); self.state = State::Idle; }
                        State::Scrolling { .. } => {
                            let recent: Vec<_> = self.recent.iter().filter(|(t, _)| now - t < 0.1).collect();
                            let span = recent.first().map(|(t, _)| (now - t).max(1.0 / 60.0)).unwrap_or(1.0) as f32;
                            let velocity = recent.iter().fold(Vec2::ZERO, |sum, (_, d)| sum + *d) / span;
                            if velocity.length() > MIN_FLING * 2.0 { self.state = State::Flinging { velocity }; } else { self.stop_scroll(&mut out); }
                        }
                        State::Multi => if self.fingers == 0 { out.push(Event::PointerGone); self.state = State::Idle; },
                        _ => { out.push(e); self.state = State::Idle; }
                    },
                    Event::PointerGone if matches!(self.state, State::Idle | State::Pressed) && self.release.is_none() && !out.iter().any(|e| matches!(e, Event::PointerGone)) => out.push(e),
                    Event::PointerGone => {}
                    _ => out.push(e),
                }
            }
            if self.fingers == 0 && self.state == State::Multi { out.push(Event::PointerGone); self.state = State::Idle; }
        }

        match self.state {
            State::Waiting { start, at } if now - at >= HOLD => { out.push(primary(start, true)); self.state = State::Pressed; }
            State::Flinging { velocity } => {
                out.push(wheel(velocity * dt, TouchPhase::Move));
                let velocity = velocity * (-dt * 3.0).exp();
                if velocity.length() < MIN_FLING { self.stop_scroll(&mut out); } else { self.state = State::Flinging { velocity }; }
            }
            _ => {}
        }
        raw.events = out;
        self.release.is_some() || matches!(self.state, State::Waiting { .. } | State::Flinging { .. })
    }
}

/// Stop finger pointer events before eframe turns them into mouse presses alongside touch events.
#[cfg(target_arch = "wasm32")]
pub fn ignore_finger_pointer_events() {
    use wasm_bindgen::{prelude::*, JsCast};
    let Some(window) = web_sys::window() else { return };
    let stop = Closure::<dyn Fn(web_sys::PointerEvent)>::new(|e: web_sys::PointerEvent| if e.pointer_type() == "touch" { e.stop_propagation(); });
    for name in ["pointerdown", "pointerup"] { let _ = window.add_event_listener_with_callback_and_bool(name, stop.as_ref().unchecked_ref(), true); }
    stop.forget();
}

/// Whether a touch at `pos` lands on the main window (not a menu or a dialog) inside `area`.
pub fn over_view(ctx: &egui::Context, area: Rect, pos: Pos2) -> bool { area.contains(pos) && ctx.layer_id_at(pos).is_none_or(|l| l.order == egui::Order::Background) }

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, TouchDeviceId, TouchId};

    fn touch(phase: TouchPhase, pos: Pos2) -> Event { Event::Touch { device_id: TouchDeviceId(0), id: TouchId(0), phase, pos, force: None } }
    fn frame(ts: &mut TouchScroll, time: f64, events: Vec<Event>) -> Vec<Event> {
        let mut raw = RawInput { time: Some(time), events, ..Default::default() };
        ts.process(&mut raw, |_| true); raw.events
    }
    fn down(pos: Pos2) -> Vec<Event> { vec![primary(pos, true), touch(TouchPhase::Start, pos)] }
    fn moved(pos: Pos2) -> Vec<Event> { vec![Event::PointerMoved(pos), touch(TouchPhase::Move, pos)] }
    fn up(pos: Pos2) -> Vec<Event> { vec![primary(pos, false), Event::PointerGone, touch(TouchPhase::End, pos)] }
    fn presses(events: &[Event]) -> Vec<bool> { events.iter().filter_map(|e| match e { Event::PointerButton { pressed, .. } => Some(*pressed), _ => None }).collect() }
    fn scrolled(events: &[Event]) -> Vec2 { events.iter().filter_map(|e| match e { Event::MouseWheel { delta, .. } => Some(*delta), _ => None }).fold(Vec2::ZERO, |a, b| a + b) }

    #[test]
    fn a_tap_is_a_click() {
        let (mut ts, p) = (TouchScroll::default(), pos2(100.0, 100.0));
        assert!(presses(&frame(&mut ts, 0.0, down(p))).is_empty());
        assert_eq!(presses(&frame(&mut ts, 0.05, moved(p + vec2(2.0, 1.0)))), Vec::<bool>::new());
        assert_eq!(presses(&frame(&mut ts, 0.1, up(p))), vec![true]);
        assert_eq!(presses(&frame(&mut ts, 0.12, vec![])), vec![false]);
    }

    #[test]
    fn a_drag_scrolls_and_never_presses() {
        let (mut ts, p) = (TouchScroll::default(), pos2(100.0, 300.0));
        let mut all = frame(&mut ts, 0.0, down(p));
        for (t, ev) in [(0.02, moved(p + vec2(1.0, -20.0))), (0.04, moved(p + vec2(2.0, -60.0))), (0.06, up(p + vec2(2.0, -60.0)))] {
            all.extend(frame(&mut ts, t, ev));
        }
        for k in 0..200 { all.extend(frame(&mut ts, 0.08 + k as f64 * 0.016, vec![])); }
        assert!(presses(&all).is_empty());
        let d = scrolled(&all);
        assert_eq!(d.x, 0.0);
        assert!(d.y < -60.0, "{d:?}");
        assert!(matches!(all.iter().rev().find(|e| matches!(e, Event::MouseWheel { .. })), Some(Event::MouseWheel { phase: TouchPhase::End, .. })));
    }
}
