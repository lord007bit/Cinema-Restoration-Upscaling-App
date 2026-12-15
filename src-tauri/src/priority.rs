// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! Windows process priority (PLAN §3.5): Eco / Balanced / Full Speed.
//! Applied to the FFmpeg child process handle; changing mode mid-job applies
//! to the *next* chunk, never kills the running one.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PriorityMode {
    Eco,
    Balanced,
    FullSpeed,
}

/// (threads, x264/x265 preset) mapping from PLAN §3.5.
/// `threads = 0` means "let FFmpeg decide" (auto).
pub fn mapping(mode: PriorityMode) -> (u32, &'static str) {
    match mode {
        PriorityMode::Eco => (2, "veryfast"),
        PriorityMode::Balanced => (0, "medium"),
        PriorityMode::FullSpeed => (0, "slow"),
    }
}

/// Set the priority class of a child process by PID.
/// No-op (Ok) on non-Windows so smoke tests run everywhere.
pub fn apply_to_pid(pid: u32, mode: PriorityMode) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_priority(pid, mode)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, mode);
        Ok(())
    }
}

#[cfg(windows)]
fn windows_priority(pid: u32, mode: PriorityMode) -> Result<(), String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, SetPriorityClass, HIGH_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS,
        NORMAL_PRIORITY_CLASS, PROCESS_QUERY_INFORMATION, PROCESS_SET_INFORMATION,
        PROCESS_SET_QUOTA,
    };

    let access =
        PROCESS_QUERY_INFORMATION | PROCESS_SET_INFORMATION | PROCESS_SET_QUOTA;
    let class = match mode {
        PriorityMode::Eco => BELOW_NORMAL_PRIORITY_CLASS,
        PriorityMode::Balanced => NORMAL_PRIORITY_CLASS,
        PriorityMode::FullSpeed => HIGH_PRIORITY_CLASS,
    };

    unsafe {
        let handle =
            OpenProcess(access, false, pid).map_err(|e| format!("OpenProcess({pid}): {e}"))?;
        let result = SetPriorityClass(handle, class)
            .map_err(|e| format!("SetPriorityClass: {e}"));
        let _ = CloseHandle(handle);
        result.map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eco_is_light() {
        let (threads, preset) = mapping(PriorityMode::Eco);
        assert_eq!(threads, 2);
        assert_eq!(preset, "veryfast");
    }

    #[test]
    fn full_speed_uses_slow_preset() {
        let (_, preset) = mapping(PriorityMode::FullSpeed);
        assert_eq!(preset, "slow");
    }

    #[test]
    fn apply_is_safe_on_this_platform() {
        // Must never panic — no-op outside Windows.
        assert!(apply_to_pid(std::process::id(), PriorityMode::Balanced).is_ok());
    }
}
