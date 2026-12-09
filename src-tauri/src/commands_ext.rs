//! Commands for translation, workspace, Lore Web, workflows, files, context, proactive, automation, web research, Gmail.
//! Thin forwarders; the logic and its tests live in `ayo-core`.
use crate::loops::active_window;
use crate::AppState;
use ayo_core::agent::{ConfirmationGate, ConfirmationRequest};
use ayo_core::automation::{AutomationPolicy, InputAction, YdotoolBackend};
use ayo_core::app::AppService;
use ayo_core::context::{Activity, ContextSettings};
use ayo_core::database::lore::{EntityDetail, LoreGraph};
use ayo_core::database::{Entity, NewTask, Note, NotePatch, Output, Reminder, SearchItem, Task, TaskFilter};
use ayo_core::fileops::{self, dispatch::FileOp, Ctx};
use ayo_core::gmail::{self, Email, GmailClient, OAuthConfig};
use ayo_core::proactive::{ErrorSignal, Gate, ProactiveSettings, Suggestion};
use ayo_core::translate::{Domain, HistoryItem, Lang, TextAction, TranslateOutput};
use ayo_core::websearch::{self, PageFetcher, Research, SearchProvider, SearxngProvider};
use ayo_core::workflow::{self, NewWorkflow, RunRecord, Workflow};
use ayo_core::AyoError;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio_util::sync::CancellationToken;

