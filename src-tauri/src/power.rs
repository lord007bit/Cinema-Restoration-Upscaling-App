// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! System standby control while an encode runs (Phase 6 fold-in 2).
//!
//! `SetThreadExecutionState` is per-CALLING-thread: both `keep_awake(true)`
//! and `keep_awake(false)` MUST run on the same thread — the job runner
//! thread brackets `run()` with them, so every terminal path (pause,
//! complete, cancel, failure) resets the state. If that thread dies
//! without resetting, Windows clears its execution state on thread exit,
//! and `exit_app` kills any live ffmpeg child before the process leaves.

/// Prevent system standby (allow display sleep) while `enable`.
/// No-op off Windows — CI runners and dev boxes are unaffected.
pub fn keep_awake(enable: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Power::{
            SetThreadExecutionState, EXECUTION_STATE,
        };
        // Win32 values (esflags): ES_CONTINUOUS 0x80000000,
        // ES_SYSTEM_REQUIRED 0x00000001. No ES_DISPLAY_REQUIRED — the
        // screen may sleep; only the machine stays awake (fold-in spec).
        const ES_CONTINUOUS: u32 = 0x8000_0000;
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        let flags = if enable {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        SetThreadExecutionState(EXECUTION_STATE(flags));
    }
    #[cfg(not(windows))]
    let _ = enable;
}
