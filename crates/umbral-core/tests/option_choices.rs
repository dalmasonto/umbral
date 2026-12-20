//! gaps8 #21: `Option<SomeChoices>` nullable `#[umbral(choices)]` fields.

use serde::{Deserialize, Serialize};
use umbral::forms::FormValidate;
use umbral::orm::ChoiceField;
use umbral::prelude::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, umbral::orm::Choices)]
enum Priority {
    #[default]
    #[choices(label = "Low")]
    Low,
    #[choices(label = "High")]
    High,
    #[choices(label = "Urgent")]
    Urgent,
}

#[derive(
    Debug, Clone, Default, sqlx::FromRow, Serialize, Deserialize, Model, umbral::forms::Form,
)]
#[umbral(table = "opt_choices_ticket")]
struct Ticket {
    pub id: i64,
    pub title: String,
    #[umbral(choices)]
    pub priority: Option<Priority>,
}

#[tokio::test]
async fn option_choices_roundtrip_filter_validation_and_form() {
    // 1. Metadata: nullable = true and choices = Priority::VALUES.
    let field = Ticket::FIELDS
        .iter()
        .find(|f| f.name == "priority")
        .expect("priority field spec present");
    assert!(field.nullable, "Option<Priority> must be nullable");
    assert_eq!(field.choices, Priority::VALUES);
    assert_eq!(field.choice_labels, Priority::LABELS);

    // 2. Boot app with temp SQLite DB and create tables (including CHECK DDL).
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let pool = umbral::db::connect(&url).await.unwrap();
    let mut settings = Settings::from_env().unwrap();
    settings.database_url = url.clone();
    let _app = App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<Ticket>()
        .build()
        .unwrap();
    umbral::migrate::create_tables_for_tests().await.unwrap();

    // 3. Insert both `Some(...)` and `None` via typed ORM and read them back.
    let t1 = Ticket::objects()
        .save(Ticket {
            id: 0,
            title: "Outage".into(),
            priority: Some(Priority::Urgent),
        })
        .await
        .unwrap();

    let t2 = Ticket::objects()
        .save(Ticket {
            id: 0,
            title: "Untriaged".into(),
            priority: None,
        })
        .await
        .unwrap();

    let loaded_t1 = Ticket::objects()
        .filter(ticket::ID.eq(t1.id))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded_t1.priority, Some(Priority::Urgent));

    let loaded_t2 = Ticket::objects()
        .filter(ticket::ID.eq(t2.id))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded_t2.priority, None);

    // 4. Filter by IS NULL and by variant value.
    let null_rows = Ticket::objects()
        .filter(ticket::PRIORITY.is_null())
        .fetch()
        .await
        .unwrap();
    assert_eq!(null_rows.len(), 1);
    assert_eq!(null_rows[0].title, "Untriaged");

    let urgent_rows = Ticket::objects()
        .filter(ticket::PRIORITY.eq("urgent"))
        .fetch()
        .await
        .unwrap();
    assert_eq!(urgent_rows.len(), 1);
    assert_eq!(urgent_rows[0].title, "Outage");

    // 5. Dynamic JSON writes: null and valid choice succeed; unknown choice fails.
    let meta = umbral::migrate::ModelMeta::for_::<Ticket>();
    let mut null_map = serde_json::Map::new();
    null_map.insert("title".into(), serde_json::json!("From JSON null"));
    null_map.insert("priority".into(), serde_json::Value::Null);
    umbral::orm::DynQuerySet::for_meta(&meta)
        .insert_json(&null_map)
        .await
        .expect("null should pass validation for Option<Choices>");

    let mut valid_map = serde_json::Map::new();
    valid_map.insert("title".into(), serde_json::json!("From JSON high"));
    valid_map.insert("priority".into(), serde_json::json!("high"));
    umbral::orm::DynQuerySet::for_meta(&meta)
        .insert_json(&valid_map)
        .await
        .expect("valid variant should pass validation");

    let mut invalid_map = serde_json::Map::new();
    invalid_map.insert("title".into(), serde_json::json!("Bad choice"));
    invalid_map.insert("priority".into(), serde_json::json!("bogus"));
    let err = umbral::orm::DynQuerySet::for_meta(&meta)
        .insert_json(&invalid_map)
        .await
        .expect_err("unknown variant must fail validation");
    let err_dbg = format!("{err:?}");
    assert!(
        err_dbg.contains("priority") || err_dbg.contains("bogus"),
        "unexpected error: {err_dbg}"
    );

    // 6. Form derive accepts empty string as None and valid string as Some.
    let mut empty_form = std::collections::HashMap::new();
    empty_form.insert("title".to_string(), "Form empty".to_string());
    empty_form.insert("priority".to_string(), String::new());
    let parsed_none = Ticket::validate(&empty_form)
        .await
        .expect("empty optional choice is valid");
    assert_eq!(parsed_none.priority, None);

    let mut high_form = std::collections::HashMap::new();
    high_form.insert("title".to_string(), "Form high".to_string());
    high_form.insert("priority".to_string(), "high".to_string());
    let parsed_some = Ticket::validate(&high_form)
        .await
        .expect("valid optional choice");
    assert_eq!(parsed_some.priority, Some(Priority::High));

    let mut bad_form = std::collections::HashMap::new();
    bad_form.insert("title".to_string(), "Form bad".to_string());
    bad_form.insert("priority".to_string(), "nonsense".to_string());
    assert!(
        Ticket::validate(&bad_form).await.is_err(),
        "invalid optional choice must fail form validation"
    );
}
