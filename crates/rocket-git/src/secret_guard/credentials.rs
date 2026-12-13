//! Context-specific literals. A URL, header or dotted expression alone is not a secret.
use super::{
    CREDENTIAL_ENTROPY_THRESHOLD, ai_keys, ascii_entropy, credential_like, identifier_words,
    placeholder, word_label_identifier,
};

fn token_byte(b: &u8) -> bool {
    b.is_ascii_alphanumeric() || b"-._~+/=".contains(b)
}

fn opaque(value: &[u8]) -> bool {
    value.len() >= 16
        && value.iter().all(token_byte)
        && value.iter().any(u8::is_ascii_alphabetic)
        && !placeholder(value, false)
        && ascii_entropy(value.iter().copied()) >= CREDENTIAL_ENTROPY_THRESHOLD
}

pub(super) fn provider_value(value: &[u8]) -> bool {
    // A dotted source expression isn't a key. Google authorization keys may
    // have a dotted prefix. Do not assume a fixed provider payload length.
    (!value.contains(&b'.') || value.starts_with(b"AQ."))
        && opaque(value)
        && (value.iter().any(u8::is_ascii_digit)
            || value.len() >= 24
                && value.iter().any(u8::is_ascii_lowercase)
                && value.iter().any(u8::is_ascii_uppercase))
}

pub(super) fn dotted_token(value: &[u8]) -> bool {
    let mut parts = value.split(|b| *b == b'.');
    let (Some(header), Some(body), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    header.len() >= 8
        && !body.is_empty()
        && signature.len() >= 16
        && (header.starts_with(b"eyJ") || opaque(header))
        && opaque(signature)
        && body.iter().all(token_byte)
}

pub(super) fn postgres_password(right: &[u8]) -> bool {
    let Some(authority) = right.strip_prefix(b"//") else {
        return false;
    };
    let Some(end) = authority
        .iter()
        .position(|b| b"@/?#".contains(b) || b.is_ascii_whitespace())
    else {
        return false;
    };
    if authority[end] != b'@' {
        return false;
    }
    let Some(colon) = authority[..end].iter().position(|b| *b == b':') else {
        return false;
    };
    let password = &authority[colon + 1..end];
    !placeholder(password, false) && credential_like(password, true)
}

// Require a complete, descriptive placeholder. A marker somewhere in an
// opaque token, a mixed-case payload or a numerical suffix is insufficient.
fn header_label(value: &[u8]) -> bool {
    let mut words = value.split(|b| matches!(b, b'-' | b'_'));
    words.clone().all(|word| (2..=12).contains(&word.len()))
        && words.any(|word| {
            matches!(
                word,
                b"fixture" | b"dummy" | b"example" | b"placeholder" | b"redacted"
            )
        })
        && (identifier_words(value, b"-_", false, 3) || word_label_identifier(value))
}

pub(super) fn authorization(right: &[u8]) -> bool {
    let Some(at) = right.iter().position(u8::is_ascii_whitespace) else {
        return false;
    };
    let scheme = &right[..at];
    let rest = right[at..].trim_ascii_start();
    let length = rest.iter().take_while(|b| token_byte(b)).count();
    let value = &rest[..length];
    if scheme.eq_ignore_ascii_case(b"bearer") {
        return opaque(value) && !header_label(value);
    }
    if !scheme.eq_ignore_ascii_case(b"basic")
        || ai_keys::complete_base64(value, value.len()) != Some(value)
    {
        return false;
    }
    let decoded = ai_keys::decode(value);
    decoded.iter().position(|b| *b == b':').is_some_and(|at| {
        let password = &decoded[at + 1..];
        !password.is_empty()
            && !placeholder(password, true)
            && !(at == 0 && header_label(password))
            && !decoded.iter().any(u8::is_ascii_control)
    })
}
