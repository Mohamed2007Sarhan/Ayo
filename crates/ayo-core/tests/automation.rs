use async_trait::async_trait;
use ayo_core::agent::{ConfirmationGate, ConfirmationRequest, DenyAllGate};
use ayo_core::automation::*;
use ayo_core::context::WindowInfo;
use ayo_core::AyoError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Test double that records what would have been sent to the desktop.
#[derive(Default)]
struct Rec { done: Mutex<Vec<InputAction>>, delay: Duration }
#[async_trait]
impl InputBackend for Rec {
    fn name(&self) -> &str { "rec" }
    async fn perform(&self, a: &InputAction) -> ayo_core::Result<()> { tokio::time::sleep(self.delay).await; self.done.lock().unwrap().push(a.clone()); Ok(()) }
}
struct Yes;
#[async_trait]
impl ConfirmationGate for Yes { async fn confirm(&self, _: ConfirmationRequest, _: &CancellationToken) -> bool { true } }
struct Log(Mutex<Vec<String>>, bool);
#[async_trait]
impl ConfirmationGate for Log { async fn confirm(&self, r: ConfirmationRequest, _: &CancellationToken) -> bool { self.0.lock().unwrap().push(r.summary); self.1 } }

fn win(app: &str) -> WindowInfo { WindowInfo { app_id: app.into(), title: "t".into(), fullscreen: false } }
fn policy(apps: &[&str], confirm: bool) -> AutomationPolicy { AutomationPolicy { allowed_apps: apps.iter().map(|s| s.to_string()).collect(), confirm_each: confirm, min_interval: Duration::from_millis(0), ..Default::default() } }
fn setup(apps: &[&str], confirm: bool) -> (AutomationManager, Arc<AutomationSession>, Arc<Rec>) {
    let rec = Arc::new(Rec::default());
    let m = AutomationManager::new();
    let s = m.start_session(policy(apps, confirm), rec.clone()).unwrap();
    (m, s, rec)
}
fn click() -> InputAction { InputAction::Click { button: MouseButton::Left, double: false } }

#[tokio::test]
async fn only_authorised_applications_receive_input() {
    let (_m, s, rec) = setup(&["libreoffice"], false);
    s.perform(&click(), &win("libreoffice-writer"), &Yes).await.unwrap();
    for app in ["firefox", "org.gnome.Terminal", ""] {
        assert!(matches!(s.perform(&click(), &win(app), &Yes).await, Err(AyoError::PermissionDenied(_))), "{app:?}");
    }
    assert_eq!(rec.done.lock().unwrap().len(), 1);
    let l = s.log();
    assert_eq!(l.iter().filter(|e| e.outcome.starts_with("refused")).count(), 3);
}

