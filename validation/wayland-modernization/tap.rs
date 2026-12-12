use ui_events::pointer::{
    PersistentDeviceId, PointerButton, PointerButtonEvent, PointerEvent, PointerId, PointerInfo,
    PointerState, PointerType, PointerUpdate, TapCounter,
};
use ui_events_winit::{WindowEventReducer, WindowEventTranslation};
use winit::event::{DeviceId, ElementState, MouseButton, Touch, TouchPhase, WindowEvent};

const MOUSE: PointerInfo = PointerInfo {
    pointer_id: Some(PointerId::PRIMARY),
    pointer_type: PointerType::Mouse,
    persistent_device_id: None,
};
const SCALE: [f64; 2] = [2.0, 3.0];

fn touch(id: u64) -> PointerInfo {
    PointerInfo {
        pointer_id: PointerId::new(id),
        pointer_type: PointerType::Touch,
        persistent_device_id: None,
    }
}

fn state(ms: u64, x: f64, y: f64) -> PointerState {
    let mut state = PointerState {
        time: ms * 1_000_000,
        count: 99,
        ..Default::default()
    };
    state.position.x = x * SCALE[0];
    state.position.y = y * SCALE[1];
    state
}

fn count(event: PointerEvent) -> u8 {
    match event {
        PointerEvent::Down(edge) | PointerEvent::Up(edge) => edge.state.count,
        PointerEvent::Move(update) => update.current.count,
        _ => panic!("expected positional event"),
    }
}

fn edge(
    counter: &mut TapCounter,
    pointer: PointerInfo,
    button: Option<PointerButton>,
    down: bool,
    state: PointerState,
) -> u8 {
    let edge = PointerButtonEvent {
        pointer,
        button,
        state,
    };
    count(counter.attach_count(
        if down {
            PointerEvent::Down(edge)
        } else {
            PointerEvent::Up(edge)
        },
        SCALE,
        None,
    ))
}

fn click(
    counter: &mut TapCounter,
    pointer: PointerInfo,
    button: Option<PointerButton>,
    ms: u64,
    x: f64,
    y: f64,
) -> u8 {
    let down = edge(counter, pointer, button, true, state(ms, x, y));
    assert_eq!(
        edge(counter, pointer, button, false, state(ms + 1, x, y)),
        down
    );
    down
}

#[test]
fn independent_buttons_devices_and_saturating_counts() {
    let mut counter = TapCounter::default();
    let left = Some(PointerButton::Primary);
    let right = Some(PointerButton::Secondary);
    assert_eq!(click(&mut counter, MOUSE, left, 0, 0.0, 0.0), 1);
    assert_eq!(click(&mut counter, MOUSE, right, 2, 0.0, 0.0), 1);
    assert_eq!(click(&mut counter, MOUSE, left, 4, 0.0, 0.0), 2);
    let other = PointerInfo {
        persistent_device_id: PersistentDeviceId::new(1),
        ..MOUSE
    };
    assert_eq!(click(&mut counter, other, left, 6, 0.0, 0.0), 1);
    for i in 0..300u64 {
        assert_eq!(
            click(&mut counter, MOUSE, left, 10 + i * 2, 0.0, 0.0),
            u8::try_from(i + 3).unwrap_or(u8::MAX)
        );
    }
    assert_eq!(click(&mut counter, MOUSE, left, 1110, 0.0, 0.0), 1);
    assert_eq!(click(&mut counter, MOUSE, left, 1112, 0.0, 2.5), 2);
    assert_eq!(click(&mut counter, MOUSE, left, 1114, 0.0, 5.5), 1);
    assert_eq!(click(&mut counter, MOUSE, left, 1, 0.0, 5.5), 1);
}

#[test]
fn actual_drag_samples_invalidate_series_but_predictions_do_not() {
    let mut counter = TapCounter::default();
    let button = Some(PointerButton::Primary);
    assert_eq!(click(&mut counter, MOUSE, button, 0, 0.0, 0.0), 1);
    assert_eq!(
        edge(&mut counter, MOUSE, button, true, state(2, 0.0, 0.0)),
        2
    );
    let moved = counter.attach_count(
        PointerEvent::Move(PointerUpdate {
            pointer: MOUSE,
            current: state(4, 0.0, 0.0),
            coalesced: vec![state(3, 10.0, 0.0)],
            predicted: vec![state(5, 20.0, 0.0)],
        }),
        SCALE,
        None,
    );
    let PointerEvent::Move(moved) = moved else {
        panic!("move expected")
    };
    assert_eq!(moved.current.count, 2);
    assert_eq!(moved.coalesced[0].count, 2);
    assert_eq!(moved.predicted[0].count, 2);
    assert_eq!(
        edge(&mut counter, MOUSE, button, false, state(5, 0.0, 0.0)),
        2
    );
    assert_eq!(
        edge(&mut counter, MOUSE, button, true, state(6, 0.0, 0.0)),
        1
    );
    counter.attach_count(
        PointerEvent::Move(PointerUpdate {
            pointer: MOUSE,
            current: state(7, 0.0, 0.0),
            coalesced: vec![],
            predicted: vec![state(8, 20.0, 0.0)],
        }),
        SCALE,
        None,
    );
    assert_eq!(
        edge(&mut counter, MOUSE, button, false, state(8, 0.0, 0.0)),
        1
    );
    assert_eq!(click(&mut counter, MOUSE, button, 9, 0.0, 0.0), 2);
}

