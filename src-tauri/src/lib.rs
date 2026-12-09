//! Thin Tauri shell over `ayo-core`. All logic that can be tested without a GUI lives in the core crate.
mod commands;
mod commands_ext;
mod keyring_store;
mod loops;

use ayo_core::agent::ChannelGate;
use ayo_core::app::{AgentDeps, AppService};
use ayo_core::automation::AutomationManager;
use ayo_core::context::{ContextEngine, ContextSettings};
use ayo_core::proactive::{ProactiveEngine, ProactiveSettings};
use ayo_core::database::Database;
use ayo_core::security::{ChainedSecretStore, EnvSecretStore};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};
use tokio_util::sync::CancellationToken;

pub struct AppState {
    pub svc: Arc<AppService>,
    pub gate: Arc<ChannelGate>,
    pub agent_deps: AgentDeps,
    pub chat_cancels: Mutex<HashMap<String, CancellationToken>>,
    pub agent_cancels: Mutex<HashMap<String, CancellationToken>>,
    /// Cancellation for workflows and file operations, keyed by run/op id.
    pub op_cancels: Mutex<HashMap<String, CancellationToken>>,
    pub context: Mutex<ContextEngine>,
    pub proactive: Mutex<ProactiveEngine>,
    pub automation: Arc<AutomationManager>,
    pub gaming_mode: AtomicBool,
}

/// Set only if the tray icon was created; the window hides on close only when it can be brought back.
pub struct TrayActive(pub AtomicBool);

fn xdg_dir(var: &str, fallback: &str, home: &PathBuf) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(fallback))
}

fn private_dir(p: &PathBuf) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(p)
}

fn init_state() -> Result<AppState, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("HOME is not set")?;
    let data = xdg_dir("XDG_DATA_HOME", ".local/share", &home);
    let app_data = data.join("ayo");
    private_dir(&app_data).map_err(|e| format!("cannot create {}: {e}", app_data.display()))?;
    let db = Arc::new(Database::open(&app_data.join("ayo.db")).map_err(|e| e.to_string())?);
    // Keyring first (explicit user choice), environment variable as fallback. Never a plaintext file.
    let secrets = Arc::new(ChainedSecretStore(vec![Box::new(keyring_store::KeyringSecretStore), Box::new(EnvSecretStore)]));
    let svc = Arc::new(AppService::with_nvidia(db.clone(), secrets).with_apps(ayo_core::agent::AppPolicy::default_desktop()));
    let load = |key: &str| db.get_setting(key).ok().flatten();
    let ctx_settings: ContextSettings = load("context_settings").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let pro_settings: ProactiveSettings = load("proactive_settings").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let (gate, mut asks) = ChannelGate::new(Duration::from_secs(180));
    // The agent runner already emits each confirmation request to the UI as an `agent-event`;
    // this receiver only has to stay alive (a gate without a listener denies everything).
    tauri::async_runtime::spawn(async move { while asks.recv().await.is_some() {} });
    Ok(AppState {
        svc,
        gate: Arc::new(gate),
        agent_deps: AgentDeps { home, trash_dir: data.join("Trash"), audit_path: app_data.join("audit.jsonl") },
        chat_cancels: Mutex::new(HashMap::new()),
        agent_cancels: Mutex::new(HashMap::new()),
        op_cancels: Mutex::new(HashMap::new()),
        context: Mutex::new(ContextEngine::new(ctx_settings)),
        proactive: Mutex::new(ProactiveEngine::new(pro_settings)),
        automation: Arc::new(AutomationManager::new()),
        gaming_mode: AtomicBool::new(false),
    })
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show AYO", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "emergency_stop", "Emergency stop (automation)", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &stop, &quit])?;
    let mut b = TrayIconBuilder::new().menu(&menu).tooltip("AYO")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "emergency_stop" => { if let Some(s) = app.try_state::<AppState>() { s.automation.emergency_stop_all(); } }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() { b = b.icon(icon.clone()); }
    b.build(app)?;
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let state = init_state().map_err(|e| format!("AYO could not start: {e}"))?;
            app.manage(state);
            let tray_ok = build_tray(app).map_err(|e| eprintln!("system tray unavailable: {e}")).is_ok();
            app.manage(TrayActive(AtomicBool::new(tray_ok)));
            loops::spawn_all(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let tray = window.app_handle().state::<TrayActive>();
                if tray.0.load(Ordering::SeqCst) {
                    api.prevent_close(); // keep running in the background; Quit lives in the tray menu
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_status, commands::get_settings, commands::save_settings,
            commands::save_api_key, commands::clear_api_key, commands::test_connection,
            commands::chat_send, commands::chat_cancel,
            commands::list_conversations, commands::get_conversation, commands::delete_conversation,
            commands::memory_list, commands::memory_search, commands::memory_save, commands::memory_update, commands::memory_delete,
            commands::set_incognito, commands::wipe_data, commands::export_memories, commands::import_memories,
            commands::agent_run, commands::agent_cancel, commands::agent_confirm,
            commands_ext::translate_text, commands_ext::text_assist, commands_ext::translation_history, commands_ext::translation_clear,
            commands_ext::notes_list, commands_ext::note_save, commands_ext::note_delete,
            commands_ext::tasks_list, commands_ext::task_save, commands_ext::task_done, commands_ext::task_delete,
            commands_ext::reminders_list, commands_ext::reminder_create, commands_ext::reminder_delete, commands_ext::outputs_list, commands_ext::workspace_search,
            commands_ext::lore_graph, commands_ext::lore_entity, commands_ext::lore_upsert, commands_ext::lore_add_fact, commands_ext::lore_add_relation, commands_ext::lore_delete, commands_ext::lore_search, commands_ext::lore_extract,
            commands_ext::workflows_list, commands_ext::workflow_save, commands_ext::workflow_delete, commands_ext::workflow_duplicate, commands_ext::workflow_runs, commands_ext::workflow_run, commands_ext::workflow_cancel,
            commands_ext::file_tools, commands_ext::file_op, commands_ext::file_cancel,
            commands_ext::context_get, commands_ext::context_set, commands_ext::context_state, commands_ext::context_set_manual, commands_ext::context_pause,
            commands_ext::proactive_get, commands_ext::proactive_set, commands_ext::proactive_report_error, commands_ext::set_gaming_mode,
            commands_ext::automation_start, commands_ext::automation_perform, commands_ext::emergency_stop, commands_ext::automation_reset,
            commands_ext::web_research, commands_ext::gmail_status, commands_ext::gmail_connect, commands_ext::gmail_disconnect, commands_ext::gmail_search, commands_ext::gmail_summarize,
        ])
        .run(tauri::generate_context!())
        .expect("error while running AYO");
}
