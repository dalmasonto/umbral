//! Request-building + dry-run adapter tests for the SentinMail example.
//! No network: body builders are pure fns; adapters run in dry-run mode
//! against a fake key and must succeed without sending.

use sentinmail_example::*;
use umbral_auth::mailer::{AuthMailer, MailKind, OutgoingMail};
use umbral_email::{EmailBackend, EmailMessage};

fn client() -> SentinMailClient {
    SentinMailClient::new("fm_test_key", "smtp-uuid-123")
        .with_base_url("https://api.sentinmail.app")
        .with_dry_run(true)
}

#[test]
fn custom_body_shape_matches_docs() {
    let c = client();
    let receivers = vec![
        Receiver::new("john@example.com")
            .var("first_name", "John")
            .var("order_id", "12345")
            .cc(vec!["manager@example.com".into()]),
    ];
    let body = build_custom_body(
        &c,
        "Order Confirmation",
        "Order #[[order_id]] confirmed, [[first_name]]!",
        "<h1>Thanks, [[first_name]]!</h1>",
        &receivers,
        true,
    );
    assert_eq!(body["name"], "Order Confirmation");
    assert_eq!(body["smtp_config_id"], "smtp-uuid-123");
    assert_eq!(body["subject"], "Order #[[order_id]] confirmed, [[first_name]]!");
    assert_eq!(body["is_transactional"], true);
    let r0 = &body["receivers"][0];
    assert_eq!(r0["email"], "john@example.com");
    assert_eq!(r0["first_name"], "John");
    assert_eq!(r0["order_id"], "12345");
    assert_eq!(r0["cc"][0], "manager@example.com");
}

#[test]
fn to_receivers_and_to_list_bodies() {
    let c = client();
    let receivers = vec![Receiver::new("a@b.c").var("plan", "Pro")];

    let body = build_to_receivers_body(&c, "Renewal Reminder", "tmpl-1", &receivers, None, false);
    assert_eq!(body["template_id"], "tmpl-1");
    assert_eq!(body["receivers"][0]["plan"], "Pro");
    assert!(body.get("scheduled_for").is_none(), "unscheduled omits the field");

    let scheduled =
        build_to_receivers_body(&c, "Later", "tmpl-1", &receivers, Some("2026-11-29T08:00:00Z"), false);
    assert_eq!(scheduled["scheduled_for"], "2026-11-29T08:00:00Z");

    let list = build_to_list_body(&c, "March Newsletter", "tmpl-1", "list-1", None, false);
    assert_eq!(list["list_id"], "list-1");
    assert_eq!(list["smtp_config_id"], "smtp-uuid-123");
}

#[test]
fn message_to_custom_body_falls_back_and_rejects_empty() {
    let c = client();
    let msg = EmailMessage::new("Hi", vec!["a@b.c".into()]).text_body("plain text");
    let body = message_to_custom_body(&c, &msg).expect("body");
    assert!(body["body"].as_str().unwrap().contains("plain text"), "text fallback: {body}");
    assert_eq!(body["is_transactional"], true, "adapter defaults transactional");

    let empty = EmailMessage::new("Hi", vec![]);
    assert!(message_to_custom_body(&c, &empty).is_err(), "no recipients is an error");
}

#[test]
fn auth_body_carries_kind_variables() {
    let c = client();
    let mail = OutgoingMail {
        to: "user@example.com".into(),
        username: "jane".into(),
        kind: MailKind::EmailVerification { code: "482017".into() },
        subject: "Verify your email".into(),
        html: "<p>code</p>".into(),
        text: "code".into(),
    };
    let body = auth_to_receivers_body(&c, "tmpl-verify", &mail).expect("auth body");
    assert_eq!(body["template_id"], "tmpl-verify");
    assert_eq!(body["is_transactional"], true);
    let r0 = &body["receivers"][0];
    assert_eq!(r0["email"], "user@example.com");
    assert_eq!(r0["code"], "482017");
    assert_eq!(r0["verification_code"], "482017");
    assert_eq!(r0["first_name"], "jane");

    let reset = OutgoingMail {
        kind: MailKind::PasswordReset { reset_url: "https://app/reset?token=t".into() },
        ..mail.clone()
    };
    let body = auth_to_receivers_body(&c, "tmpl-reset", &reset).expect("reset body");
    assert_eq!(body["receivers"][0]["reset_url"], "https://app/reset?token=t");
    assert_eq!(body["name"], "Reset your password");
}

