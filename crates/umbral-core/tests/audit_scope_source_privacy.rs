//! Integration tests for gaps8 #18 (audit scope), #19 (per-field skip/redact
//! + GDPR erasure helper), and #20 (audit source).

use serde::{Deserialize, Serialize};
use umbral::db::{RouteContext, TenantKey, route_context_scope};
use umbral::orm::audit::{
    AUDIT_TABLE, ERASED_CHANGES_JSON, erase_record_values, set_audit_scope_session_var,
    with_audit_scope, with_audit_source,
};
use umbral::prelude::*;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "audit_member", audited(scope = "club_id"))]
struct ScopedMember {
    pub id: i64,
    pub club_id: i64,
    pub display_name: String,
    #[umbral(audit = "redact")]
    pub national_id: String,
    #[umbral(audit = "skip")]
    pub ephemeral_token: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "audit_note", audited)]
struct ContextualNote {
    pub id: i64,
    pub body: String,
}

#[tokio::test]
async fn audit_scope_source_skip_redact_and_erasure() {
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let pool = umbral::db::connect(&url).await.unwrap();
    let mut settings = Settings::from_env().unwrap();
    settings.database_url = url.clone();
    let _app = App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<ScopedMember>()
        .model::<ContextualNote>()
        .build()
        .unwrap();
    umbral::migrate::create_tables_for_tests().await.unwrap();

    // 1. Model-scoped audit (`#[umbral(audited(scope = "club_id"))]`) +
    //    `with_audit_source("api")` + `audit = "skip"` + `audit = "redact"`.
    let mut member = with_audit_source("api", async {
        ScopedMember::objects()
            .save(ScopedMember {
                id: 0,
                club_id: 77,
                display_name: "Amina".into(),
                national_id: "SECRET-NID-123".into(),
                ephemeral_token: "SKIP-TOK-AAA".into(),
            })
            .await
            .unwrap()
    })
    .await;

    type AuditRow = (String, String, Option<String>, Option<String>, String);
    let rows: Vec<AuditRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT action, row_pk, scope, source, changes FROM {AUDIT_TABLE} \
             WHERE table_name = 'audit_member' ORDER BY id ASC"
    )))
    .fetch_all(&umbral::db::pool())
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "create");
    assert_eq!(rows[0].2.as_deref(), Some("77"));
    assert_eq!(rows[0].3.as_deref(), Some("api"));
    let changes: serde_json::Value = serde_json::from_str(&rows[0].4).unwrap();
    assert_eq!(changes["display_name"]["to"], "Amina");
    assert_eq!(
        changes["national_id"], "changed",
        "redacted field must record \"changed\" without leaking values"
    );
    assert!(
        !rows[0].4.contains("SECRET-NID-123"),
        "redacted value must never appear in audit changes"
    );
    assert!(
        changes.get("ephemeral_token").is_none() && !rows[0].4.contains("SKIP-TOK-AAA"),
        "skipped field must be completely omitted from audit changes"
    );

    // 2. Updating ONLY a skipped field produces NO new audit row.
    member.ephemeral_token = "SKIP-TOK-BBB".into();
    member = ScopedMember::objects().save(member).await.unwrap();
    let count_after_skip_only: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM {AUDIT_TABLE} WHERE table_name = 'audit_member'"
    )))
    .fetch_one(&umbral::db::pool())
    .await
    .unwrap();
    assert_eq!(
        count_after_skip_only, 1,
        "updating only an audit=\"skip\" field must not emit an empty audit row"
    );

    // 3. Updating a redacted field under `with_audit_source("job")` records `"changed"` without values.
    member.national_id = "SECRET-NID-999".into();
    member = with_audit_source("job", async {
        ScopedMember::objects().save(member).await.unwrap()
    })
    .await;
    let rows2: Vec<(String, Option<String>, Option<String>, String)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT action, scope, source, changes FROM {AUDIT_TABLE} \
         WHERE table_name = 'audit_member' ORDER BY id ASC"
        )))
        .fetch_all(&umbral::db::pool())
        .await
        .unwrap();
    assert_eq!(rows2.len(), 2);
    assert_eq!(rows2[1].0, "update");
    assert_eq!(rows2[1].1.as_deref(), Some("77"));
    assert_eq!(rows2[1].2.as_deref(), Some("job"));
    assert!(!rows2[1].3.contains("SECRET-NID-123"));
    assert!(!rows2[1].3.contains("SECRET-NID-999"));
    let update_changes: serde_json::Value = serde_json::from_str(&rows2[1].3).unwrap();
    assert_eq!(update_changes["national_id"], "changed");

    // 4. GDPR erasure helper scrubs all historical `changes` for that record
    //    while preserving the audit timeline rows.
    let erased = erase_record_values("audit_member", &member.id.to_string())
        .await
        .unwrap();
    assert_eq!(erased, 2);
    let after_erase: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT action, changes FROM {AUDIT_TABLE} \
         WHERE table_name = 'audit_member' ORDER BY id ASC"
    )))
    .fetch_all(&umbral::db::pool())
    .await
    .unwrap();
    assert_eq!(after_erase.len(), 2);
    for (_, ch) in &after_erase {
        assert_eq!(ch, ERASED_CHANGES_JSON);
        assert!(!ch.contains("Amina"));
    }

    // 5. Task-local `with_audit_scope`, session-var scope, and `RouteContext::tenant()` fallback.
    with_audit_scope("explicit-org", async {
        with_audit_source("cli", async {
            ContextualNote::objects()
                .save(ContextualNote {
                    id: 0,
                    body: "from cli".into(),
                })
                .await
                .unwrap();
        })
        .await;
    })
    .await;

    set_audit_scope_session_var(Some("app.club_id"));
    let ctx_var = RouteContext::new().with_session_var("app.club_id", "club-from-guc");
    route_context_scope(ctx_var, async {
        with_audit_source("web", async {
            ContextualNote::objects()
                .save(ContextualNote {
                    id: 0,
                    body: "from guc".into(),
                })
                .await
                .unwrap();
        })
        .await;
    })
    .await;
    set_audit_scope_session_var(None::<String>);

    let ctx_tenant = RouteContext::new().with_tenant(TenantKey::new("tenant-acme"));
    route_context_scope(ctx_tenant, async {
        ContextualNote::objects()
            .save(ContextualNote {
                id: 0,
                body: "from tenant".into(),
            })
            .await
            .unwrap();
    })
    .await;

    let note_rows: Vec<(Option<String>, Option<String>)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT scope, source FROM {AUDIT_TABLE} \
         WHERE table_name = 'audit_note' ORDER BY id ASC"
        )))
        .fetch_all(&umbral::db::pool())
        .await
        .unwrap();
    assert_eq!(
        note_rows,
        vec![
            (Some("explicit-org".into()), Some("cli".into())),
            (Some("club-from-guc".into()), Some("web".into())),
            (Some("tenant-acme".into()), None),
        ]
    );
}
