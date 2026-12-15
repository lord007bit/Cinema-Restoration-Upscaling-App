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
        ])
        .run(tauri::generate_context!())
        .expect("error while running FilmSutra");
}
