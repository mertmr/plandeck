//! Scrolling with a finger.
//!
//! The views (grid, board, timeline, ...) are drawn by hand and scroll on wheel events, which a
//! touch screen never sends: there a finger drag is a mouse drag. This turns a finger drag that
//! starts on a view into scrolling, with a little momentum after the finger lifts, the way
//! phones scroll. A tap is still a click, and pressing and holding still starts a drag (to move
//! a bar or a card).
//!
//! It works on the input before egui sees it: the press of a touch is held back until we know
//! whether the finger taps, holds or moves.

use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TouchPhase, Vec2};

/// How far the finger moves before a touch scrolls instead of tapping, in points.
const SLOP: f32 = 8.0;
/// How long a finger rests before a touch becomes a press (to drag something), in seconds.
const HOLD: f64 = 0.4;
/// The slowest momentum worth keeping, in points per second.
const MIN_FLING: f32 = 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Idle,
    /// A finger is down on a view and hasn't moved far yet; its press is held back.
    Waiting { start: Pos2, at: f64 },
    /// The finger is scrolling; `lock` keeps a mostly straight drag on one axis.
    Scrolling { last: Pos2, lock: Vec2 },
    /// Momentum after the finger lifted, in points per second.
    Flinging { velocity: Vec2 },
    /// The touch is an ordinary press (outside the views, or after holding still).
    Pressed,
    /// Two or more fingers (pinching): pointer events are dropped until they all lift.
    Multi,
}

#[derive(Clone, Debug, Default)]
pub struct TouchScroll {
    state: State,
    fingers: usize,
    /// Recent scroll steps (time, delta) for the momentum when the finger lifts.
    recent: Vec<(f64, Vec2)>,
    /// A tap's release, sent the frame after its press so egui sees a normal click.
    release: Option<Pos2>,
    last_time: f64,
}

impl TouchScroll {
    /// Rewrite this frame's input. `scrolls_at` says whether a finger put down at a point
    /// should scroll (it is over a view). Returns true while it needs more frames.
    pub fn process(&mut self, raw: &mut RawInput, scrolls_at: impl Fn(Pos2) -> bool) -> bool {
        let now = raw.time.unwrap_or(self.last_time);
        let dt = (now - self.last_time).clamp(0.0, 0.1) as f32;
        self.last_time = now;
        // fingers don't hold keys
        let modifiers = Modifiers::NONE;
        let wheel = |delta: Vec2, phase: TouchPhase| Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase, modifiers };

