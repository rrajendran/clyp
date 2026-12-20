//! Sensitive-content detection.
//!
//! Pure, dependency-free heuristics that decide whether copied text looks like
//! a secret (API key, token, private key, card number, password assignment).
//! The same rules are mirrored in the iOS (`Sensitive.swift`) and Android
//! (`Sensitive.kt`) apps so all platforms agree.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    PrivateKey,
    ApiKey,
    Token,
    CardNumber,
    Password,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::PrivateKey => "private key",
            Kind::ApiKey => "API key",
            Kind::Token => "access token",
            Kind::CardNumber => "card number",
            Kind::Password => "password",
        }
    }
}

/// Returns what kind of secret `text` looks like, if any.
pub fn detect(text: &str) -> Option<Kind> {
    let t = text.trim();
    if t.is_empty() || t.len() > 20_000 {
        return None;
    }
    if t.contains("-----BEGIN") && t.contains("PRIVATE KEY") {
        return Some(Kind::PrivateKey);
    }
    if let Some(k) = detect_assignment(t) {
        return Some(k);
    }
    for word in t.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '(' | ')' | '<' | '>' | '=' | ':')) {
        if let Some(k) = detect_token(word) {
            return Some(k);
        }
    }
    if is_card_number(t) {
        return Some(Kind::CardNumber);
    }
    None
}

fn alnum_like(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// Well-known credential formats, matched on a single word.
fn detect_token(w: &str) -> Option<Kind> {
    let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.');
    let len = w.len();
    let after = |p: &str| w.strip_prefix(p).filter(|r| alnum_like(r));
    // AWS access key id.
    if len == 20 && (w.starts_with("AKIA") || w.starts_with("ASIA")) && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return Some(Kind::ApiKey);
    }
    // GitHub tokens.
    for p in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
        if after(p).map_or(false, |r| r.len() >= 30) {
            return Some(Kind::Token);
        }
    }
    if after("github_pat_").map_or(false, |r| r.len() >= 30) {
        return Some(Kind::Token);
    }
    // Slack.
    if (w.starts_with("xoxb-") || w.starts_with("xoxp-") || w.starts_with("xoxa-") || w.starts_with("xoxs-")) && len >= 20 {
        return Some(Kind::Token);
    }
    // Stripe / OpenAI / Anthropic style secret keys.
    for p in ["sk_live_", "rk_live_", "sk-ant-", "sk-proj-"] {
        if after(p).map_or(false, |r| r.len() >= 16) {
            return Some(Kind::ApiKey);
        }
    }
    if w.starts_with("sk-") && len >= 32 && alnum_like(&w[3..]) {
        return Some(Kind::ApiKey);
    }
    // Google API key.
    if len == 39 && after("AIza").is_some() {
        return Some(Kind::ApiKey);
    }
    // JSON Web Token: three base64url parts, header starts with eyJ.
    if w.starts_with("eyJ") {
        let parts: Vec<&str> = w.split('.').collect();
        if parts.len() == 3 && parts.iter().all(|p| p.len() >= 8 && alnum_like(p)) {
            return Some(Kind::Token);
        }
    }
    None
}

/// `password=...`, `api_key: ...`, `Authorization: Bearer ...` and similar.
fn detect_assignment(t: &str) -> Option<Kind> {
    let lower = t.to_ascii_lowercase();
    if let Some(i) = lower.find("bearer ") {
        let rest = t[i + 7..].split_whitespace().next().unwrap_or("");
        if rest.len() >= 20 && rest.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+' | '/')) {
            return Some(Kind::Token);
        }
    }
    for line in lower.lines().take(50) {
        let Some(pos) = line.find(|c| c == '=' || c == ':') else { continue };
        let key = line[..pos].trim().trim_matches(|c: char| c == '"' || c == '\'' || c == '-' || c == ' ');
        let value = line[pos + 1..].trim().trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c == ';');
        if value.len() < 6 || value.contains(' ') && value.len() < 12 {
            continue;
        }
        let key_norm: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let is = |names: &[&str]| names.iter().any(|n| key_norm.ends_with(n));
        if is(&["password", "passwd", "pwd", "passphrase"]) {
            return Some(Kind::Password);
        }
        if is(&["apikey", "secretkey", "accesskey", "privatekey", "clientsecret"]) {
            return Some(Kind::ApiKey);
        }
        if is(&["token", "accesstoken", "authtoken", "secret"]) {
            return Some(Kind::Token);
        }
    }
    None
}

/// 13-19 digits (spaces / dashes allowed) that pass the Luhn check.
fn is_card_number(t: &str) -> bool {
    if t.len() > 30 {
        return false;
    }
    if !t.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-') {
        return false;
    }
    let digits: Vec<u32> = t.chars().filter_map(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    if digits.iter().all(|d| *d == digits[0]) {
        return false;
    }
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| if i % 2 == 1 { let x = d * 2; if x > 9 { x - 9 } else { x } } else { *d })
        .sum();
    sum % 10 == 0
}

/// Placeholder shown in lists instead of the secret itself.
pub fn masked_preview(kind: Kind, expires_minutes: Option<u32>) -> String {
    match expires_minutes {
        Some(m) => format!("•••••• Sensitive {} (auto-removes in {m} min)", kind.label()),
        None => format!("•••••• Sensitive {}", kind.label()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_credentials() {
        assert_eq!(detect("AKIAIOSFODNN7EXAMPLE"), Some(Kind::ApiKey));
        assert_eq!(detect("token ghp_abcdefghijklmnopqrstuvwxyz0123456789"), Some(Kind::Token));
        assert_eq!(detect("sk_live_abcdefghijklmnop1234"), Some(Kind::ApiKey));
        assert_eq!(detect("-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----"), Some(Kind::PrivateKey));
        assert_eq!(detect("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"), Some(Kind::Token));
        assert_eq!(detect("Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456"), Some(Kind::Token));
    }

    #[test]
    fn detects_assignments() {
        assert_eq!(detect("DB_PASSWORD=hunter2hunter2"), Some(Kind::Password));
        assert_eq!(detect("\"api_key\": \"abcd1234efgh\""), Some(Kind::ApiKey));
        assert_eq!(detect("password: correcthorsebattery"), Some(Kind::Password));
    }

    #[test]
    fn detects_card_numbers_with_luhn() {
        assert_eq!(detect("4111 1111 1111 1111"), Some(Kind::CardNumber));
        assert_eq!(detect("4111-1111-1111-1111"), Some(Kind::CardNumber));
        assert_eq!(detect("4111 1111 1111 1112"), None); // fails Luhn
        assert_eq!(detect("1111 1111 1111 1111"), None); // repeated digit
    }

    #[test]
    fn ignores_ordinary_text() {
        assert_eq!(detect("Meeting at 3pm, bring the report"), None);
        assert_eq!(detect("https://example.com/page?id=12345"), None);
        assert_eq!(detect("The password policy requires 12 characters"), None);
        assert_eq!(detect("1234567890"), None);
        assert_eq!(detect(""), None);
    }
}