#[tokio::test]
async fn excluded_apps_are_refused_even_if_listed_as_allowed() {
    let (_m, s, rec) = setup(&["keepassxc", "code"], false);
    assert!(s.perform(&click(), &win("org.keepassxc.KeePassXC"), &Yes).await.is_err());
    assert!(s.perform(&click(), &win("code"), &Yes).await.is_ok());
    assert_eq!(rec.done.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn confirmation_is_requested_shown_and_respected() {
    let (_m, s, rec) = setup(&["code"], true);
    let g = Log(Mutex::new(vec![]), false);
    let r = s.perform(&InputAction::MoveMouse { x: 10, y: 20 }, &win("code"), &g).await;
    assert!(matches!(r, Err(AyoError::NotApproved(_))));
    assert_eq!(g.0.lock().unwrap()[0], "Move the pointer to (10, 20) in code");
    assert!(rec.done.lock().unwrap().is_empty(), "declined actions never reach the desktop");
    assert!(s.perform(&InputAction::MoveMouse { x: 10, y: 20 }, &win("code"), &Yes).await.is_ok());
    assert_eq!(s.log().iter().map(|l| l.outcome.as_str()).collect::<Vec<_>>(), ["declined", "done"]);
}

#[tokio::test]
async fn dangerous_key_combos_always_need_approval_even_without_confirm_each() {
    let (_m, s, rec) = setup(&["code"], false);
    for combo in ["Alt+F4", "ctrl+q", "Ctrl+W", "Delete", "super+l", "ctrl+shift+delete"] {
        let g = Log(Mutex::new(vec![]), false);
        assert!(matches!(s.perform(&InputAction::Key { combo: combo.into() }, &win("code"), &g).await, Err(AyoError::NotApproved(_))), "{combo}");
        assert!(g.0.lock().unwrap()[0].contains("potentially destructive"));
    }
    assert!(rec.done.lock().unwrap().is_empty());
    s.perform(&InputAction::Key { combo: "ctrl+c".into() }, &win("code"), &DenyAllGate).await.unwrap();
    assert_eq!(rec.done.lock().unwrap().len(), 1, "a harmless combo needs no prompt when confirm_each is off");
}

#[tokio::test]
async fn secrets_are_never_typed_and_bad_input_is_rejected() {
    let (_m, s, rec) = setup(&["code"], false);
    let w = win("code");
    for t in ["my password is hunter2", "4111 1111 1111 1111", "nvapi-ABCDEFGHIJKLMNOPQRST", "-----BEGIN RSA PRIVATE KEY-----"] {
        assert!(matches!(s.perform(&InputAction::TypeText { text: t.into() }, &w, &Yes).await, Err(AyoError::PermissionDenied(_))), "{t}");
    }
    for bad in [InputAction::TypeText { text: "".into() }, InputAction::TypeText { text: "x".repeat(501) }, InputAction::TypeText { text: "a\u{1b}[2J".into() },
                InputAction::MoveMouse { x: -1, y: 0 }, InputAction::MoveMouse { x: 0, y: 99_999 }, InputAction::Scroll { dx: 0, dy: 1000 },
                InputAction::Key { combo: "ctrl+".into() }, InputAction::Key { combo: "ctrl+shift".into() }, InputAction::Key { combo: "hyper+z".into() }, InputAction::Key { combo: "a+b".into() }] {
        assert!(matches!(s.perform(&bad, &w, &Yes).await, Err(AyoError::InvalidInput(_))), "{bad:?}");
    }
    s.perform(&InputAction::TypeText { text: "hello world\nsecond line".into() }, &w, &Yes).await.unwrap();
    assert_eq!(rec.done.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn session_action_limit_is_enforced() {
    let rec = Arc::new(Rec::default());
    let m = AutomationManager::new();
    let s = m.start_session(AutomationPolicy { max_actions: 3, ..policy(&["code"], false) }, rec.clone()).unwrap();
    for _ in 0..3 { s.perform(&click(), &win("code"), &Yes).await.unwrap(); }
    assert!(matches!(s.perform(&click(), &win("code"), &Yes).await, Err(AyoError::PermissionDenied(m)) if m.contains("limit")));
    assert_eq!(s.actions_performed(), 3);
}

#[tokio::test]
async fn emergency_stop_cancels_the_running_action_and_blocks_everything_after() {
    let rec = Arc::new(Rec { delay: Duration::from_secs(30), ..Default::default() });
    let m = Arc::new(AutomationManager::new());
    let s = m.start_session(policy(&["code"], false), rec.clone()).unwrap();
    let m2 = m.clone();
    tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(100)).await; assert_eq!(m2.emergency_stop_all(), 1); });
    let t0 = Instant::now();
    let r = s.perform(&click(), &win("code"), &Yes).await;
    assert!(matches!(r, Err(AyoError::Cancelled)), "{r:?}");
    assert!(t0.elapsed() < Duration::from_secs(2), "stopped promptly, not after the 30 s action");
    assert!(rec.done.lock().unwrap().is_empty());
    assert!(s.stopped() && matches!(s.perform(&click(), &win("code"), &Yes).await, Err(AyoError::Cancelled)));
    assert!(m.is_halted());
    assert!(m.start_session(policy(&["code"], false), rec.clone()).is_err(), "no new sessions until the user re-enables automation");
    m.reset();
    assert!(m.start_session(policy(&["code"], false), rec).is_ok());
}

#[tokio::test]
async fn emergency_stop_while_waiting_for_confirmation_denies_and_cancels() {
    struct Slow;
    #[async_trait]
    impl ConfirmationGate for Slow { async fn confirm(&self, _: ConfirmationRequest, c: &CancellationToken) -> bool { c.cancelled().await; false } }
    let (m, s, rec) = setup(&["code"], true);
    tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(80)).await; m.emergency_stop_all(); });
    assert!(matches!(s.perform(&click(), &win("code"), &Slow).await, Err(AyoError::Cancelled)));
    assert!(rec.done.lock().unwrap().is_empty());
}