        let mut out = Vec::with_capacity(raw.events.len() + 2);
        if let Some(pos) = self.release.take() {
            out.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers });
            out.push(Event::PointerGone);
        }

        let events = std::mem::take(&mut raw.events);
        // pointer events come from a finger when the frame also has touch events (the browser
        // sends them together)
        let from_touch = events.iter().any(|e| matches!(e, Event::Touch { .. }));
        if !from_touch {
            out.extend(events);
        } else {
            for e in &events {
                if let Event::Touch { phase, .. } = e {
                    match phase {
                        TouchPhase::Start => self.fingers += 1,
                        TouchPhase::End | TouchPhase::Cancel => self.fingers = self.fingers.saturating_sub(1),
                        TouchPhase::Move => {}
                    }
                }
            }
            for e in events {
                match e {
                    Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => {
                        if let State::Flinging { .. } = self.state {
                            out.push(wheel(Vec2::ZERO, TouchPhase::End));
                        }
                        if self.fingers > 1 {
                            self.state = State::Multi;
                        } else if scrolls_at(pos) {
                            self.state = State::Waiting { start: pos, at: now };
                            self.recent.clear();
                            out.push(Event::PointerMoved(pos));
                        } else {
                            self.state = State::Pressed;
                            out.push(e);
                        }
                    }
                    Event::PointerMoved(pos) => match self.state {
                        State::Waiting { start, .. } => {
                            let moved = pos - start;
                            if moved.length() > SLOP {
                                let lock = if moved.x.abs() > 2.0 * moved.y.abs() {
                                    Vec2::X
                                } else if moved.y.abs() > 2.0 * moved.x.abs() {
                                    Vec2::Y
                                } else {
                                    Vec2::splat(1.0)
                                };
                                out.push(wheel(Vec2::ZERO, TouchPhase::Start));
                                out.push(wheel(moved * lock, TouchPhase::Move));
                                self.state = State::Scrolling { last: pos, lock };
                            }
                        }
                        State::Scrolling { last, lock } => {
                            let d = (pos - last) * lock;
                            out.push(wheel(d, TouchPhase::Move));
                            self.recent.push((now, d));
                            self.state = State::Scrolling { last: pos, lock };
                        }
                        State::Multi => {}
                        _ => out.push(e),
                    },
                    Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => match self.state {
                        State::Waiting { start, .. } => {
                            // a tap: press now, release next frame
                            out.push(Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: true, modifiers });
                            self.release = Some(start);
                            self.state = State::Idle;
                            let _ = pos;
                        }
                        State::Scrolling { .. } => {
                            let recent: Vec<_> = self.recent.iter().filter(|(t, _)| now - t < 0.1).collect();
                            let span = recent.first().map(|(t, _)| (now - t).max(1.0 / 60.0)).unwrap_or(1.0) as f32;
                            let velocity = recent.iter().fold(Vec2::ZERO, |sum, (_, d)| sum + *d) / span;
                            if velocity.length() > MIN_FLING * 2.0 {
                                self.state = State::Flinging { velocity };
                            } else {
                                out.push(wheel(Vec2::ZERO, TouchPhase::End));
                                out.push(Event::PointerGone);
                                self.state = State::Idle;
                            }
                        }
                        State::Multi => {
                            if self.fingers == 0 {
                                out.push(Event::PointerGone);
                                self.state = State::Idle;
                            }
                        }
                        _ => {
                            out.push(e);
                            self.state = State::Idle;
                        }
                    },
                    // sent after a release; the states above decide when the pointer goes
                    Event::PointerGone if from_touch => {
                        if matches!(self.state, State::Idle | State::Pressed) && self.release.is_none() && !out.iter().any(|e| matches!(e, Event::PointerGone)) {
                            out.push(e);
                        }
                    }
                    _ => out.push(e),
                }
            }
            if self.fingers == 0 && self.state == State::Multi {
                out.push(Event::PointerGone);
                self.state = State::Idle;
            }
        }

        // time-based steps
        match self.state {
            State::Waiting { start, at } if now - at >= HOLD => {
                // held still: an ordinary press, so the finger can drag a bar or a card
                out.push(Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: true, modifiers });
                self.state = State::Pressed;
            }
            State::Flinging { velocity } => {
                out.push(wheel(velocity * dt, TouchPhase::Move));
                let velocity = velocity * (-dt * 3.0).exp();
                if velocity.length() < MIN_FLING {
                    out.push(wheel(Vec2::ZERO, TouchPhase::End));
                    out.push(Event::PointerGone);
                    self.state = State::Idle;
                } else {
                    self.state = State::Flinging { velocity };
                }
            }
            _ => {}
        }
        raw.events = out;
        self.release.is_some() || matches!(self.state, State::Waiting { .. } | State::Flinging { .. })
    }
}

/// The browser reports a touch twice: as touch events and as pointer events, which eframe
/// turns into mouse presses. Only the touch events are needed here (they say it is a finger),
/// so the pointer events of fingers are stopped before they reach the page.
#[cfg(target_arch = "wasm32")]
pub fn ignore_finger_pointer_events() {
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;
    let Some(window) = web_sys::window() else { return };
    let stop = Closure::<dyn Fn(web_sys::PointerEvent)>::new(|e: web_sys::PointerEvent| {
        if e.pointer_type() == "touch" {
            e.stop_propagation();
        }
    });
    for name in ["pointerdown", "pointerup"] {
        let _ = window.add_event_listener_with_callback_and_bool(name, stop.as_ref().unchecked_ref(), true);
    }
    stop.forget();
}

