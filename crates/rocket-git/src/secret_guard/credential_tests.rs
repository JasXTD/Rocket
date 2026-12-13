use super::super::{Policy, scan_with_policy};
use super::{SecretKind, encoded, scan, scan_message};

const VALUE: &str = "Ab3xW9s5NyqR6F7XrTj0Z2upLtK4ehC8";

fn expect(source: &str, kind: SecretKind, line: usize) {
    for encoding in 0..4 {
        let bytes = encoded(source, encoding);
        assert_eq!(scan(&bytes), Some((kind, line)));
        assert_eq!(scan_message(&bytes), Some((kind, line)));
    }
}

#[test]
fn structured_credentials_keep_their_value_line_and_padding() {
    for (source, line) in [
        (format!("{{\"password\":\n  \"{VALUE}\"}}"), 2),
        (format!("{{\"password\"\r\n :\r\n \t\r\n\"{VALUE}\"}}"), 4),
        (format!("api_key: {VALUE}123="), 1),
        (format!("api_key: {VALUE}12== # configuration"), 1),
        (format!("password:\n  '{VALUE}'"), 2),
        (format!("ACCESS_TOKEN={VALUE}.{VALUE}.{VALUE}"), 1),
    ] {
        expect(&source, SecretKind::Credential, line);
    }
}

#[test]
fn database_passwords_and_http_credentials_need_no_generic_field_name() {
    let basic = ["dGVzdDpBYjN4VzlzNU55cVI2", "RjdYclRqMFoydXBMdEs0ZWhDOA=="].concat();
    let extended = [
        "OmV4YW1wbGUtdG9rZW4tRE8tTk9ULVVTRS1B",
        "YjN4VzlzNU55cVI2RjdYclRqMFoydXBMdEs0ZWhDOA==",
    ]
    .concat();
    for source in [
        format!("DATABASE_URL=postgresql://user:{VALUE}@db.invalid/app"),
        format!("connect('postgres://user:{VALUE}%2B@db.invalid:5432/app')"),
        format!("POSTGRES_PASSWORD=\"{VALUE}\""),
        format!("PGPASSWORD={VALUE}"),
        format!("Authorization: Bearer {VALUE}"),
        format!(
            "Authorization: Bearer {}-{VALUE}",
            "example-token-do-not-use"
        ),
        format!("Proxy-Authorization: Basic {extended}"),
        format!(
            "Authorization: Basic {}",
            "dXNlcjpleGFtcGxlLXRva2VuLURPLU5PVC1VU0U="
        ),
        format!("Authorization: Basic {}", "dTpw"),
        format!("curl -H 'authorization: BEARER {VALUE}'"),
        format!("{{\"Authorization\": \"Bearer {VALUE}\"}}"),
        format!("Authorization: Basic {basic}"),
        format!("{{\"authorization\":\n \"Basic {basic}\"}}"),
    ] {
        expect(&source, SecretKind::Credential, source.lines().count());
    }
}

#[test]
fn payment_secrets_and_provider_named_fallbacks_follow_their_guards() {
    let general = Policy {
        secrets: true,
        ai_keys: false,
    };
    let ai = Policy {
        secrets: false,
        ai_keys: true,
    };
    let check = |text: &str, policy| {
        scan_with_policy(text.as_bytes(), false, policy, &mut || Ok(())).unwrap()
    };
    for prefix in ["sk_live_", "rk_live_", "sk_test_", "rk_test_"] {
        let source = format!("// {prefix}{VALUE}");
        expect(&source, SecretKind::Credential, 1);
        assert_eq!(check(&source, general), Some((SecretKind::Credential, 1)));
        assert_eq!(check(&source, ai), None);
    }
    for source in [
        format!("GEMINI_API_KEY=\"{VALUE}\""),
        format!("GOOGLE_API_KEY=AQ.{VALUE}"),
        format!("x-goog-api-key: AQ.{VALUE}"),
        format!("OPENAI_API_KEY=sk-future-{VALUE}"),
        format!("{{\"ANTHROPIC_API_KEY\":\n \"{VALUE}\"}}"),
    ] {
        let line = source.lines().count();
        expect(&source, SecretKind::AiApiKey, line);
        assert_eq!(check(&source, ai), Some((SecretKind::AiApiKey, line)));
        assert_eq!(check(&source, general), None);
    }
}

#[test]
fn controls_do_not_turn_public_values_and_references_into_secrets() {
    let identifier = "currentProductionApiKey2026";
    for source in [
        "postgresql://db.invalid/app".to_owned(),
        "postgres://user:@db.invalid".into(),
        "postgresql://user:${DB_PASSWORD}@db.invalid/db".into(),
        "postgresql://user:example-password@db.invalid/db".into(),
        "Authorization: Bearer ${ACCESS_TOKEN}".into(),
        "Authorization: Basic <credentials>".into(),
        "Authorization: Bearer example-token-do-not-use".into(),
        "Authorization: Bearer local-integration-fixture".into(),
        "Authorization: Basic OmV4YW1wbGUtdG9rZW4tRE8tTk9ULVVTRQ==".into(),
        "GEMINI_API_KEY=process.env.GEMINI_API_KEY".into(),
        "OPENAI_API_KEY=\"${OPENAI_API_KEY}\"".into(),
        "GOOGLE_API_KEY=YOUR_GOOGLE_API_KEY".into(),
        "const OPENAI_API_KEY = settings.productionApiKey2026;".into(),
        format!("const OPENAI_API_KEY = {identifier};"),
        format!("let GEMINI_API_KEY: String = {identifier};"),
        "Authorization: Basic dGVzdDo=".into(), // Empty password
        "Authorization: Basic YWJjZGVmZ2hpamtsbW5vcA==".into(), // No separator
        "access_token=ctx.session.accessToken".into(),
        format!("{{\"password\": null,\n \"name\": \"{VALUE}\"}}"),
        format!("password:\n  name: \"{VALUE}\""),
        format!("password: str = load(\"{VALUE}\")"),
        format!("pk_live_{VALUE}"),
        format!("sk_test_{}", "x".repeat(32)),
    ] {
        assert_eq!(scan(source.as_bytes()), None);
        assert_eq!(scan_message(source.as_bytes()), None);
    }
}

#[test]
fn github_redaction_only_applies_to_a_complete_mask() {
    for marker in ["ghp_", "github_pat_", "ghs_"] {
        for filler in ["X", "x"] {
            let masked = format!("{marker}{}", filler.repeat(36));
            assert_eq!(scan(masked.as_bytes()), None);
            expect(&format!("{masked}7"), SecretKind::GithubToken, 1);
            expect(
                &format!("{masked}\n{marker}{VALUE}"),
                SecretKind::GithubToken,
                2,
            );
        }
    }
}
