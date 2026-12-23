//! Permission seeding for the JSON API suites that boot a real
//! `PermissionsPlugin` and compare what differently-granted staff may see.
//!
//! Models registered with `.model::<T>()` belong to the implicit `app` plugin,
//! so the codename for viewing the model with table `t` is `app.view_t`.
//! `seed_permission` creates that permission row; `grant` gives it to a user.
//! Both write the rows directly, the way an operator's fixture would, so the
//! endpoint under test is what decides what the grant means.

#![allow(dead_code)]

/// Give `user_id` the permission `codename` (`app.view_<table>`).
pub async fn grant(pool: &sqlx::SqlitePool, user_id: i64, codename: &str) {
    sqlx::query(
        "INSERT OR IGNORE INTO permissions_userpermission (user_id, permission_id) VALUES (?, ?)",
    )
    .bind(user_id.to_string())
    .bind(codename)
    .execute(pool)
    .await
    .unwrap_or_else(|e| panic!("grant {codename}: {e}"));
}

/// Create the `app.view_<model>` permission (and its content type) for the
/// model whose table is `model`.
pub async fn seed_permission(pool: &sqlx::SqlitePool, model: &str) {
    sqlx::query(
        "INSERT OR IGNORE INTO permissions_contenttype (app_label, model) VALUES ('app', ?)",
    )
    .bind(model)
    .execute(pool)
    .await
    .expect("insert content type");
    let ct: i64 = sqlx::query_scalar(
        "SELECT id FROM permissions_contenttype WHERE app_label = 'app' AND model = ?",
    )
    .bind(model)
    .fetch_one(pool)
    .await
    .expect("content type id");
    sqlx::query(
        "INSERT OR IGNORE INTO permissions_permission (codename, content_type_id, name) \
         VALUES (?, ?, ?)",
    )
    .bind(format!("app.view_{model}"))
    .bind(ct)
    .bind(format!("Can view {model}"))
    .execute(pool)
    .await
    .expect("insert permission");
}
