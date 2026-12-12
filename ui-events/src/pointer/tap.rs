// Copyright 2026 the UI Events Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::{
    PointerButton, PointerButtonEvent, PointerEvent, PointerInfo, PointerState, PointerType,
    PointerUpdate, Vec,
};

const INTERVAL_NS: u64 = 500_000_000;

#[derive(Debug)]
struct Tap {
    pointer: PointerInfo,
    button: Option<PointerButton>,
    origin: [f64; 2],
    down: u64,
    up: Option<u64>,
    count: u8,
    bridge: bool,
    eligible: bool,
}

fn same_device(a: PointerInfo, b: PointerInfo) -> bool {
    a.pointer_type == b.pointer_type && a.persistent_device_id == b.persistent_device_id
}

fn logical(state: &PointerState, scale: [f64; 2]) -> [f64; 2] {
    [state.position.x / scale[0], state.position.y / scale[1]]
}

fn within(a: [f64; 2], b: [f64; 2], kind: PointerType) -> bool {
    let slop = match kind {
        PointerType::Touch => 12.0,
        PointerType::Pen => 6.0,
        _ => 2.0,
    };
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy < 2.0 * slop * slop
}

/// Counts consecutive completed taps in a platform-independent pointer stream.
///
/// Own one counter per input destination. Counts are authoritative, independent
/// of platform click hints. A drag retains its press count but cannot start
/// another tap series. Predicted samples do not affect the series.
#[derive(Debug, Default)]
pub struct TapCounter {
    taps: Vec<Tap>,
}

impl TapCounter {
    /// Discard all active and completed interactions, e.g. on focus loss.
    pub fn reset(&mut self) {
        self.taps.clear();
    }

    /// Annotate a translated event with click counts.
    ///
    /// The two scale factors convert physical coordinates to logical pixels.
    /// A platform may supply whether a contact is primary within its pointer
    /// type. When unknown, a lone contact is eligible to continue a series
    /// across transient pointer IDs. Concurrent contacts never bridge IDs.
    pub fn attach_count(
        &mut self,
        mut event: PointerEvent,
        scale: [f64; 2],
        primary: Option<bool>,
    ) -> PointerEvent {
        let scale = if scale.into_iter().all(|v| v.is_finite() && v > 0.0) {
            scale
        } else {
            self.reset();
            [1.0; 2]
        };
        match &mut event {
            PointerEvent::Down(edge) => self.down(edge, scale, primary),
            PointerEvent::Up(edge) => self.up(edge, scale),
            PointerEvent::Move(update) => self.motion(update, scale),
            PointerEvent::Cancel(pointer) => {
                self.taps
                    .retain(|tap| pointer.pointer_id.is_some() && tap.pointer != *pointer);
            }
            PointerEvent::Leave(pointer) => {
                // Touch/pen streams normally leave after release; that does
                // not invalidate a completed tap. A departure during a press
                // is no longer eligible to extend a series.
                for tap in &mut self.taps {
                    if tap.pointer == *pointer && tap.up.is_none() {
                        tap.eligible = false;
                    }
                }
            }
            PointerEvent::Enter(_) | PointerEvent::Scroll(_) | PointerEvent::Gesture(_) => {}
        }
        event
    }

    fn down(&mut self, edge: &mut PointerButtonEvent, scale: [f64; 2], primary: Option<bool>) {
        let time = edge.state.time;
        self.taps.retain(|tap| {
            tap.up
                .is_none_or(|up| time.checked_sub(up).is_some_and(|age| age < INTERVAL_NS))
        });
        let overlap = self.taps.iter().any(|tap| {
            tap.up.is_none()
                && tap.pointer != edge.pointer
                && same_device(tap.pointer, edge.pointer)
        });
        if overlap {
            for tap in &mut self.taps {
                if same_device(tap.pointer, edge.pointer) {
                    tap.bridge = false;
                }
            }
        }
        let bridge = primary.unwrap_or(true)
            && !overlap
            && matches!(
                edge.pointer.pointer_type,
                PointerType::Touch | PointerType::Pen
            );
        let same_series = |tap: &Tap| {
            tap.button == edge.button
                && (tap.pointer == edge.pointer
                    || (tap.bridge && bridge && same_device(tap.pointer, edge.pointer)))
        };
        let origin = logical(&edge.state, scale);
        let previous = self
            .taps
            .iter()
            .filter(|tap| same_series(tap))
            .max_by_key(|tap| (tap.up.is_none(), tap.up.unwrap_or(tap.down)));
        edge.state.count = previous
            .filter(|tap| tap.up.is_some() && within(tap.origin, origin, edge.pointer.pointer_type))
            .map_or(1, |tap| tap.count.saturating_add(1));
        self.taps.retain(|tap| !same_series(tap));
        self.taps.push(Tap {
            pointer: edge.pointer,
            button: edge.button,
            origin,
            down: time,
            up: None,
            count: edge.state.count,
            bridge,
            eligible: true,
        });
    }

    fn up(&mut self, edge: &mut PointerButtonEvent, scale: [f64; 2]) {
        edge.state.count = 0;
        if let Some(index) = self.taps.iter().position(|tap| {
            tap.up.is_none() && tap.pointer == edge.pointer && tap.button == edge.button
        }) {
            let tap = &mut self.taps[index];
            edge.state.count = tap.count;
            if tap.eligible
                && edge.state.time >= tap.down
                && within(
                    tap.origin,
                    logical(&edge.state, scale),
                    edge.pointer.pointer_type,
                )
            {
                tap.up = Some(edge.state.time);
            } else {
                self.taps.remove(index);
            }
        }
    }

    fn motion(&mut self, update: &mut PointerUpdate, scale: [f64; 2]) {
        let mut active = None;
        for tap in self
            .taps
            .iter_mut()
            .filter(|tap| tap.pointer == update.pointer && tap.up.is_none())
        {
            tap.eligible &= update
                .coalesced
                .iter()
                .chain(core::iter::once(&update.current))
                .filter(|state| state.time >= tap.down)
                .all(|state| {
                    within(
                        tap.origin,
                        logical(state, scale),
                        update.pointer.pointer_type,
                    )
                });
            let priority = (
                matches!(tap.button, None | Some(PointerButton::Primary)),
                tap.down,
            );
            if active.is_none_or(|(best, _)| priority >= best) {
                active = Some((priority, tap.count));
            }
        }
        let count = active.map_or(0, |(_, count)| count);
        update.current.count = count;
        for state in update.coalesced.iter_mut().chain(&mut update.predicted) {
            state.count = count;
        }
    }
}
