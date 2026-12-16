// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

//! FilmSutra core library (PLAN §3).
//!
//! Modules implement Phases 2–4 of the roadmap: probe → filtergraph →
//! encoder → telemetry → priority → chunker → job (atomic state, resume,
//! single-command stitch) → preview (frame-aligned pair, quick-jump) →
//! estimator (capped-VBR sizes, 2.2× disk pre-flight).
//! Frontend never spawns processes — everything flows through the Tauri
//! commands in [`commands`].

pub mod chunker;
pub mod commands;
pub mod encoder;
pub mod estimator;
pub mod job;
pub mod filtergraph;
pub mod power;
pub mod priority;
pub mod probe;
pub mod preview;
pub mod telemetry;
pub mod tools;

/// Shared encoder-probe cache (locked for the whole app session).
/// The selected encoder is written into `job_state.json` per job (§4.5).
pub struct EncoderCache(pub std::sync::Mutex<encoder::EncoderCache>);

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        // Close-while-encoding guard (Phase 6 fold-in 2): never let the
        // window die silently over a live job — the frontend prompts
        // (Pause & Exit / Cancel & Exit / Keep Running).
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                use tauri::{Emitter, Manager};
                let app = window.app_handle();
                let running = {
                    // Bind the State first — it must outlive the guard (E0716).
                    let job_state = app.state::<commands::ActiveJob>();
                    let slot = job_state.0.lock().unwrap_or_else(|e| e.into_inner());
                    slot.as_ref()
                        .map(|h| h.running.load(std::sync::atomic::Ordering::SeqCst))
                        .unwrap_or(false)
                };
                if running {
                    api.prevent_close();
                    let _ = app.emit("app-close-requested", ());
                }
            }
        })
        .manage(EncoderCache(std::sync::Mutex::new(encoder::EncoderCache::load())))
        .manage(commands::ActiveJob::default())
        .invoke_handler(tauri::generate_handler![
            commands::probe_file,
            commands::detect_encoders,
            commands::list_presets,
            commands::scale_target,
            commands::render_preview,
            commands::quick_jump_scan,
            commands::estimate_size,
            commands::check_disk_space,
            commands::clear_preview,
            commands::start_job,
            commands::resume_job,
            commands::pause_job,
            commands::cancel_job,
            commands::find_interrupted_job,
            commands::reveal_output,
            commands::list_shaders,
            commands::exit_job,
            commands::exit_app,
            commands::system_info,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FilmSutra");
}