#[test]
fn receiver_flattens_variables_and_omits_empty_cc_bcc() {
    let r = Receiver::new("a@b.c").var("coupon_code", "SAVE20");
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["email"], "a@b.c");
    assert_eq!(v["coupon_code"], "SAVE20");
    assert!(v.get("cc").is_none() && v.get("bcc").is_none(), "empty cc/bcc omitted: {v}");
}

#[tokio::test]
async fn adapters_succeed_in_dry_run_without_network() {
    // EmailBackend adapter (custom endpoint).
    let backend = SentinMailBackend::new(client());
    let msg = EmailMessage::new("Welcome", vec!["a@b.c".into()])
        .text_body("hello")
        .html_body("<p>hello</p>");
    backend.deliver(&msg).await.expect("dry-run backend deliver");

    // AuthMailer: template path + custom fallback.
    let mailer = SentinMailAuthMailer::new(client()).with_templates("tmpl-v", "tmpl-r");
    mailer
        .send(OutgoingMail {
            to: "u@e.c".into(),
            username: "u".into(),
            kind: MailKind::EmailVerification { code: "123456".into() },
            subject: "Verify".into(),
            html: "<p>123456</p>".into(),
            text: "123456".into(),
        })
        .await
        .expect("dry-run auth template send");

    let fallback = SentinMailAuthMailer::new(client());
    fallback
        .send(OutgoingMail {
            to: "u@e.c".into(),
            username: "u".into(),
            kind: MailKind::PasswordReset { reset_url: "https://app/r?token=t".into() },
            subject: "Reset".into(),
            html: "<p>r</p>".into(),
            text: "r".into(),
        })
        .await
        .expect("dry-run auth custom fallback");

    // Client itself is also an AuthMailer (custom fallback).
    client()
        .send(OutgoingMail {
            to: "u@e.c".into(),
            username: "u".into(),
            kind: MailKind::EmailVerification { code: "999999".into() },
            subject: "V".into(),
            html: String::new(),
            text: "999999".into(),
        })
        .await
        .expect("client-as-mailer dry-run");
}

#[tokio::test]
async fn client_methods_run_in_dry_run() {
    let c = client();
    // Sends + campaigns + subscribers + lists + templates + smtp +
    // webhooks + suppressions + segments + media + sent/events + public.
    let _ = c
        .send_custom("N", "S", "<p>b</p>", vec![Receiver::new("a@b.c")], true)
        .await
        .expect("dry-run send_custom");
    let _ = c.get_campaign("x").await;
    let _ = c.list_subscribers(None, None).await;
    let _ = c.create_list(&SubscriberList { id: None, name: "L".into(), description: None }).await;
    let _ = c
        .create_template(&Template {
            id: None,
            name: "T".into(),
            subject: Some("S".into()),
            body: Some("<p>b</p>".into()),
            template_mode: Some("basic".into()),
            template_type: Some("transactional".into()),
            created_at: None,
        })
        .await;
    let _ = c
        .create_smtp_config(&SmtpConfig {
            id: None,
            name: "Prod".into(),
            host: "smtp.example.com".into(),
            port: 587,
            username: "u".into(),
            password: Some("secret".into()),
            use_tls: true,
            sender_name: Some("App".into()),
            sender_email: "noreply@acme.test".into(),
        })
        .await;
    let _ = c.suppress("bad@x.y", "hard bounce").await;
    let _ = c
        .create_webhook(&WebhookEndpoint {
            id: None,
            url: "https://app/webhooks/sentinmail".into(),
            events: vec!["bounced".into(), "unsubscribed".into()],
        })
        .await;
    let _ = c.public_subscribe("company-1", "v@e.c", Some("Jane"), None).await;
    assert!(c.is_dry_run());
    assert_eq!(c.subscribe_page_url("company-1"), "https://sentinmail.app/subscribe/company-1");
}

#[test]
fn smtp_config_debug_never_prints_password() {
    let cfg = SmtpConfig {
        id: None,
        name: "P".into(),
        host: "h".into(),
        port: 587,
        username: "u".into(),
        password: Some("supersecret".into()),
        use_tls: true,
        sender_name: None,
        sender_email: "n@a.b".into(),
    };
    let dbg = format!("{cfg:?}");
    assert!(!dbg.contains("supersecret"), "password must not leak: {dbg}");
    assert!(dbg.contains("***"));
}
