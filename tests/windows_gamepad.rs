//! Reads the ViGEm pad back through XInput. Needs the ViGEmBus driver, so it is
//! ignored by default: `cargo test --test windows_gamepad -- --ignored`.
#![cfg(windows)]

use std::thread::sleep;
use std::time::{Duration, Instant};

use gmk_linux::mapping::StickOutput;
use gmk_linux::output::windows::VirtualOutput;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputState {
    packet: u32,
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    lx: i16,
    ly: i16,
    rx: i16,
    ry: i16,
}

#[link(name = "xinput")]
unsafe extern "system" {
    fn XInputGetState(user_index: u32, state: *mut XInputState) -> u32;
}

const XINPUT_A: u16 = 0x1000;

fn slots() -> Vec<(u32, XInputState)> {
    (0..4)
        .filter_map(|index| {
            let mut state = XInputState::default();
            // SAFETY: `state` is a valid, writable XINPUT_STATE.
            (unsafe { XInputGetState(index, &mut state) } == 0).then_some((index, state))
        })
        .collect()
}

/// Polls until `check` matches a connected slot, since the pad enumerates asynchronously.
fn wait_for(check: impl Fn(&XInputState) -> bool) -> Option<u32> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some((index, _)) = slots().into_iter().find(|(_, state)| check(state)) {
            return Some(index);
        }
        sleep(Duration::from_millis(50));
    }
    None
}

#[test]
#[ignore = "requires the ViGEmBus driver"]
fn pad_reports_axes_and_buttons_through_xinput() {
    let before = slots().len();
    let mut output = VirtualOutput::gamepad("unused", false).expect("create the pad");

    // Linux convention: y = -1.0 is up, which XInput must report as +32767.
    output
        .update(StickOutput { x: -1.0, y: -1.0 }, true, false)
        .expect("update");
    let slot = wait_for(|s| s.lx == -i16::MAX && s.ly == i16::MAX && s.buttons & XINPUT_A != 0)
        .expect("XInput never showed X=-32767, Y=+32767, A pressed");

    output.neutralize().expect("neutralize");
    assert!(
        wait_for(|s| s.lx == 0 && s.ly == 0 && s.buttons == 0).is_some(),
        "pad (slot {slot}) did not return to neutral"
    );

    drop(output);
    let deadline = Instant::now() + Duration::from_secs(3);
    while slots().len() > before && Instant::now() < deadline {
        sleep(Duration::from_millis(50));
    }
    assert_eq!(slots().len(), before, "pad was not unplugged on drop");
}
