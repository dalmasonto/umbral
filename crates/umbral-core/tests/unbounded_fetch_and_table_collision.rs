//! Integration tests for gaps8 #5 (unbounded fetch Dev warning),
//! gaps8 #22 (boot-time table collision detection), and
//! gaps8 #23 (destructive migration pre-approval & file classification).

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tracing_subscriber::layer::SubscriberExt;
use umbral::migrate::{
    MigrationFile, ModelMeta, Operation, Snapshot, check_pending_safety_in, classify_file_safety,
};
use umbral::orm::{
    DEFAULT_UNBOUNDED_FETCH_WARN_THRESHOLD, set_unbounded_fetch_warn_threshold,
    unbounded_fetch_warn_threshold,
};
use umbral::prelude::*;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "unbounded_item")]
struct UnboundedItem {
    pub id: i64,
    pub label: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "auth_token")]
struct CollidingAppToken {
    pub id: i64,
    pub custom_secret: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "auth_token")]
struct PluginOwnedAuthToken {
    pub id: i64,
    pub key_hash: String,
}

struct FakeAuthPlugin;

impl umbral::plugin::Plugin for FakeAuthPlugin {
    fn name(&self) -> &'static str {
        "fake_auth"
    }
    fn models(&self) -> Vec<ModelMeta> {
        vec![ModelMeta::for_::<PluginOwnedAuthToken>()]
    }
}

struct CaptureLayer(Arc<Mutex<Vec<String>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for CaptureLayer {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        struct MsgVisitor(String);
        impl tracing::field::Visit for MsgVisitor {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0.push_str(&format!("{value:?}"));
                }
            }
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                if field.name() == "message" {
                    self.0.push_str(value);
                }
            }
        }
        let mut v = MsgVisitor(String::new());
        event.record(&mut v);
        self.0
            .lock()
            .unwrap()
            .push(format!("{}:{}", event.metadata().level(), v.0));
    }
}

