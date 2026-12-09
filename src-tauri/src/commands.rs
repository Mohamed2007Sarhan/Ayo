//! Tauri commands. Each is a thin forwarder; errors are returned as redacted strings.
use crate::AppState;
use ayo_core::agent::{AgentEvent, ConfirmationGate};
use ayo_core::app::{AppService, ChatEvent, ChatInput, ChatResult, Settings};
use ayo_core::database::{Category, ConversationSummary, Memory, MemoryPatch, NewMemory, StoredMessage};
use ayo_core::system::{detect_desktop, DesktopInfo};
use ayo_core::AyoError;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};
use tokio_util::sync::CancellationToken;

type CmdResult<T> = Result<T, String>;
fn err(e: AyoError) -> String { AppService::describe_error(&e) }

#[derive(Serialize)]
pub struct FullStatus {
    has_api_key: bool,
    model: String,
    incognito: bool,
    desktop: DesktopInfo,
}

#[tauri::command]
pub async fn app_status(state: State<'_, AppState>) -> CmdResult<FullStatus> {
    let s = state.svc.status().map_err(err)?;
    Ok(FullStatus { has_api_key: s.has_api_key, model: s.model, incognito: s.incognito, desktop: detect_desktop(&|k| std::env::var(k).ok()) })
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CmdResult<Settings> { state.svc.settings().map_err(err) }

#[tauri::command]
pub async fn save_settings(state: State<'_, AppState>, settings: Settings) -> CmdResult<Settings> { state.svc.save_settings(settings).map_err(err) }

#[tauri::command]
pub async fn save_api_key(state: State<'_, AppState>, key: String) -> CmdResult<()> { state.svc.save_api_key(&key).map_err(err) }

#[tauri::command]
pub async fn clear_api_key(state: State<'_, AppState>) -> CmdResult<()> { state.svc.clear_api_key().map_err(err) }

#[tauri::command]
pub async fn test_connection(state: State<'_, AppState>) -> CmdResult<Value> {
    let h = state.svc.test_connection(CancellationToken::new()).await.map_err(err)?;
    Ok(json!({ "latency_ms": h.latency_ms as u64, "model_listed": h.model_listed }))
}

// ---------- chat ----------

#[tauri::command]
pub async fn chat_send(app: AppHandle, state: State<'_, AppState>, request_id: String, input: ChatInput) -> CmdResult<ChatResult> {
    let cancel = CancellationToken::new();
    state.chat_cancels.lock().unwrap().insert(request_id.clone(), cancel.clone());
    let (app2, rid) = (app.clone(), request_id.clone());
    let mut emit = move |ev: ChatEvent| { let _ = app2.emit("chat-event", json!({ "request_id": rid, "event": ev })); };
    let svc = state.svc.clone();
    let result = svc.chat(input, cancel, &mut emit).await;
    state.chat_cancels.lock().unwrap().remove(&request_id);
    result.map_err(err)
}

#[tauri::command]
pub async fn chat_cancel(state: State<'_, AppState>, request_id: String) -> CmdResult<()> {
    if let Some(c) = state.chat_cancels.lock().unwrap().get(&request_id) { c.cancel(); }
    Ok(())
}

#[tauri::command]
pub async fn list_conversations(state: State<'_, AppState>) -> CmdResult<Vec<ConversationSummary>> { state.svc.persistence.db().list_conversations(200).map_err(err) }

#[tauri::command]
pub async fn get_conversation(state: State<'_, AppState>, id: String) -> CmdResult<Vec<StoredMessage>> { state.svc.persistence.db().conversation_messages(&id).map_err(err) }

#[tauri::command]
pub async fn delete_conversation(state: State<'_, AppState>, id: String) -> CmdResult<bool> { state.svc.persistence.db().delete_conversation(&id).map_err(err) }

// ---------- memory ----------

#[tauri::command]
pub async fn memory_list(state: State<'_, AppState>, category: Option<Category>) -> CmdResult<Vec<Memory>> { state.svc.persistence.db().list_memories(category, 500).map_err(err) }

#[tauri::command]
pub async fn memory_search(state: State<'_, AppState>, query: String) -> CmdResult<Vec<Memory>> {
    Ok(state.svc.persistence.db().search_memories(&query, 100).map_err(err)?.into_iter().map(|h| h.memory).collect())
}

#[tauri::command]
pub async fn memory_save(state: State<'_, AppState>, content: String, category: Category, tags: Vec<String>, confirmed: bool) -> CmdResult<Value> {
    let out = state.svc.persistence
        .save_memory(NewMemory { category: Some(category), content, tags, source: Some("user".into()), ..Default::default() }, confirmed)
        .map_err(err)?;
    Ok(json!({ "id": out.id, "created": out.created }))
}

#[tauri::command]
pub async fn memory_update(state: State<'_, AppState>, id: String, category: Option<Category>, content: Option<String>) -> CmdResult<Memory> {
    state.svc.persistence.db().update_memory(&id, MemoryPatch { category, content, ..Default::default() }).map_err(err)
}

#[tauri::command]
pub async fn memory_delete(state: State<'_, AppState>, id: String) -> CmdResult<bool> { state.svc.persistence.db().delete_memory(&id).map_err(err) }

#[tauri::command]
pub async fn set_incognito(state: State<'_, AppState>, on: bool) -> CmdResult<()> { state.svc.persistence.set_incognito(on); Ok(()) }

#[tauri::command]
pub async fn wipe_data(state: State<'_, AppState>) -> CmdResult<()> { state.svc.persistence.db().wipe_user_data().map_err(err) }

#[tauri::command]
pub async fn export_memories(state: State<'_, AppState>) -> CmdResult<String> { state.svc.persistence.db().export_memories_json().map_err(err) }

#[tauri::command]
pub async fn import_memories(state: State<'_, AppState>, json: String) -> CmdResult<Value> {
    if state.svc.persistence.is_incognito() { return Err("Incognito mode is on: memories cannot be imported.".into()); }
    let r = state.svc.persistence.db().import_memories_json(&json).map_err(err)?;
    Ok(serde_json::json!({ "added": r.added, "skipped_duplicates": r.skipped_duplicates, "links_added": r.links_added }))
}

// ---------- agent ----------

#[tauri::command]
pub async fn agent_run(app: AppHandle, state: State<'_, AppState>, run_id: String, task: String) -> CmdResult<Value> {
    let cancel = CancellationToken::new();
    state.agent_cancels.lock().unwrap().insert(run_id.clone(), cancel.clone());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
    let (app2, rid) = (app.clone(), run_id.clone());
    let forward = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await { let _ = app2.emit("agent-event", json!({ "run_id": rid, "event": ev })); }
    });
    let gate: Arc<dyn ConfirmationGate> = state.gate.clone();
    let built = state.svc.build_agent(&state.agent_deps, gate, Some(tx));
    let result = match built {
        Ok(runner) => { let r = runner.run(&task, cancel).await; drop(runner); r } // dropping the runner closes the event channel
        Err(e) => Err(e),
    };
    let _ = forward.await;
    state.agent_cancels.lock().unwrap().remove(&run_id);
    result.map(|o| json!({ "final_text": o.final_text, "tool_calls_made": o.tool_calls_made, "steps": o.steps })).map_err(err)
}

#[tauri::command]
pub async fn agent_cancel(state: State<'_, AppState>, run_id: String) -> CmdResult<()> {
    if let Some(c) = state.agent_cancels.lock().unwrap().get(&run_id) { c.cancel(); }
    Ok(())
}

/// Called only from the UI's approval dialog. Returns false for unknown, expired or already-answered ids.
#[tauri::command]
pub async fn agent_confirm(state: State<'_, AppState>, id: String, approve: bool) -> CmdResult<bool> { Ok(state.gate.resolve(&id, approve)) }
