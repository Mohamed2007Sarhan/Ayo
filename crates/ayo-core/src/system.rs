//! Desktop-environment detection and an honest capability report.
//! Takes an env lookup function so it is testable without touching the real environment.
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DesktopInfo {
    /// "Wayland" | "X11" | "Unknown"
    pub session_type: String,
    /// e.g. "GNOME", "KDE", "Unknown"
    pub desktop_env: String,
    pub wayland: bool,
    /// Human-readable limitations/requirements that apply in this environment.
    pub notes: Vec<String>,
}

pub fn detect_desktop(env: &dyn Fn(&str) -> Option<String>) -> DesktopInfo {
    let get = |k: &str| env(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let session = get("XDG_SESSION_TYPE").map(|s| s.to_lowercase());
    let wayland_display = get("WAYLAND_DISPLAY").is_some();
    let x_display = get("DISPLAY").is_some();
    let wayland = session.as_deref() == Some("wayland") || (session.is_none() && wayland_display);
    let x11 = session.as_deref() == Some("x11") || (session.is_none() && !wayland_display && x_display);
    let session_type = if wayland { "Wayland" } else if x11 { "X11" } else { "Unknown" }.to_string();

    let raw = get("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let desktop_env = if raw.contains("gnome") || raw.contains("unity") || raw.contains("ubuntu") { "GNOME" }
        else if raw.contains("kde") || raw.contains("plasma") { "KDE" }
        else if raw.contains("xfce") { "XFCE" }
        else if raw.contains("cinnamon") { "Cinnamon" }
        else if raw.contains("sway") || raw.contains("hyprland") { "wlroots compositor" }
        else { "Unknown" }.to_string();

    let mut notes = Vec::new();
    if wayland {
        notes.push("Wayland: screen capture and region selection go through the XDG Desktop Portal, which shows a permission prompt. Apps cannot capture silently.".into());
        notes.push("Wayland: global shortcuts must be registered through the portal or GNOME's own keyboard settings; some compositors do not support them.".into());
    }
    if x11 { notes.push("X11 session: global shortcuts and screen capture work directly, but any app can observe the screen, so AYO still asks before capturing.".into()); }
    if desktop_env == "GNOME" {
        notes.push("GNOME: the system tray needs the AppIndicator extension (Ubuntu ships it enabled). Without it, AYO stays reachable from the Activities overview.".into());
    }
    if session_type == "Unknown" { notes.push("No graphical session detected (headless or unusual setup); desktop features are unavailable.".into()); }
    DesktopInfo { session_type, desktop_env, wayland, notes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn d(pairs: &[(&str, &str)]) -> DesktopInfo {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        detect_desktop(&|k| m.get(k).cloned())
    }

    #[test]
    fn ubuntu_gnome_wayland() {
        let i = d(&[("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "ubuntu:GNOME"), ("WAYLAND_DISPLAY", "wayland-0")]);
        assert_eq!((i.session_type.as_str(), i.desktop_env.as_str(), i.wayland), ("Wayland", "GNOME", true));
        assert!(i.notes.iter().any(|n| n.contains("XDG Desktop Portal")));
        assert!(i.notes.iter().any(|n| n.contains("AppIndicator")));
    }
    #[test]
    fn gnome_on_x11_is_not_wayland() {
        let i = d(&[("XDG_SESSION_TYPE", "x11"), ("XDG_CURRENT_DESKTOP", "GNOME"), ("DISPLAY", ":0")]);
        assert_eq!((i.session_type.as_str(), i.wayland), ("X11", false));
        assert!(!i.notes.iter().any(|n| n.contains("Wayland:")));
    }
    #[test]
    fn falls_back_to_display_variables_when_session_type_missing() {
        assert!(d(&[("WAYLAND_DISPLAY", "wayland-1")]).wayland);
        assert_eq!(d(&[("DISPLAY", ":1")]).session_type, "X11");
    }
    #[test]
    fn headless_is_reported_honestly() {
        let i = d(&[]);
        assert_eq!((i.session_type.as_str(), i.desktop_env.as_str()), ("Unknown", "Unknown"));
        assert!(i.notes.iter().any(|n| n.contains("No graphical session")));
    }
    #[test]
    fn other_desktops_and_blank_values() {
        assert_eq!(d(&[("XDG_CURRENT_DESKTOP", "KDE")]).desktop_env, "KDE");
        assert_eq!(d(&[("XDG_CURRENT_DESKTOP", "sway")]).desktop_env, "wlroots compositor");
        assert_eq!(d(&[("XDG_SESSION_TYPE", "  "), ("DISPLAY", ":0")]).session_type, "X11");
    }
}