#[tokio::test]
async fn gaps8_batch1_unbounded_fetch_table_collision_and_preapproved_migrations() {
    // --- gaps8 #22: Boot-time DuplicateTableName check ---
    let tmp_collide = tempfile::NamedTempFile::new().unwrap();
    let url_collide = format!("sqlite://{}?mode=rwc", tmp_collide.path().display());
    let pool_collide = umbral::db::connect(&url_collide).await.unwrap();
    let mut settings_collide = Settings::from_env().unwrap();
    settings_collide.database_url = url_collide.clone();
    let err = match App::builder()
        .settings(settings_collide)
        .database("default", pool_collide)
        .plugin(FakeAuthPlugin)
        .model::<CollidingAppToken>()
        .build()
    {
        Ok(_) => panic!("colliding table name must fail at App::build()"),
        Err(e) => e,
    };
    let msg = err.to_string();
    assert!(
        msg.contains("auth_token") && msg.contains("#[umbral(table ="),
        "expected helpful table-collision error, got: {msg}"
    );

    // --- Boot real app for #5 and #23 ---
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let pool = umbral::db::connect(&url).await.unwrap();
    let mut settings = Settings::from_env().unwrap();
    settings.database_url = url.clone();
    let _app = App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<UnboundedItem>()
        .build()
        .unwrap();
    umbral::migrate::create_tables_for_tests().await.unwrap();

    for i in 1..=5 {
        UnboundedItem::objects()
            .save(UnboundedItem {
                id: 0,
                label: format!("item-{i}"),
            })
            .await
            .unwrap();
    }

    // --- gaps8 #5: Dev-mode unbounded QuerySet::fetch() warning ---
    assert_eq!(
        unbounded_fetch_warn_threshold(),
        DEFAULT_UNBOUNDED_FETCH_WARN_THRESHOLD
    );
    let captured = Arc::new(Mutex::new(Vec::<String>::new()));
    let subscriber = tracing_subscriber::registry().with(CaptureLayer(captured.clone()));
    let _guard = tracing::subscriber::set_default(subscriber);

    set_unbounded_fetch_warn_threshold(3);
    let rows = UnboundedItem::objects().fetch().await.unwrap();
    assert_eq!(rows.len(), 5);
    {
        let msgs = captured.lock().unwrap();
        assert!(
            msgs.iter().any(|m| {
                m.starts_with("WARN:")
                    && m.contains("unbounded_item")
                    && m.contains("unbounded_fetch_and_table_collision.rs")
            }),
            "expected WARN naming table and call site, got: {msgs:?}"
        );
    }

    // Filtered or limited fetches must NOT warn even when > threshold rows return.
    captured.lock().unwrap().clear();
    let limited = UnboundedItem::objects().limit(10).fetch().await.unwrap();
    assert_eq!(limited.len(), 5);
    let filtered = UnboundedItem::objects()
        .filter(unbounded_item::ID.gt(0))
        .fetch()
        .await
        .unwrap();
    assert_eq!(filtered.len(), 5);
    assert!(
        captured
            .lock()
            .unwrap()
            .iter()
            .all(|m| !m.contains("unbounded QuerySet::fetch()")),
        "filtered/limited fetches must not trigger unbounded warning"
    );

    // Threshold 0 disables the warning.
    set_unbounded_fetch_warn_threshold(0);
    let _ = UnboundedItem::objects().fetch().await.unwrap();
    assert!(
        captured
            .lock()
            .unwrap()
            .iter()
            .all(|m| !m.contains("unbounded QuerySet::fetch()")),
        "threshold 0 must disable unbounded warning"
    );
    set_unbounded_fetch_warn_threshold(DEFAULT_UNBOUNDED_FETCH_WARN_THRESHOLD);

    // --- gaps8 #23: Destructive migration classification & pre-approval ---
    let mig_dir = tempfile::tempdir().unwrap();
    let app_dir = mig_dir.path().join("app");
    std::fs::create_dir_all(&app_dir).unwrap();

    // Unapproved destructive migration: allow_destructive omitted when false.
    let unapproved = MigrationFile {
        id: "0001_drop_col".into(),
        plugin: "app".into(),
        depends_on: Vec::new(),
        operations: vec![Operation::DropColumn {
            table: "unbounded_item".into(),
            column: "legacy".into(),
            new_columns: None,
            unique_together: Vec::new(),
            indexes: Vec::new(),
        }],
        snapshot_after: Snapshot::default(),
        replaces: Vec::new(),
        allow_destructive: false,
    };
    let unapproved_json = serde_json::to_string_pretty(&unapproved).unwrap();
    assert!(
        !unapproved_json.contains("allow_destructive"),
        "false allow_destructive should be omitted from JSON"
    );
    let p1 = app_dir.join("0001_drop_col.json");
    std::fs::write(&p1, &unapproved_json).unwrap();

    // Pre-approved destructive migration: `"allow_destructive": true`.
    let approved = MigrationFile {
        id: "0002_drop_table".into(),
        plugin: "app".into(),
        depends_on: Vec::new(),
        operations: vec![Operation::DropTable {
            table: "legacy_table".into(),
        }],
        snapshot_after: Snapshot::default(),
        replaces: Vec::new(),
        allow_destructive: true,
    };
    let p2 = app_dir.join("0002_drop_table.json");
    std::fs::write(&p2, serde_json::to_string_pretty(&approved).unwrap()).unwrap();

    let file1_ops = classify_file_safety(&p1).unwrap();
    assert_eq!(file1_ops.len(), 1);
    assert!(file1_ops[0].safety.is_unsafe());
    assert!(!file1_ops[0].preapproved);

    let file2_ops = classify_file_safety(&p2).unwrap();
    assert_eq!(file2_ops.len(), 1);
    assert!(file2_ops[0].safety.is_unsafe());
    assert!(file2_ops[0].preapproved);

    let pending = check_pending_safety_in(mig_dir.path()).await.unwrap();
    let unapproved_pending: Vec<_> = pending
        .iter()
        .filter(|c| c.safety.is_unsafe() && !c.preapproved)
        .collect();
    let approved_pending: Vec<_> = pending
        .iter()
        .filter(|c| c.safety.is_unsafe() && c.preapproved)
        .collect();
    assert_eq!(unapproved_pending.len(), 1);
    assert_eq!(unapproved_pending[0].migration, "0001_drop_col");
    assert_eq!(approved_pending.len(), 1);
    assert_eq!(approved_pending[0].migration, "0002_drop_table");
}
