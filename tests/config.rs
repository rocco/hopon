mod common;

use std::{collections::HashMap, path::Path};

use hopon::{config::Config, routes::client_ip, templates::Templates};

#[test]
fn env_file_paths_are_relative_to_the_file_and_environment_overrides_values() {
    let file = tempfile::tempdir().unwrap();
    let env_path = file.path().join("instance.env");
    let values = dotenvy::from_path_iter(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/.env.example"
    )))
    .unwrap()
    .collect::<Result<HashMap<_, _>, _>>()
    .unwrap();
    let config = Config::from_values(
        &env_path,
        values,
        HashMap::from([("SITE_NAME".into(), "Override".into())]),
    )
    .unwrap();
    assert_eq!(config.site_name, "Override");
    assert_eq!(
        config.template_html,
        file.path().join("./templates/confirmation.html")
    );
    assert_eq!(config.page_template_dir, file.path().join("./templates"));
    assert_eq!(
        config.database_path,
        file.path().join("./data/hopon.sqlite")
    );
}

#[test]
fn consent_version_is_explicit_for_each_instance() {
    let example = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.env.example"));
    let mut values = dotenvy::from_path_iter(example)
        .unwrap()
        .collect::<Result<HashMap<_, _>, _>>()
        .unwrap();
    values.remove("CONSENT_VERSION");
    for overrides in [
        HashMap::new(),
        HashMap::from([("CONSENT_VERSION".into(), "  ".into())]),
    ] {
        let result = Config::from_values(example, values.clone(), overrides);
        assert!(
            result
                .err()
                .unwrap()
                .to_string()
                .contains("CONSENT_VERSION")
        );
    }
}

#[test]
fn confirmation_subject_is_required_and_must_be_a_single_line() {
    let example = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.env.example"));
    let mut values = dotenvy::from_path_iter(example)
        .unwrap()
        .collect::<Result<HashMap<_, _>, _>>()
        .unwrap();
    values.remove("CONFIRMATION_SUBJECT");
    for subject in [None, Some(""), Some("  "), Some("a\nb"), Some("a\rb")] {
        if let Some(value) = subject {
            values.insert("CONFIRMATION_SUBJECT".into(), value.into());
        }
        let result = Config::from_values(example, values.clone(), HashMap::new());
        assert!(
            result
                .err()
                .unwrap()
                .to_string()
                .contains("CONFIRMATION_SUBJECT")
        );
    }
    values.insert("CONFIRMATION_SUBJECT".into(), "custom-subject".into());
    let config = Config::from_values(example, values, HashMap::new()).unwrap();
    assert_eq!(config.confirmation_subject, "custom-subject");
}

#[test]
fn templates_escape_html_and_fail_early_on_missing_variables_or_links() {
    let mut config = common::config();
    config.site_name = "<script>alert(1)</script>".into();
    let templates = Templates::load(&config).unwrap();
    let rendered = templates
        .render(&config, "https://example.com/confirm?token=abc")
        .unwrap();
    assert!(rendered.html.contains("&lt;script&gt;"));
    assert!(!rendered.html.contains("<script>"));
    assert!(rendered.text.contains("<script>"));
    let dir = tempfile::tempdir().unwrap();
    config.template_html = dir.path().join("custom.html");
    std::fs::write(
        &config.template_html,
        "{{ unknown_variable }} {{ confirmation_url }}",
    )
    .unwrap();
    assert!(Templates::load(&config).is_err());
    std::fs::write(&config.template_html, "This template forgets its link.").unwrap();
    assert!(Templates::load(&config).is_err());
    std::fs::write(
        &config.template_html,
        "Custom branding: {{ site_name }} {{ confirmation_url }}",
    )
    .unwrap();
    assert!(Templates::load(&config).is_ok());
}

#[test]
fn page_templates_fail_startup_on_missing_files_invalid_branches_or_missing_form_tokens() {
    let mut config = common::config();
    let directory = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(&config.page_template_dir).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), directory.path().join(entry.file_name())).unwrap();
    }
    config.page_template_dir = directory.path().to_owned();
    assert!(Templates::load(&config).is_ok());

    let result = directory.path().join("confirmed.html");
    let original = std::fs::read_to_string(&result).unwrap();
    std::fs::write(
        &result,
        original.replace(
            "Your subscription is already active.",
            "{{ misspelled_variable }}",
        ),
    )
    .unwrap();
    assert!(Templates::load(&config).is_err());
    std::fs::write(&result, original).unwrap();

    let form = directory.path().join("unsubscribe.html");
    let original = std::fs::read_to_string(&form).unwrap();
    std::fs::write(&form, original.replace("{{ token }}", "")).unwrap();
    assert!(Templates::load(&config).is_err());
    std::fs::write(&form, original).unwrap();

    std::fs::remove_file(directory.path().join("page.html")).unwrap();
    let error = Templates::load(&config).err().unwrap();
    assert!(error.to_string().contains("PAGE_TEMPLATE_DIR"));
}

#[test]
fn production_rejects_insecure_urls_test_keys_and_plaintext_smtp() {
    let example = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.env.example"));
    let mut values = dotenvy::from_path_iter(example)
        .unwrap()
        .collect::<Result<HashMap<_, _>, _>>()
        .unwrap();
    values.insert("APP_ENV".into(), "production".into());
    assert!(Config::from_values(example, values.clone(), HashMap::new()).is_err());
    for (key, value) in [
        ("PUBLIC_BASE_URL", "https://newsletter.example.com"),
        ("WEBSITE_URL", "https://example.com"),
        ("ALLOWED_ORIGINS", "https://example.com"),
        ("SMTP_SECURITY", "starttls"),
    ] {
        values.insert(key.into(), value.into());
    }
    assert!(Config::from_values(example, values.clone(), HashMap::new()).is_err());
    values.insert("TURNSTILE_SECRET_KEY".into(), "real-secret".into());
    values.insert("TURNSTILE_SITE_KEY".into(), "real-secret".into());
    assert!(Config::from_values(example, values.clone(), HashMap::new()).is_err());
    values.insert("TURNSTILE_SITE_KEY".into(), "real-public-key".into());
    assert!(Config::from_values(example, values.clone(), HashMap::new()).is_ok());
    values.insert(
        "TURNSTILE_VERIFY_URL".into(),
        "http://127.0.0.1:9999".into(),
    );
    assert!(Config::from_values(example, values, HashMap::new()).is_err());
}

#[test]
fn proxy_headers_are_only_accepted_from_explicitly_trusted_peers() {
    let mut config = common::config();
    let mut headers = axum::http::HeaderMap::new();
    headers.insert("x-forwarded-for", "203.0.113.5".parse().unwrap());
    let peer = "127.0.0.1".parse().unwrap();
    assert_eq!(client_ip(&config, &headers, peer), peer);
    config.trusted_proxy_ips.push(peer);
    assert_eq!(
        client_ip(&config, &headers, peer).to_string(),
        "203.0.113.5"
    );
    headers.insert(
        "x-forwarded-for",
        "203.0.113.5, 203.0.113.6".parse().unwrap(),
    );
    assert_eq!(client_ip(&config, &headers, peer), peer);
}

#[test]
fn malformed_environment_errors_do_not_disclose_secret_values() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("instance.env");
    std::fs::write(&path, "SMTP_PASSWORD=\"do-not-log-this-secret").unwrap();
    let error = Config::load(&path)
        .err()
        .expect("Malformed quoting must fail");
    assert!(!format!("{error:#}").contains("do-not-log-this-secret"));
    assert!(error.to_string().contains("Invalid environment file"));
}
