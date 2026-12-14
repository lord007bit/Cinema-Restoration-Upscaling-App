//! FilmSutra core library (PLAN §3).
//!
//! Modules implement Phase 2 of the roadmap: probe → filtergraph → encoder →
//! telemetry → priority. Chunking/job state/preview arrive in Phases 3–4.
//! Frontend never spawns processes — everything flows through the Tauri
//! commands in [`commands`].

pub mod commands;
pub mod encoder;
pub mod filtergraph;
pub mod priority;
pub mod probe;
pub mod telemetry;
pub mod tools;

/// Shared encoder-probe cache (locked for the whole app session).
/// The selected encoder is written into `job_state.json` per job (§4.5).
pub struct EncoderCache(pub std::sync::Mutex<encoder::EncoderCache>);

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(EncoderCache(std::sync::Mutex::new(encoder::EncoderCache::load())))
        .invoke_handler(tauri::generate_handler![
            commands::probe_file,
            commands::detect_encoders,
            commands::list_presets,
            commands::scale_target,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FilmSutra");
}
