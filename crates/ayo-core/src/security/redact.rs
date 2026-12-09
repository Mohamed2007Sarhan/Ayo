//! Secret redaction for logs, error messages, audit entries and crash reports.
use regex::Regex;
use std::sync::OnceLock;

fn patterns() -> &'static [(Regex, &'static str)] {
    static P: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    P.get_or_init(|| {
        vec![
            (Regex::new(r"nvapi-[A-Za-z0-9_\-]{16,}").unwrap(), "nvapi-[REDACTED]"),
            (Regex::new(r"sk-[A-Za-z0-9_\-]{20,}").unwrap(), "sk-[REDACTED]"),
            (Regex::new(r"ya29\.[A-Za-z0-9_\-]{20,}").unwrap(), "ya29.[REDACTED]"),
            (Regex::new(r"1//[A-Za-z0-9_\-]{20,}").unwrap(), "1//[REDACTED]"),
            (Regex::new(r"(?i)bearer\s+[A-Za-z0-9._~+/=\-]{16,}").unwrap(), "Bearer [REDACTED]"),
            (Regex::new(r"(?i)((?:api[_-]?key|token|password|passwd|secret)[\x22']?\s*[:=]\s*[\x22']?)[^\s\x22',}]+").unwrap(), "${1}[REDACTED]"),
            (Regex::new(r"data:image/[a-zA-Z+.\-]+;base64,[A-Za-z0-9+/=]{64,}").unwrap(), "[image data omitted]"),
        ]
    })
}

/// Pattern-based redaction of well-known credential shapes.
pub fn redact_secrets(input: &str) -> String {
    let mut s = input.to_string();
    for (re, rep) in patterns() {
        s = re.replace_all(&s, *rep).into_owned();
    }
    s
}

/// Remove every occurrence of a specific known secret (e.g. the configured API key).
pub fn redact_exact(input: &str, secret: &str) -> String {
    if secret.len() < 8 {
        return input.to_string();
    }
    input.replace(secret, "[REDACTED]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_nvidia_and_generic_keys() {
        let s = redact_secrets("key=nvapi-ABCDEFGHIJKLMNOPQRSTUV and sk-abcdefghijklmnopqrstuvwx");
        assert!(!s.contains("ABCDEFGH") && !s.contains("abcdefghijkl"), "{s}");
    }

    #[test]
    fn redacts_bearer_and_kv_forms() {
        let s = redact_secrets(r#"Authorization: Bearer abcdefghijklmnop12345 {"api_key": "hunter2hunter2"} password=topsecret"#);
        assert!(!s.contains("abcdefghijklmnop12345"));
        assert!(!s.contains("hunter2hunter2"));
        assert!(!s.contains("topsecret"));
    }

    #[test]
    fn omits_inline_image_data() {
        let payload = "A".repeat(500);
        let s = redact_secrets(&format!("x data:image/png;base64,{payload} y"));
        assert!(s.contains("[image data omitted]") && !s.contains("AAAAAAAAAA"));
    }

    #[test]
    fn exact_redaction_ignores_tiny_secrets() {
        assert_eq!(redact_exact("abc my-long-secret-key def", "my-long-secret-key"), "abc [REDACTED] def");
        assert_eq!(redact_exact("a b c", "a"), "a b c");
    }

    #[test]
    fn leaves_normal_text_alone() {
        let t = "The token count was 5 and the key idea is simple.";
        assert_eq!(redact_secrets(t), t);
    }
}