#[test]
fn sequential_touch_ids_can_bridge_but_overlapping_contacts_cannot() {
    let mut counter = TapCounter::default();
    let first = touch(2);
    let second = touch(3);
    assert_eq!(click(&mut counter, first, None, 0, 0.0, 0.0), 1);
    counter.attach_count(PointerEvent::Leave(first), SCALE, Some(true));
    assert_eq!(
        edge(&mut counter, second, None, true, state(3, 0.0, 0.0)),
        2
    );
    let third = touch(4);
    assert_eq!(edge(&mut counter, third, None, true, state(4, 0.0, 0.0)), 1);
    assert_eq!(
        edge(&mut counter, second, None, false, state(5, 0.0, 0.0)),
        2
    );
    assert_eq!(
        edge(&mut counter, third, None, false, state(6, 0.0, 0.0)),
        1
    );
    assert_eq!(click(&mut counter, touch(5), None, 7, 0.0, 0.0), 1);
    counter.attach_count(PointerEvent::Cancel(touch(5)), SCALE, None);
    assert_eq!(click(&mut counter, touch(6), None, 9, 0.0, 0.0), 1);
    counter.reset();
    assert_eq!(click(&mut counter, touch(7), None, 11, 0.0, 0.0), 1);
}

fn native_count(reducer: &mut WindowEventReducer, event: WindowEvent) -> u8 {
    match reducer.reduce(2.0, &event) {
        Some(WindowEventTranslation::Pointer(event)) => count(event),
        _ => panic!("expected pointer translation"),
    }
}

#[test]
fn native_translation_uses_the_same_series_and_focus_reset() {
    let mut reducer = WindowEventReducer::default();
    let device_id = DeviceId::dummy();
    let mouse = |button, state| WindowEvent::MouseInput {
        device_id,
        state,
        button,
    };
    for (button, expected) in [
        (MouseButton::Left, 1),
        (MouseButton::Right, 1),
        (MouseButton::Left, 2),
    ] {
        assert_eq!(
            native_count(&mut reducer, mouse(button, ElementState::Pressed)),
            expected
        );
        assert_eq!(
            native_count(&mut reducer, mouse(button, ElementState::Released)),
            expected
        );
    }
    reducer.reduce(2.0, &WindowEvent::Focused(false));
    assert_eq!(
        native_count(
            &mut reducer,
            mouse(MouseButton::Left, ElementState::Pressed)
        ),
        1
    );
    let event = WindowEvent::Touch(Touch {
        device_id,
        phase: TouchPhase::Started,
        location: (20.0, 30.0).into(),
        force: None,
        id: 0,
    });
    let Some(WindowEventTranslation::Pointer(PointerEvent::Down(edge))) =
        reducer.reduce(2.0, &event)
    else {
        panic!("expected touch press")
    };
    assert_eq!(edge.state.count, 1);
    assert_eq!(edge.state.scale_factor, 2.0);
    assert_ne!(edge.pointer.pointer_id, Some(PointerId::PRIMARY));
    assert!(edge.pointer.persistent_device_id.is_some());
    let first = edge.pointer;
    let contact = |id, phase| {
        WindowEvent::Touch(Touch {
            device_id,
            phase,
            location: (20.0, 30.0).into(),
            force: None,
            id,
        })
    };
    let Some(WindowEventTranslation::Pointer(PointerEvent::Down(second))) =
        reducer.reduce(2.0, &contact(u64::MAX, TouchPhase::Started))
    else {
        panic!("second touch expected")
    };
    assert_ne!(first.pointer_id, second.pointer.pointer_id);
    assert_eq!(
        first.persistent_device_id,
        second.pointer.persistent_device_id
    );
    assert_eq!(second.state.count, 1);
    let Some(WindowEventTranslation::Pointer(PointerEvent::Up(release))) =
        reducer.reduce(2.0, &contact(0, TouchPhase::Ended))
    else {
        panic!("first release expected")
    };
    assert_eq!(release.pointer, first);
    assert!(
        reducer
            .reduce(2.0, &contact(0, TouchPhase::Moved))
            .is_none()
    );
    reducer.reduce(2.0, &WindowEvent::Focused(false));
    assert!(
        reducer
            .reduce(2.0, &contact(u64::MAX, TouchPhase::Ended))
            .is_none()
    );
}