#[tokio::test]
async fn rate_limit_spaces_actions_out() {
    let rec = Arc::new(Rec::default());
    let m = AutomationManager::new();
    let s = m.start_session(AutomationPolicy { min_interval: Duration::from_millis(150), ..policy(&["code"], false) }, rec).unwrap();
    let t0 = Instant::now();
    for _ in 0..3 { s.perform(&click(), &win("code"), &Yes).await.unwrap(); }
    assert!(t0.elapsed() >= Duration::from_millis(280), "{:?}", t0.elapsed());
}

#[test]
fn sessions_need_an_explicit_allow_list() {
    let m = AutomationManager::new();
    assert!(m.start_session(policy(&[], true), Arc::new(Rec::default())).is_err());
    assert!(m.start_session(policy(&["  "], true), Arc::new(Rec::default())).is_err());
}

// ---------- real backend: command construction + a stub binary standing in for ydotool ----------

#[test]
fn ydotool_arguments_are_built_correctly() {
    let a = |x: &InputAction| YdotoolBackend::args_for(x).unwrap();
    assert_eq!(a(&InputAction::MoveMouse { x: 100, y: 200 }), vec![vec!["mousemove", "--absolute", "-x", "100", "-y", "200"]]);
    assert_eq!(a(&InputAction::Click { button: MouseButton::Right, double: false }), vec![vec!["click", "0xC1"]]);
    assert_eq!(a(&InputAction::Click { button: MouseButton::Left, double: true }).len(), 2);
    assert_eq!(a(&InputAction::TypeText { text: "-rf; $(x)".into() }), vec![vec!["type", "--key-delay", "12", "--", "-rf; $(x)"]], "text is passed after `--` as one argument, never through a shell");
    assert_eq!(a(&InputAction::Key { combo: "Ctrl+Shift+T".into() }), vec![vec!["key", "29:1", "42:1", "20:1", "20:0", "42:0", "29:0"]]);
    assert_eq!(a(&InputAction::Scroll { dx: 0, dy: -3 }), vec![vec!["mousemove", "--wheel", "-x", "0", "-y", "-3"]]);
    assert!(YdotoolBackend::args_for(&InputAction::Key { combo: "nonsense".into() }).is_err());
}

#[tokio::test]
async fn ydotool_backend_runs_the_binary_and_reports_failures() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("calls.txt");
    let script = dir.path().join("ydotool");
    std::fs::write(&script, format!("#!/bin/sh\necho \"$@\" >> {}\nif [ \"$1\" = fail ]; then echo 'no uinput' >&2; exit 1; fi\n", out.display())).unwrap();
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    let b = YdotoolBackend { path: script, socket: None };
    b.perform(&InputAction::Click { button: MouseButton::Left, double: true }).await.unwrap();
    b.perform(&InputAction::TypeText { text: "hi there".into() }).await.unwrap();
    let calls = std::fs::read_to_string(&out).unwrap();
    assert_eq!(calls.lines().collect::<Vec<_>>(), ["click 0xC0", "click 0xC0", "type --key-delay 12 -- hi there"]);
    let broken = YdotoolBackend { path: "/bin/false".into(), socket: None };
    let e = broken.perform(&click()).await.unwrap_err().to_string();
    assert!(e.contains("ydotoold"), "{e}");
}
