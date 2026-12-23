//! The help text of the built-in models is read by the people who run the admin,
//! not by the people who wrote the schema: it names what a blank field means
//! without the word `NULL`. Metadata only, so no DB is needed.

use umbral::migrate::ModelMeta;

#[test]
fn a_field_that_may_be_empty_says_when_it_is_empty() {
    let user = ModelMeta::for_::<umbral_auth::AuthUser>();
    let help = |name: &str| {
        user.fields
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("AuthUser has no `{name}` column"))
            .help
            .clone()
    };

    assert_eq!(help("last_login"), "Empty until the first login.");
    assert_eq!(
        help("email_verified_at"),
        "Empty until the email is verified."
    );
}

#[test]
fn no_help_text_on_a_built_in_model_says_null() {
    let models = [
        ModelMeta::for_::<umbral_auth::AuthUser>(),
        ModelMeta::for_::<umbral_auth::AuthChallenge>(),
    ];
    for model in &models {
        for col in &model.fields {
            assert!(
                !col.help.to_ascii_lowercase().contains("null"),
                "{}.{} has help text that says NULL: {:?}",
                model.table,
                col.name,
                col.help
            );
        }
    }
}
