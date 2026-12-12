// Copyright 2025 the UI Events Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! This crate bridges [`winit`]'s native input events (mouse, touch, keyboard, etc.)
//! into the [`ui-events`] model.
//!
//! The primary entry point is [`WindowEventReducer`].
//!
//! [`ui-events`]: https://docs.rs/ui-events/

// LINEBENDER LINT SET - lib.rs - v3
// See https://linebender.org/wiki/canonical-lints/
// These lints shouldn't apply to examples or tests.
#![cfg_attr(not(test), warn(unused_crate_dependencies))]
// These lints shouldn't apply to examples.
#![warn(clippy::print_stdout, clippy::print_stderr)]
// Targeting e.g. 32-bit means structs containing usize can give false positives for 64-bit.
#![cfg_attr(target_pointer_width = "64", warn(clippy::trivially_copy_pass_by_ref))]
// END LINEBENDER LINT SET
#![no_std]

pub mod keyboard;
pub mod pointer;

extern crate alloc;
use alloc::{collections::BTreeMap, vec, vec::Vec};

#[cfg(not(target_arch = "wasm32"))]
extern crate std;

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;

#[cfg(target_arch = "wasm32")]
pub use web_time::Instant;

use ui_events::{
    ScrollDelta,
    keyboard::KeyboardEvent,
    pointer::{
        PersistentDeviceId, PointerButton, PointerButtonEvent, PointerButtons, PointerEvent,
        PointerGesture, PointerGestureEvent, PointerId, PointerInfo, PointerScrollEvent,
        PointerState, PointerType, PointerUpdate, TapCounter,
    },
};
use winit::{
    event::{DeviceId, ElementState, Force, MouseScrollDelta, Touch, TouchPhase, WindowEvent},
    keyboard::ModifiersState,
};

/// Manages stateful transformations of winit [`WindowEvent`].
///
/// Store a single instance of this per window, then call [`WindowEventReducer::reduce`]
/// on each [`WindowEvent`] for that window.
/// Use the [`WindowEventTranslation`] value to receive [`PointerEvent`]s and [`KeyboardEvent`]s.
///
/// This handles:
///  - [`ModifiersChanged`][`WindowEvent::ModifiersChanged`]
///  - [`KeyboardInput`][`WindowEvent::KeyboardInput`]
///  - [`Touch`][`WindowEvent::Touch`]
///  - [`MouseInput`][`WindowEvent::MouseInput`]
///  - [`MouseWheel`][`WindowEvent::MouseWheel`]
///  - [`CursorMoved`][`WindowEvent::CursorMoved`]
///  - [`CursorEntered`][`WindowEvent::CursorEntered`]
///  - [`CursorLeft`][`WindowEvent::CursorLeft`]
///  - [`PinchGesture`][`WindowEvent::PinchGesture`]
///  - [`RotationGesture`][`WindowEvent::RotationGesture`]
#[derive(Debug, Default)]
pub struct WindowEventReducer {
    /// State of modifiers.
    modifiers: ModifiersState,
    /// State of the primary mouse pointer.
    primary_state: PointerState,
    /// Click and tap counter.
    counter: TapCounter,
    touch_devices: Vec<DeviceId>,
    touches: BTreeMap<(DeviceId, u64), PointerInfo>,
    next_touch_id: u64,
    /// First time an event was received..
    first_instant: Option<Instant>,
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "There is no alternative to truncation here."
)]
impl WindowEventReducer {
    fn touch_pointer(&mut self, key: (DeviceId, u64)) -> Option<PointerInfo> {
        if let Some(pointer) = self.touches.get(&key) {
            return Some(*pointer);
        }
        let index = self
            .touch_devices
            .iter()
            .position(|device| *device == key.0)
            .unwrap_or_else(|| {
                self.touch_devices.push(key.0);
                self.touch_devices.len() - 1
            });
        let persistent_device_id =
            PersistentDeviceId::new(u64::try_from(index).ok()?.checked_add(1)?);
        // Native contact IDs occupy the full u64 domain and can be reused by
        // different devices. Allocate our own transient IDs, reserving 1 for
        // the primary mouse. A new contact gets a new identity even when the
        // platform reuses its finger index.
        let pointer_id = loop {
            self.next_touch_id = self.next_touch_id.wrapping_add(1).max(2);
            let candidate = PointerId::new(self.next_touch_id);
            if !self
                .touches
                .values()
                .any(|pointer| pointer.pointer_id == candidate)
            {
                break candidate;
            }
        };
        let pointer = PointerInfo {
            pointer_id,
            pointer_type: PointerType::Touch,
            persistent_device_id,
        };
        self.touches.insert(key, pointer);
        Some(pointer)
    }

