//! Filesystem path validation.
//!
//! Every path a tool touches goes through here. Rules:
//! * must be absolute (or start with `~/`); NUL bytes and `..` components are rejected outright;
//! * the path is canonicalised (symlinks resolved) *before* the allow-list check, so a symlink
//!   inside an allowed folder cannot lead outside it;
//! * allow-list matching is component-wise (`/home/u/Documents2` is not inside `/home/u/Documents`);
//! * protected locations (SSH/GPG keys, browser profiles, AYO's own data…) are denied even
//!   when they sit under an allowed root;
//! * writes never go through a symlink at the final component.
//!
//! Known limit: a check-then-use race (TOCTOU) remains possible if another process swaps
//! path components between validation and use; the executor re-validates immediately before use.
use crate::{AyoError, Result};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PathPolicy {
    home: PathBuf,
    roots: Vec<PathBuf>,
    denied: Vec<PathBuf>,
}

fn canon_or_abs(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

impl PathPolicy {
    pub fn new(home: &Path, roots: &[PathBuf], denied: &[PathBuf]) -> Result<Self> {
        let home = std::fs::canonicalize(home).map_err(|e| AyoError::InvalidInput(format!("home directory unusable: {e}")))?;
        let roots: Vec<PathBuf> = roots.iter().filter_map(|r| std::fs::canonicalize(r).ok()).filter(|r| r.is_dir()).collect();
        if roots.is_empty() {
            return Err(AyoError::InvalidInput("no allowed folders exist; configure at least one in Agent settings".into()));
        }
        let denied = denied.iter().map(|d| canon_or_abs(d)).collect();
        Ok(Self { home, roots, denied })
    }

    /// Default policy: the user's common folders, minus credential/profile/app-data locations.
    pub fn default_for_home(home: &Path) -> Result<Self> { Self::default_with_extra(home, &[]) }

    /// Default policy plus user-added folders (which must still avoid the protected locations).
    pub fn default_with_extra(home: &Path, extra: &[PathBuf]) -> Result<Self> {
        let mut roots: Vec<PathBuf> = ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music", "Projects"].iter().map(|d| home.join(d)).collect();
        roots.extend(extra.iter().cloned());
        let denied: Vec<PathBuf> = [
            ".ssh", ".gnupg", ".aws", ".kube", ".docker", ".password-store", ".mozilla", ".config/google-chrome", ".config/chromium",
            ".config/ayo", ".local/share/ayo", ".cache/ayo", ".local/share/keyrings", ".bash_history", ".netrc",
        ].iter().map(|d| home.join(d)).collect();
        Self::new(home, &roots, &denied)
    }

    pub fn home(&self) -> &Path { &self.home }
    pub fn roots(&self) -> &[PathBuf] { &self.roots }

    fn lexical(&self, raw: &str) -> Result<PathBuf> {
        if raw.is_empty() { return Err(AyoError::InvalidInput("path is empty".into())); }
        if raw.len() > 4096 { return Err(AyoError::InvalidInput("path is too long".into())); }
        if raw.contains('\0') { return Err(AyoError::InvalidInput("path contains a NUL byte".into())); }
        let p = if raw == "~" { self.home.clone() } else if let Some(rest) = raw.strip_prefix("~/") { self.home.join(rest) } else { PathBuf::from(raw) };
        if !p.is_absolute() {
            return Err(AyoError::InvalidInput(format!("'{raw}' is a relative path; use an absolute path or one starting with ~/")));
        }
        if p.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(AyoError::PermissionDenied("paths containing '..' are not allowed".into()));
        }
        Ok(p)
    }

    pub fn is_denied(&self, canonical: &Path) -> bool {
        self.denied.iter().any(|d| canonical.starts_with(d))
    }

    pub fn is_root(&self, canonical: &Path) -> bool {
        self.roots.iter().any(|r| r == canonical)
    }

    fn check_allowed(&self, canonical: &Path) -> Result<()> {
        if self.is_denied(canonical) {
            return Err(AyoError::PermissionDenied(format!("{} is a protected location", canonical.display())));
        }
        if !self.roots.iter().any(|r| canonical.starts_with(r)) {
            return Err(AyoError::PermissionDenied(format!("{} is outside the folders the agent may access", canonical.display())));
        }
        Ok(())
    }

    /// Resolve a path that must already exist.
    pub fn resolve_existing(&self, raw: &str) -> Result<PathBuf> {
        let lex = self.lexical(raw)?;
        let canon = match std::fs::canonicalize(&lex) {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Don't leak whether protected paths exist: check the lexical path first.
                self.check_allowed(&lex)?;
                return Err(AyoError::InvalidInput(format!("{} does not exist", lex.display())));
            }
            Err(e) => return Err(AyoError::Io(format!("{}: {e}", lex.display()))),
        };
        self.check_allowed(&canon)?;
        Ok(canon)
    }

    /// Resolve a path that may not exist yet (create/write/move/copy destination).
    /// The parent must exist and be allowed; the final component must not be a symlink.
    pub fn resolve_new(&self, raw: &str) -> Result<PathBuf> {
        let lex = self.lexical(raw)?;
        let name = lex.file_name().ok_or_else(|| AyoError::InvalidInput("path has no file name".into()))?.to_owned();
        let parent = lex.parent().ok_or_else(|| AyoError::InvalidInput("path has no parent".into()))?;
        let parent_c = std::fs::canonicalize(parent).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound { AyoError::InvalidInput(format!("parent folder {} does not exist", parent.display())) } else { AyoError::Io(e.to_string()) }
        })?;
        self.check_allowed(&parent_c)?;
        let candidate = parent_c.join(&name);
        if let Ok(md) = std::fs::symlink_metadata(&candidate) {
            if md.file_type().is_symlink() {
                return Err(AyoError::PermissionDenied(format!("{} is a symbolic link; refusing to write through it", candidate.display())));
            }
        }
        self.check_allowed(&candidate)?;
        Ok(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    struct Fx { _t: tempfile::TempDir, home: PathBuf, policy: PathPolicy, outside: PathBuf }

    fn fx() -> Fx {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap().join("home");
        for d in ["Documents", "Documents2", "Downloads", ".ssh", "Documents/.ayo-hidden"] { fs::create_dir_all(home.join(d)).unwrap(); }
        fs::write(home.join("Documents/a.txt"), "hello").unwrap();
        fs::write(home.join(".ssh/id_rsa"), "PRIVATE").unwrap();
        fs::write(home.join("Documents2/x.txt"), "sibling").unwrap();
        let outside = home.parent().unwrap().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "top secret").unwrap();
        let policy = PathPolicy::new(&home, &[home.join("Documents"), home.join("Downloads")], &[home.join(".ssh"), home.join("Documents/.ayo-hidden")]).unwrap();
        Fx { _t: t, home, policy, outside }
    }

    #[test]
    fn allows_files_in_allowed_roots_and_expands_tilde() {
        let f = fx();
        assert_eq!(f.policy.resolve_existing(f.home.join("Documents/a.txt").to_str().unwrap()).unwrap(), f.home.join("Documents/a.txt"));
        // "~" expands to the *policy's* home
        assert!(f.policy.resolve_existing("~/Documents/a.txt").is_ok());
        assert!(f.policy.resolve_existing("~/Documents").is_ok());
    }

    #[test]
    fn rejects_dotdot_even_when_result_would_be_allowed() {
        let f = fx();
        let p = format!("{}/Documents/../Documents/a.txt", f.home.display());
        assert!(matches!(f.policy.resolve_existing(&p), Err(AyoError::PermissionDenied(_))));
        let esc = format!("{}/Documents/../../outside/secret.txt", f.home.display());
        assert!(matches!(f.policy.resolve_existing(&esc), Err(AyoError::PermissionDenied(_))));
        assert!(f.policy.resolve_new("~/Documents/../x").is_err());
    }

    #[test]
    fn rejects_relative_empty_nul_and_oversized() {
        let f = fx();
        for bad in ["", "a.txt", "./a.txt", "Documents/a.txt", "~user/x", "/home/\0/x"] {
            assert!(f.policy.resolve_existing(bad).is_err(), "{bad:?}");
        }
        assert!(f.policy.resolve_existing(&format!("/{}", "a".repeat(5000))).is_err());
    }

    #[test]
    fn sibling_directory_with_shared_prefix_is_outside() {
        let f = fx();
        let e = f.policy.resolve_existing(f.home.join("Documents2/x.txt").to_str().unwrap()).unwrap_err();
        assert!(matches!(e, AyoError::PermissionDenied(_)), "{e:?}");
    }

    #[test]
    fn absolute_paths_outside_roots_are_denied() {
        let f = fx();
        for p in ["/etc/passwd", "/", "/root", f.outside.join("secret.txt").to_str().unwrap()] {
            assert!(matches!(f.policy.resolve_existing(p), Err(AyoError::PermissionDenied(_))), "{p}");
        }
    }

    #[test]
    fn symlink_escape_is_blocked() {
        let f = fx();
        symlink(&f.outside, f.home.join("Documents/escape")).unwrap();
        symlink(f.outside.join("secret.txt"), f.home.join("Documents/link.txt")).unwrap();
        assert!(f.policy.resolve_existing(f.home.join("Documents/escape").to_str().unwrap()).is_err());
        assert!(f.policy.resolve_existing(f.home.join("Documents/escape/secret.txt").to_str().unwrap()).is_err());
        assert!(f.policy.resolve_existing(f.home.join("Documents/link.txt").to_str().unwrap()).is_err());
        // creating a new file through the escaping directory symlink is blocked too
        assert!(f.policy.resolve_new(f.home.join("Documents/escape/new.txt").to_str().unwrap()).is_err());
    }

    #[test]
    fn symlink_to_protected_location_inside_root_is_blocked() {
        let f = fx();
        symlink(f.home.join(".ssh"), f.home.join("Documents/innocent")).unwrap();
        assert!(f.policy.resolve_existing(f.home.join("Documents/innocent/id_rsa").to_str().unwrap()).is_err());
    }

    #[test]
    fn protected_paths_denied_even_under_allowed_root() {
        let f = fx();
        assert!(f.policy.resolve_existing(f.home.join("Documents/.ayo-hidden").to_str().unwrap()).is_err());
        assert!(f.policy.resolve_new(f.home.join("Documents/.ayo-hidden/new").to_str().unwrap()).is_err());
        assert!(f.policy.resolve_existing(f.home.join(".ssh/id_rsa").to_str().unwrap()).is_err());
    }

    #[test]
    fn nonexistent_protected_path_does_not_reveal_existence() {
        let f = fx();
        let e = f.policy.resolve_existing(f.home.join(".ssh/nope").to_str().unwrap()).unwrap_err();
        assert!(matches!(e, AyoError::PermissionDenied(_)), "must say 'protected', not 'does not exist': {e:?}");
    }

    #[test]
    fn resolve_new_requires_existing_allowed_parent_and_refuses_final_symlink() {
        let f = fx();
        assert!(f.policy.resolve_new(f.home.join("Documents/new.txt").to_str().unwrap()).is_ok());
        assert!(f.policy.resolve_new(f.home.join("Documents/missing_dir/new.txt").to_str().unwrap()).is_err());
        symlink(f.outside.join("secret.txt"), f.home.join("Documents/final_link")).unwrap();
        let e = f.policy.resolve_new(f.home.join("Documents/final_link").to_str().unwrap()).unwrap_err();
        assert!(matches!(e, AyoError::PermissionDenied(_)));
        assert!(f.policy.resolve_new("/etc/evil").is_err());
    }

    #[test]
    fn default_policy_with_extra_roots_still_protects_secrets() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        for d in ["Documents", ".ssh", "Code", "Downloads"] { fs::create_dir_all(home.join(d)).unwrap(); }
        fs::write(home.join("Code/main.rs"), "x").unwrap();
        fs::write(home.join(".ssh/id_rsa"), "k").unwrap();
        // The user adds ~/Code and (mistakenly) ~/.ssh as extra folders.
        let p = PathPolicy::default_with_extra(&home, &[home.join("Code"), home.join(".ssh")]).unwrap();
        assert!(p.resolve_existing(home.join("Code/main.rs").to_str().unwrap()).is_ok());
        assert!(p.resolve_existing(home.join("Documents").to_str().unwrap()).is_ok());
        assert!(p.resolve_existing(home.join(".ssh/id_rsa").to_str().unwrap()).is_err(), "deny-list wins over extra roots");
        assert!(p.resolve_existing(home.join("Missing").to_str().unwrap()).is_err());
    }

    #[test]
    fn construction_requires_a_real_root() {
        let t = tempfile::tempdir().unwrap();
        assert!(PathPolicy::new(t.path(), &[t.path().join("nope")], &[]).is_err());
    }
}