type R<T> = Result<T, String>;
fn e(x: AyoError) -> String { AppService::describe_error(&x) }
fn db(st: &State<'_, AppState>) -> Arc<ayo_core::database::Database> { st.svc.persistence.db().clone() }
fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }
fn register(st: &State<'_, AppState>, id: &str) -> CancellationToken { let c = CancellationToken::new(); st.op_cancels.lock().unwrap().insert(id.to_string(), c.clone()); c }
fn cancel(st: &State<'_, AppState>, id: &str) { if let Some(c) = st.op_cancels.lock().unwrap().get(id) { c.cancel(); } }
fn parse_domain(d: Option<String>) -> R<Domain> { serde_json::from_value(json!(d.unwrap_or_else(|| "general".into()))).map_err(|_| "domain must be general, medical or technical".to_string()) }
fn parse_lang(l: Option<String>) -> R<Option<Lang>> { match l { None => Ok(None), Some(s) if s.is_empty() || s == "auto" => Ok(None), Some(s) => Lang::parse(&s).map(Some).ok_or_else(|| "language must be ar or en".to_string()) } }

/// Gate that tells the UI about each request (workflows, automation) before waiting for the user's decision.
struct EmittingGate { inner: Arc<ayo_core::agent::ChannelGate>, app: AppHandle }
#[async_trait::async_trait]
impl ConfirmationGate for EmittingGate {
    async fn confirm(&self, req: ConfirmationRequest, cancel: &CancellationToken) -> bool { let _ = self.app.emit("confirmation-request", &req); self.inner.confirm(req, cancel).await }
}

// ---------- translation ----------
#[tauri::command]
pub async fn translate_text(state: State<'_, AppState>, text: String, src: Option<String>, dst: Option<String>, domain: Option<String>) -> R<TranslateOutput> {
    state.svc.translate(&text, parse_lang(src)?, parse_lang(dst)?, parse_domain(domain)?, CancellationToken::new()).await.map_err(e)
}
#[tauri::command]
pub async fn text_assist(state: State<'_, AppState>, action: TextAction, text: String, reply_lang: String, domain: Option<String>) -> R<String> {
    let lang = Lang::parse(&reply_lang).ok_or("language must be ar or en")?;
    state.svc.assist_text(action, &text, lang, parse_domain(domain)?, CancellationToken::new()).await.map_err(e)
}
#[tauri::command]
pub async fn translation_history(state: State<'_, AppState>) -> R<Vec<HistoryItem>> { db(&state).list_translations(100).map_err(e) }
#[tauri::command]
pub async fn translation_clear(state: State<'_, AppState>) -> R<usize> { db(&state).clear_translations().map_err(e) }

// ---------- workspace ----------
#[tauri::command]
pub async fn notes_list(state: State<'_, AppState>, query: Option<String>) -> R<Vec<Note>> {
    let d = db(&state);
    match query.filter(|q| !q.trim().is_empty()) { Some(q) => d.search_notes(&q, 200), None => d.list_notes(None, 500) }.map_err(e)
}
#[tauri::command]
pub async fn note_save(state: State<'_, AppState>, id: Option<String>, title: String, body: String, folder: String, pinned: bool) -> R<Note> {
    let d = db(&state);
    match id {
        Some(id) => d.update_note(&id, NotePatch { title: Some(title), body: Some(body), folder: Some(folder), pinned: Some(pinned), project: None }),
        None => { let n = d.create_note(&title, &body, &folder, None)?; if pinned { d.update_note(&n.id, NotePatch { pinned: Some(true), ..Default::default() }) } else { Ok(n) } }
    }.map_err(e)
}
#[tauri::command]
pub async fn note_delete(state: State<'_, AppState>, id: String) -> R<bool> { db(&state).delete_note(&id).map_err(e) }
#[tauri::command]
pub async fn tasks_list(state: State<'_, AppState>, include_done: bool, search: Option<String>) -> R<Vec<Task>> { db(&state).list_tasks(&TaskFilter { include_done, project: None, search }).map_err(e) }
#[tauri::command]
pub async fn task_save(state: State<'_, AppState>, id: Option<String>, task: NewTask) -> R<Task> { let d = db(&state); match id { Some(id) => d.update_task(&id, task), None => d.create_task(task) }.map_err(e) }
#[tauri::command]
pub async fn task_done(state: State<'_, AppState>, id: String, done: bool) -> R<Task> { db(&state).set_task_done(&id, done).map_err(e) }
#[tauri::command]
pub async fn task_delete(state: State<'_, AppState>, id: String) -> R<bool> { db(&state).delete_task(&id).map_err(e) }
#[tauri::command]
pub async fn reminders_list(state: State<'_, AppState>) -> R<Vec<Reminder>> { db(&state).list_reminders(false).map_err(e) }
#[tauri::command]
pub async fn reminder_create(state: State<'_, AppState>, title: String, body: String, when_text: Option<String>, due_at: Option<i64>, recur: Option<String>, tz_offset_secs: i64) -> R<Reminder> {
    let (due, rec) = match (due_at, when_text.as_deref().filter(|t| !t.trim().is_empty())) {
        (Some(d), _) => (d, recur.unwrap_or_else(|| "none".into())),
        (None, Some(t)) => { let p = ayo_core::timeutil::parse_when(t, now(), tz_offset_secs).ok_or("I could not understand that time. Try \"in 10 minutes\", \"tomorrow at 9\" or \"every day at 8am\".")?; (p.due_at, p.recur.to_string()) }
        _ => return Err("give a time, for example \"tomorrow at 9\"".into()),
    };
    db(&state).create_reminder(&title, &body, due, &rec, None).map_err(e)
}
#[tauri::command]
pub async fn reminder_delete(state: State<'_, AppState>, id: String) -> R<bool> { db(&state).delete_reminder(&id).map_err(e) }
#[tauri::command]
pub async fn outputs_list(state: State<'_, AppState>) -> R<Vec<Output>> { db(&state).list_outputs(200).map_err(e) }
#[tauri::command]
pub async fn workspace_search(state: State<'_, AppState>, query: String) -> R<Vec<SearchItem>> { db(&state).workspace_search(&query, 30).map_err(e) }

// ---------- Lore Web ----------
#[tauri::command]
pub async fn lore_graph(state: State<'_, AppState>) -> R<LoreGraph> { db(&state).lore_graph().map_err(e) }
#[tauri::command]
pub async fn lore_entity(state: State<'_, AppState>, id: String) -> R<Option<EntityDetail>> { db(&state).entity_detail(&id).map_err(e) }
#[tauri::command]
pub async fn lore_upsert(state: State<'_, AppState>, id: Option<String>, name: String, kind: String, description: String) -> R<Entity> {
    let d = db(&state);
    match id { Some(id) => d.update_entity(&id, &name, &kind, &description), None => d.upsert_entity(&name, &kind, &description).map(|x| x.0) }.map_err(e)
}
#[tauri::command]
pub async fn lore_add_fact(state: State<'_, AppState>, entity_id: String, text: String, source: Option<String>, memory_id: Option<String>) -> R<Value> {
    let f = db(&state).add_fact(&entity_id, &text, source.as_deref().or(Some("user")), memory_id.as_deref()).map_err(e)?;
    Ok(json!(f))
}
#[tauri::command]
pub async fn lore_add_relation(state: State<'_, AppState>, src: String, dst: String, relation: String) -> R<Value> { Ok(json!(db(&state).add_relation(&src, &dst, &relation, Some("user")).map_err(e)?)) }
#[tauri::command]
pub async fn lore_delete(state: State<'_, AppState>, kind: String, id: String) -> R<bool> {
    let d = db(&state);
    match kind.as_str() { "entity" => d.delete_entity(&id), "fact" => d.delete_fact(&id), "relation" => d.delete_relation(&id), _ => return Err("kind must be entity, fact or relation".into()) }.map_err(e)
}
#[tauri::command]
pub async fn lore_search(state: State<'_, AppState>, query: String) -> R<Vec<Entity>> { db(&state).lore_search(&query, 50).map_err(e) }
#[tauri::command]
pub async fn lore_extract(state: State<'_, AppState>, text: String, source: String) -> R<Value> {
    let r = state.svc.extract_lore(&text, &source, CancellationToken::new()).await.map_err(e)?;
    Ok(json!({ "entities": r.entities, "facts": r.facts, "relations": r.relations, "skipped": r.skipped }))
}

// ---------- workflows ----------
#[tauri::command]
pub async fn workflows_list(state: State<'_, AppState>) -> R<Vec<Workflow>> { db(&state).list_workflows().map_err(e) }
#[tauri::command]
pub async fn workflow_save(state: State<'_, AppState>, id: Option<String>, workflow: NewWorkflow) -> R<Workflow> { let d = db(&state); match id { Some(id) => d.update_workflow(&id, workflow), None => d.save_workflow(workflow) }.map_err(e) }
#[tauri::command]
pub async fn workflow_delete(state: State<'_, AppState>, id: String) -> R<bool> { db(&state).delete_workflow(&id).map_err(e) }
#[tauri::command]
pub async fn workflow_duplicate(state: State<'_, AppState>, id: String) -> R<Workflow> { db(&state).duplicate_workflow(&id).map_err(e) }
#[tauri::command]
pub async fn workflow_runs(state: State<'_, AppState>, id: String) -> R<Vec<RunRecord>> { db(&state).list_runs(&id, 30).map_err(e) }
#[tauri::command]
pub async fn workflow_cancel(state: State<'_, AppState>, run_id: String) -> R<()> { cancel(&state, &run_id); Ok(()) }
#[tauri::command]
pub async fn workflow_run(app: AppHandle, state: State<'_, AppState>, run_id: String, id: String) -> R<Value> {
    let d = db(&state);
    let wf = d.get_workflow(&id).map_err(e)?.ok_or("workflow not found")?;
    let tools = state.svc.build_tools(&state.agent_deps).map_err(e)?;
    let token = register(&state, &run_id);
    let rec = d.start_run(&wf.id).map_err(e)?;
    let gate = EmittingGate { inner: state.gate.clone(), app: app.clone() };
    let (a2, rid) = (app.clone(), run_id.clone());
    let report = workflow::run_workflow(&wf, &tools, &gate, &token, &move |s| { let _ = a2.emit("workflow-step", json!({ "run_id": rid, "step": s })); }).await;
    let status = format!("{:?}", report.status).to_lowercase();
    let _ = d.finish_run(rec, &status, &report.to_log_text());
    state.op_cancels.lock().unwrap().remove(&run_id);
    Ok(json!(report))
}

// ---------- files ----------
#[tauri::command]
pub async fn file_tools() -> R<Value> {
    Ok(json!(fileops::detect_tools().into_iter().map(|t| json!({"name": t.name, "installed": t.path.is_some(), "apt_package": t.apt_package, "used_for": t.used_for})).collect::<Vec<_>>()))
}
#[tauri::command]
pub async fn file_cancel(state: State<'_, AppState>, op_id: String) -> R<()> { cancel(&state, &op_id); Ok(()) }
#[tauri::command]
pub async fn file_op(app: AppHandle, state: State<'_, AppState>, op_id: String, op: Value) -> R<Value> {
    let op: FileOp = serde_json::from_value(op).map_err(|x| format!("invalid operation: {x}"))?;
    let tk = state.svc.build_toolkit(&state.agent_deps).map_err(e)?;
    let token = register(&state, &op_id);
    let (a2, id2) = (app.clone(), op_id.clone());
    let ctx = Ctx::new(token).with_progress(move |done, total| { let _ = a2.emit("file-progress", json!({ "op_id": id2, "done": done, "total": total })); });
    let res = tauri::async_runtime::spawn_blocking(move || tk.run(op, &ctx)).await.map_err(|x| x.to_string())?;
    state.op_cancels.lock().unwrap().remove(&op_id);
    res.map_err(e)
}

// ---------- context awareness / proactive / gaming ----------
#[tauri::command]
pub async fn context_get(state: State<'_, AppState>) -> R<ContextSettings> { Ok(state.context.lock().unwrap().settings.clone()) }
#[tauri::command]
pub async fn context_set(state: State<'_, AppState>, settings: ContextSettings) -> R<ContextSettings> {
    let json = serde_json::to_string(&settings).map_err(|x| x.to_string())?;
    db(&state).set_setting("context_settings", &json).map_err(e)?;
    state.context.lock().unwrap().settings = settings.clone();
    Ok(settings)
}
#[tauri::command]
pub async fn context_state(state: State<'_, AppState>) -> R<Value> {
    let c = state.context.lock().unwrap();
    let live = std::env::var("XDG_SESSION_TYPE").map(|v| v.eq_ignore_ascii_case("x11")).unwrap_or(false);
    Ok(json!({ "enabled": c.settings.enabled, "paused": c.settings.paused, "current": c.current(), "manual": c.manual(), "history": if state.svc.persistence.is_incognito() { vec![] } else { c.history() }, "live_detection": live,
               "note": if live { "Detecting the focused window through X11." } else { "Automatic window detection needs an X11 session; on Wayland choose your activity manually." } }))
}
#[tauri::command]
pub async fn context_set_manual(state: State<'_, AppState>, activity: Option<Activity>) -> R<()> { state.context.lock().unwrap().set_manual(activity); Ok(()) }
#[tauri::command]
pub async fn context_pause(state: State<'_, AppState>, paused: bool) -> R<()> { let mut c = state.context.lock().unwrap(); if paused { c.pause() } else { c.resume() }; Ok(()) }
#[tauri::command]
pub async fn proactive_get(state: State<'_, AppState>) -> R<ProactiveSettings> { Ok(state.proactive.lock().unwrap().settings.clone()) }
#[tauri::command]
pub async fn proactive_set(state: State<'_, AppState>, settings: ProactiveSettings) -> R<ProactiveSettings> {
    db(&state).set_setting("proactive_settings", &serde_json::to_string(&settings).map_err(|x| x.to_string())?).map_err(e)?;
    state.proactive.lock().unwrap().settings = settings.clone();
    Ok(settings)
}
#[tauri::command]
pub async fn proactive_report_error(state: State<'_, AppState>, activity: Activity, text: String) -> R<Option<Suggestion>> {
    let gate = Gate { incognito: state.svc.persistence.is_incognito(), fullscreen: false, gaming_mode: state.gaming_mode.load(Ordering::SeqCst) };
    Ok(state.proactive.lock().unwrap().report_error(&ErrorSignal { activity, text }, gate, now()))
}
#[tauri::command]
pub async fn set_gaming_mode(state: State<'_, AppState>, on: bool) -> R<()> { state.gaming_mode.store(on, Ordering::SeqCst); Ok(()) }

// ---------- input automation ----------
#[tauri::command]
pub async fn automation_start(state: State<'_, AppState>, apps: Vec<String>, confirm_each: bool) -> R<String> {
    let backend = YdotoolBackend::detect().ok_or("ydotool is not installed. Install it (sudo apt install ydotool) and start the ydotoold service, then try again.")?;
    let policy = AutomationPolicy { allowed_apps: apps, confirm_each, ..Default::default() };
    Ok(state.automation.start_session(policy, Arc::new(backend)).map_err(e)?.id.clone())
}
#[tauri::command]
pub async fn automation_perform(app: AppHandle, state: State<'_, AppState>, session_id: String, action: InputAction) -> R<()> {
    let s = state.automation.get(&session_id).ok_or("no such automation session (it may have been stopped)")?;
    let focus = tauri::async_runtime::spawn_blocking(active_window).await.ok().flatten()
        .ok_or("AYO cannot verify which application has focus on this session (Wayland), so it will not send input. Use an X11 session for input automation.")?;
    let gate = EmittingGate { inner: state.gate.clone(), app };
    s.perform(&action, &focus, &gate).await.map_err(e)
}
#[tauri::command]
pub async fn emergency_stop(state: State<'_, AppState>) -> R<usize> { Ok(state.automation.emergency_stop_all()) }
#[tauri::command]
pub async fn automation_reset(state: State<'_, AppState>) -> R<()> { state.automation.reset(); Ok(()) }

// ---------- web research ----------
#[tauri::command]
pub async fn web_research(state: State<'_, AppState>, question: String) -> R<Research> {
    let settings = state.svc.settings().map_err(e)?;
    let searx = (!settings.search_server_url.is_empty()).then(|| SearxngProvider { base_url: settings.search_server_url.clone() });
    let provider: Option<&dyn SearchProvider> = searx.as_ref().map(|s| s as &dyn SearchProvider);
    websearch::research(state.svc.model().map_err(e)?, provider, &PageFetcher::default(), &question, 4, CancellationToken::new()).await.map_err(e)
}

// ---------- Gmail (read-only) ----------
fn gmail_client(st: &State<'_, AppState>) -> R<GmailClient> {
    let id = db(st).get_setting("gmail_client_id").map_err(e)?.ok_or("Gmail is not set up: enter your Google OAuth client id in Settings > Integrations")?;
    let secret = st.svc.secrets().get("GMAIL_CLIENT_SECRET").map_err(e)?;
    Ok(GmailClient { cfg: OAuthConfig { client_id: id, client_secret: secret, endpoints: Default::default() }, store: st.svc.secrets().clone(), now: Arc::new(now) })
}
#[tauri::command]
pub async fn gmail_status(state: State<'_, AppState>) -> R<Value> {
    let id = db(&state).get_setting("gmail_client_id").map_err(e)?;
    let connected = match gmail_client(&state) { Ok(c) => c.is_connected().map_err(e)?, Err(_) => false };
    Ok(json!({ "configured": id.is_some(), "connected": connected, "scope": gmail::SCOPE_READONLY }))
}
#[tauri::command]
pub async fn gmail_connect(state: State<'_, AppState>, client_id: String, client_secret: Option<String>) -> R<()> {
    if client_id.trim().is_empty() { return Err("enter the OAuth client id from your Google Cloud project (see docs/INTEGRATIONS.md)".into()); }
    db(&state).set_setting("gmail_client_id", client_id.trim()).map_err(e)?;
    if let Some(s) = client_secret.filter(|s| !s.trim().is_empty()) { state.svc.secrets().set("GMAIL_CLIENT_SECRET", s.trim()).map_err(e)?; }
    let client = gmail_client(&state)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|x| x.to_string())?;
    let redirect = format!("http://127.0.0.1:{}/", listener.local_addr().map_err(|x| x.to_string())?.port());
    let req = client.cfg.authorization_request(&redirect);
    std::process::Command::new("xdg-open").arg(&req.url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|x| format!("could not open the browser: {x}"))?;
    let code = gmail::wait_for_code(listener, &req.state, Duration::from_secs(300)).await.map_err(e)?;
    let tokens = client.cfg.exchange_code(&code, &req.verifier, &redirect, now()).await.map_err(e)?;
    client.save_tokens(&tokens).map_err(e)
}
#[tauri::command]
pub async fn gmail_disconnect(state: State<'_, AppState>) -> R<()> { gmail_client(&state)?.disconnect().await.map_err(e) }
#[tauri::command]
pub async fn gmail_search(state: State<'_, AppState>, query: String, max: usize) -> R<Vec<Email>> { gmail_client(&state)?.search(&query, max).await.map_err(e) }
#[tauri::command]
pub async fn gmail_summarize(state: State<'_, AppState>, id: String, task: String) -> R<String> {
    // The email is sent to the AI provider only because the user explicitly asked for this action on this message.
    let mail = gmail_client(&state)?.get(&id).await.map_err(e)?;
    let what = if task == "tasks" { "List the action items and deadlines in this email as short bullet points." } else { "Summarize this email in 3 sentences." };
    state.svc.one_shot(gmail::email_messages(&mail, what), CancellationToken::new()).await.map_err(e)
}
