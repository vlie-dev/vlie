// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_sync_core::SyncEnvironment;
use vlie_sync_core::redact::Redactor;
use vlie_test_mocks::MemoryWorkspaceSource;

#[test]
fn credentials_leave_every_form_they_take() {
    let root = Path::new("/virtual/build");
    let home = root.join("home");
    let mut source = MemoryWorkspaceSource::new(root);
    source.file(
        home.join(".m2/settings.xml"),
        "<settings><servers><server><password>from-settings</password></server></servers>\
         </settings>",
    );
    source.file(
        home.join(".gradle/gradle.properties"),
        "repoPassword = from-gradle\n",
    );
    let environment: SyncEnvironment = [
        ("HOME", home.to_str().unwrap()),
        ("USERPROFILE", home.to_str().unwrap()),
        ("https_proxy", "http://bob:from-proxy@proxy:3128"),
        ("NEXUS_PASS", "from-named"),
        ("MAVEN_OPTS", "-Dhttps.proxyPassword=from-opts"),
    ]
    .into_iter()
    .collect();
    let redactor = Redactor::of_from(&source, &environment, &["NEXUS_PASS".into()], [], root);
    let text = "from-settings from-gradle from-proxy from-named from-opts \
                https://ann:hunter2@repo.example/x -Dsigning.password=pw1 \
                Authorization: Basic YWJj com.acme:token-lib:1.0";
    let redacted = redactor.redact(text);
    for secret in ["from-", "hunter2", "ann:", "pw1", "YWJj"] {
        assert!(!redacted.contains(secret), "{secret}: {redacted}");
    }
    assert!(
        redacted.contains("https://***@repo.example/x"),
        "{redacted}"
    );
    assert!(redacted.contains("com.acme:token-lib:1.0"), "{redacted}");
}

/// REQ-1140: a short password, one that spans lines, and one only a
/// quoted option or a property the sync passes holds.
#[test]
fn short_and_multiline_credentials_leave_too() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    source.file(
        root.join("gradle.properties"),
        "shortPassword=q7\nsigningKey=first-line\\nsecond-line\nwrappedPassword=wrap\\\n  ped\n",
    );
    let environment: SyncEnvironment = [
        ("HOME", root.to_str().unwrap()),
        ("USERPROFILE", root.to_str().unwrap()),
        ("GRADLE_OPTS", "\"-Dhttps.proxyPassword=two words\""),
        ("http_proxy", "bob:p%40ss@proxy:3128"),
        ("REPO_URL", "https://repo.example/private/k3y"),
    ]
    .into_iter()
    .collect();
    let property = ("repoToken".to_owned(), "from-toml".to_owned());
    let redactor = Redactor::of_from(
        &source,
        &environment,
        &["REPO_URL".into()],
        [(&property.0, &property.1)],
        root,
    );
    let redacted = redactor.redact(
        "q7 'q7' sq7x second-line wrapped two words p@ss p%40ss from-toml \
         https://repo.example/private/k3y",
    );
    assert_eq!(
        redacted,
        "*** '***' sq7x *** *** *** *** *** *** https://repo.example/***"
    );
}

#[test]
fn redacts_key_assignments_json_colons_proxy_at_in_path_and_non_secret_property_urls() {
    let root = Path::new("/virtual/build");
    let source = MemoryWorkspaceSource::new(root);
    let environment: SyncEnvironment = [
        ("HOME", root.to_str().unwrap()),
        ("USERPROFILE", root.to_str().unwrap()),
        ("https_proxy", "http://alice:p4ss/w0rd@proxy.local:3128/x@y"),
    ]
    .into_iter()
    .collect();
    let prop = (
        "repoUrl".to_owned(),
        "https://bot:embeddedSecret@artifacts.example/maven".to_owned(),
    );
    let redactor = Redactor::of_from(&source, &environment, &[], [(&prop.0, &prop.1)], root);
    let out = redactor.redact(
        r#"api-key=secretA "signingKey": "secretB" {"key": "PATH", "value": "/usr/bin"} com.acme:token-lib:1.0 Proxy-Authorization: Bearer tok123 p4ss/w0rd embeddedSecret"#,
    );
    assert!(!out.contains("secretA"), "{out}");
    assert!(!out.contains("secretB"), "{out}");
    assert!(!out.contains("tok123"), "{out}");
    assert!(!out.contains("p4ss/w0rd"), "{out}");
    assert!(!out.contains("embeddedSecret"), "{out}");
    assert!(
        out.contains(r#"{"key": "PATH""#),
        "aquery JSON key must not be redacted: {out}"
    );
    assert!(
        out.contains("com.acme:token-lib:1.0"),
        "Maven coordinate must stay intact: {out}"
    );
}

#[test]
fn settings_redaction_combines_xml_text_and_escaped_utf16_credentials() {
    let root = Path::new("/virtual/build");
    let home = Path::new("/virtual/home");
    let mut source = MemoryWorkspaceSource::new(root);
    source.file(home.join(".m2/settings.xml"), "<settings><servers><server><password>maven<!-- -->credential</password><configuration><httpHeaders><property><name>Author<!-- -->ization</name><value>Bearer split<!-- -->token</value></property></httpHeaders></configuration></server></servers></settings>");
    source.file(root.join("gradle.properties"), "repoPassword=prefix\\uD83D\\uDE00suffix\rrepoUrl=https://public.example/path@trailing.example:8080/");
    source.file(
        home.join(".netrc"),
        "machine private.example login user password netrc-secret",
    );
    let environment: SyncEnvironment = [("HOME", home), ("USERPROFILE", home)]
        .into_iter()
        .collect();
    let redactor = Redactor::of_from(&source, &environment, &[], [], root);
    assert_eq!(redactor.redact("mavencredential splittoken prefix😀suffix netrc-secret https://public.example/path@trailing.example:8080/"),
        "*** *** *** *** https://public.example/path@trailing.example:8080/");
}