/// Whether a touch at `pos` lands on the main window (not a menu or a dialog) inside `area`.
pub fn over_view(ctx: &egui::Context, area: Rect, pos: Pos2) -> bool {
    area.contains(pos) && ctx.layer_id_at(pos).is_none_or(|l| l.order == egui::Order::Background)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, TouchDeviceId, TouchId};

    fn touch(phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch { device_id: TouchDeviceId(0), id: TouchId(0), phase, pos, force: None }
    }

    fn frame(ts: &mut TouchScroll, time: f64, events: Vec<Event>) -> Vec<Event> {
        let mut raw = RawInput { time: Some(time), events, ..Default::default() };
        ts.process(&mut raw, |_| true);
        raw.events
    }

    fn down(pos: Pos2) -> Vec<Event> {
        vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }, touch(TouchPhase::Start, pos)]
    }

    fn moved(pos: Pos2) -> Vec<Event> {
        vec![Event::PointerMoved(pos), touch(TouchPhase::Move, pos)]
    }

    fn up(pos: Pos2) -> Vec<Event> {
        vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }, Event::PointerGone, touch(TouchPhase::End, pos)]
    }

    fn presses(events: &[Event]) -> Vec<bool> {
        events.iter().filter_map(|e| if let Event::PointerButton { pressed, .. } = e { Some(*pressed) } else { None }).collect()
    }

    fn scrolled(events: &[Event]) -> Vec2 {
        events.iter().filter_map(|e| if let Event::MouseWheel { delta, .. } = e { Some(*delta) } else { None }).fold(Vec2::ZERO, |a, b| a + b)
    }

    #[test]
    fn a_tap_is_a_click() {
        let mut ts = TouchScroll::default();
        let p = pos2(100.0, 100.0);
        assert!(presses(&frame(&mut ts, 0.0, down(p))).is_empty());
        assert_eq!(presses(&frame(&mut ts, 0.05, moved(p + vec2(2.0, 1.0)))), Vec::<bool>::new());
        assert_eq!(presses(&frame(&mut ts, 0.1, up(p))), vec![true]);
        assert_eq!(presses(&frame(&mut ts, 0.12, vec![])), vec![false]);
    }

    #[test]
    fn a_drag_scrolls_and_never_presses() {
        let mut ts = TouchScroll::default();
        let p = pos2(100.0, 300.0);
        let mut all = frame(&mut ts, 0.0, down(p));
        all.extend(frame(&mut ts, 0.02, moved(p + vec2(1.0, -20.0))));
        all.extend(frame(&mut ts, 0.04, moved(p + vec2(2.0, -60.0))));
        all.extend(frame(&mut ts, 0.06, up(p + vec2(2.0, -60.0))));
        for k in 0..200 {
            all.extend(frame(&mut ts, 0.08 + k as f64 * 0.016, vec![]));
        }
        assert!(presses(&all).is_empty());
        let d = scrolled(&all);
        // mostly vertical, so locked to the vertical axis, and the momentum carries on
        assert_eq!(d.x, 0.0);
        assert!(d.y < -60.0, "{d:?}");
        assert!(matches!(all.iter().rev().find(|e| matches!(e, Event::MouseWheel { .. })), Some(Event::MouseWheel { phase: TouchPhase::End, .. })));
    }

    #[test]
    fn holding_still_starts_a_drag() {
        let mut ts = TouchScroll::default();
        let p = pos2(50.0, 50.0);
        frame(&mut ts, 0.0, down(p));
        assert_eq!(presses(&frame(&mut ts, 0.5, vec![])), vec![true]);
        let e = frame(&mut ts, 0.6, moved(p + vec2(40.0, 0.0)));
        assert!(e.iter().any(|e| matches!(e, Event::PointerMoved(_))));
        assert_eq!(scrolled(&e), Vec2::ZERO);
        assert_eq!(presses(&frame(&mut ts, 0.7, up(p + vec2(40.0, 0.0)))), vec![false]);
    }

    #[test]
    fn the_mouse_is_left_alone() {
        let mut ts = TouchScroll::default();
        let p = pos2(10.0, 10.0);
        let e = frame(&mut ts, 0.0, vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        assert_eq!(presses(&e), vec![true]);
    }
}
