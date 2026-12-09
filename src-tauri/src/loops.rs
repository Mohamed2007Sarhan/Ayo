//! Background loops. Each is cheap, local-only, and does nothing unless the user enabled the feature.
use crate::AppState;
use ayo_core::context::{probe, Signals, WindowInfo};
use ayo_core::proactive::Gate;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }

/// Focused window on X11 via `xprop` (no shell). Returns None on Wayland or when xprop is missing: AYO then relies on the
/// manual activity selector, because GNOME Wayland exposes no focused-window API to ordinary apps.
pub fn active_window() -> Option<WindowInfo> {
    if std::env::var("XDG_SESSION_TYPE").map(|v| v.to_lowercase()) != Ok("x11".into()) { return None; }
    let run = |args: &[&str]| std::process::Command::new("xprop").args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let id = probe::parse_active_window_id(&run(&["-root", "_NET_ACTIVE_WINDOW"])?)?;
    probe::parse_window(&run(&["-id", &id, "WM_CLASS", "_NET_WM_NAME", "_NET_WM_STATE"])?)
}

pub fn spawn_all(app: AppHandle) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move { reminders_and_nudges(a).await });
    let a = app.clone();
    tauri::async_runtime::spawn(async move { context_probe(a).await });
}

/// Every 30 s: fire due reminders (always: the user created them) and, if proactive mode is on, nudge about due tasks.
async fn reminders_and_nudges(app: AppHandle) {
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tick.tick().await;
        let Some(st) = app.try_state::<AppState>() else { continue };
        let db = st.svc.persistence.db().clone();
        let t = now();
        if let Ok(due) = db.due_reminders(t) {
            for r in due {
                let _ = app.emit("reminder-due", &r);
                let _ = app.notification().builder().title("AYO reminder").body(&r.title).show();
                let _ = db.mark_reminder_fired(&r.id, t);
            }
        }
        let gate = Gate { incognito: st.svc.persistence.is_incognito(), fullscreen: false, gaming_mode: st.gaming_mode.load(Ordering::SeqCst) };
        let tasks = db.tasks_due_soon(t, 3600).unwrap_or_default();
        let sug = st.proactive.lock().unwrap().tick_tasks(&tasks, gate, t);
        for s in sug {
            let _ = app.emit("suggestion", &s);
            let _ = app.notification().builder().title(&s.title).body(&s.reason).show();
        }
    }
}

/// Every 3 s, only if the user enabled context awareness, is not paused, and this is an X11 session.
async fn context_probe(app: AppHandle) {
    let mut tick = tokio::time::interval(Duration::from_secs(3));
    loop {
        tick.tick().await;
        let Some(st) = app.try_state::<AppState>() else { continue };
        { let c = st.context.lock().unwrap(); if !c.settings.enabled || c.settings.paused { continue; } }
        let Some(window) = tauri::async_runtime::spawn_blocking(active_window).await.ok().flatten() else { continue };
        let incognito = st.svc.persistence.is_incognito();
        let obs = st.context.lock().unwrap().observe(&Signals { window, a11y: None }, incognito, now());
        if obs.changed || obs.action.is_some() { let _ = app.emit("context-event", &obs); }
    }
}