    /// Process a [`WindowEvent`].
    pub fn reduce(
        &mut self,
        scale_factor: f64,
        we: &WindowEvent,
    ) -> Option<WindowEventTranslation> {
        const PRIMARY_MOUSE: PointerInfo = PointerInfo {
            pointer_id: Some(PointerId::PRIMARY),
            // TODO: Maybe transmute device.
            persistent_device_id: None,
            pointer_type: PointerType::Mouse,
        };

        let time = Instant::now()
            .duration_since(*self.first_instant.get_or_insert_with(Instant::now))
            .as_nanos() as u64;

        self.primary_state.time = time;
        self.primary_state.scale_factor = scale_factor;

        let translated = match we {
            WindowEvent::Focused(false) => {
                self.counter.reset();
                self.touches.clear();
                self.primary_state.buttons = Default::default();
                self.primary_state.count = 0;
                self.primary_state.pressure = 0.0;
                self.modifiers = ModifiersState::empty();
                self.primary_state.modifiers = Default::default();
                None
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                self.primary_state.modifiers = keyboard::from_winit_modifier_state(self.modifiers);
                None
            }
            WindowEvent::KeyboardInput { event, .. } => Some(WindowEventTranslation::Keyboard(
                keyboard::from_winit_keyboard_event(event.clone(), self.modifiers),
            )),
            WindowEvent::CursorEntered { .. } => Some(WindowEventTranslation::Pointer(
                PointerEvent::Enter(PRIMARY_MOUSE),
            )),
            WindowEvent::CursorLeft { .. } => Some(WindowEventTranslation::Pointer(
                PointerEvent::Leave(PRIMARY_MOUSE),
            )),
            WindowEvent::CursorMoved { position, .. } => {
                self.primary_state.position = *position;

                Some(WindowEventTranslation::Pointer(PointerEvent::Move(
                    PointerUpdate {
                        pointer: PRIMARY_MOUSE,
                        current: self.primary_state.clone(),
                        coalesced: vec![],
                        predicted: vec![],
                    },
                )))
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = pointer::try_from_winit_button(*button);
                if let Some(button) = button {
                    match state {
                        ElementState::Pressed => self.primary_state.buttons.insert(button),
                        ElementState::Released => self.primary_state.buttons.remove(button),
                    }
                }
                self.primary_state.pressure = if self.primary_state.buttons.is_empty() {
                    0.0
                } else {
                    0.5
                };
                let edge = PointerButtonEvent {
                    pointer: PRIMARY_MOUSE,
                    button,
                    state: self.primary_state.clone(),
                };
                Some(WindowEventTranslation::Pointer(match state {
                    ElementState::Pressed => PointerEvent::Down(edge),
                    ElementState::Released => PointerEvent::Up(edge),
                }))
            }
            WindowEvent::MouseWheel { delta, .. } => Some(WindowEventTranslation::Pointer(
                PointerEvent::Scroll(PointerScrollEvent {
                    pointer: PRIMARY_MOUSE,
                    delta: match *delta {
                        MouseScrollDelta::LineDelta(x, y) => ScrollDelta::LineDelta(x, y),
                        MouseScrollDelta::PixelDelta(p) => ScrollDelta::PixelDelta(p),
                    },
                    state: self.primary_state.clone(),
                }),
            )),
            // Winit documentation says delta can be NaN; that is totally useless, so discard.
            WindowEvent::PinchGesture { delta, .. } if delta.is_finite() => Some(
                WindowEventTranslation::Pointer(PointerEvent::Gesture(PointerGestureEvent {
                    pointer: PRIMARY_MOUSE,
                    gesture: PointerGesture::Pinch(*delta as f32),
                    state: self.primary_state.clone(),
                })),
            ),
            // Winit documentation says delta can be NaN; that is totally useless, so discard.
            WindowEvent::RotationGesture { delta, .. } if delta.is_finite() => {
                Some(WindowEventTranslation::Pointer(PointerEvent::Gesture(
                    PointerGestureEvent {
                        pointer: PRIMARY_MOUSE,
                        // Winit gives this in counterclockwise degrees.
                        gesture: PointerGesture::Rotate((-*delta).to_radians()),
                        state: self.primary_state.clone(),
                    },
                )))
            }
            WindowEvent::Touch(Touch {
                device_id,
                phase,
                id,
                location,
                force,
                ..
            }) => {
                use TouchPhase::*;

                let key = (*device_id, *id);
                let pointer = match phase {
                    Started => self.touch_pointer(key)?,
                    Moved => *self.touches.get(&key)?,
                    Cancelled | Ended => self.touches.remove(&key)?,
                };

                let active = matches!(phase, Started | Moved);
                let state = PointerState {
                    time,
                    scale_factor,
                    position: *location,
                    modifiers: self.primary_state.modifiers,
                    buttons: if active {
                        PointerButton::Primary.into()
                    } else {
                        PointerButtons::new()
                    },
                    pressure: if active {
                        force
                            .as_ref()
                            .map(Force::normalized)
                            .filter(|value| value.is_finite())
                            .map_or(0.5, |value| value.clamp(0.0, 1.0) as f32)
                    } else {
                        0.0
                    },
                    ..Default::default()
                };

                Some(WindowEventTranslation::Pointer(match phase {
                    Started => PointerEvent::Down(PointerButtonEvent {
                        pointer,
                        button: Some(PointerButton::Primary),
                        state,
                    }),
                    Moved => PointerEvent::Move(PointerUpdate {
                        pointer,
                        current: state,
                        coalesced: vec![],
                        predicted: vec![],
                    }),
                    Cancelled => PointerEvent::Cancel(pointer),
                    Ended => PointerEvent::Up(PointerButtonEvent {
                        pointer,
                        button: Some(PointerButton::Primary),
                        state,
                    }),
                }))
            }
            _ => None,
        };
        translated.map(|translation| match translation {
            WindowEventTranslation::Pointer(event) => WindowEventTranslation::Pointer(
                self.counter.attach_count(event, [scale_factor; 2], None),
            ),
            other => other,
        })
    }
}

/// Result of [`WindowEventReducer::reduce`].
#[derive(Debug)]
pub enum WindowEventTranslation {
    /// Resulting [`KeyboardEvent`].
    Keyboard(KeyboardEvent),
    /// Resulting [`PointerEvent`].
    Pointer(PointerEvent),
}

#[cfg(test)]
mod tests {
    // CI will fail unless cargo nextest can execute at least one test per workspace.
    // Delete this dummy test once we have an actual real test.
    #[test]
    fn dummy_test_until_we_have_a_real_test() {}
}
