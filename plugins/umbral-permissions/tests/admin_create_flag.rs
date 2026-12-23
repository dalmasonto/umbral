//! gaps8 #91: the content-type table is framework-owned, so the admin must not create its
//! rows; every other table of this plugin stays creatable.
//!
//! `ContentType` rows are seeded at boot for every registered model, so one made by hand
//! points at a model that does not exist. `Permission` stays creatable on purpose: a custom
//! permission is a real thing for an operator to add (its own documentation describes
//! "re-targeting" as a delete-and-create). The flag is metadata only, so it must not touch
//! the schema: `internal_marker_no_migration_churn.rs` covers the whole migration loop for
//! this plugin's tables, and the assertion below pins that the flag is not part of the
//! serialized snapshot.

use umbral::migrate::ModelMeta;
use umbral_permissions::{
    ContentType, Group, ObjectPermission, Permission, UserGroup, UserPermission,
};

#[test]
fn only_the_content_type_table_refuses_creation_through_the_admin() {
    assert!(
        !ModelMeta::for_::<ContentType>().admin_create,
        "content types are seeded at boot, never made by hand"
    );

    assert!(
        ModelMeta::for_::<Permission>().admin_create,
        "a custom permission is legitimate to add"
    );
    assert!(ModelMeta::for_::<Group>().admin_create);
    assert!(ModelMeta::for_::<UserGroup>().admin_create);
    assert!(ModelMeta::for_::<UserPermission>().admin_create);
    assert!(ModelMeta::for_::<ObjectPermission>().admin_create);
}

#[test]
fn the_flag_on_content_type_is_not_in_its_snapshot() {
    let json = serde_json::to_string(&ModelMeta::for_::<ContentType>()).expect("serialize");
    assert!(
        !json.contains("admin_create"),
        "runtime policy must not enter a migration snapshot: {json}"
    );
}
