//! Template-override coverage for the auth email templates: an app
//! that drops `templates/auth/email/verify_code.html` (and .txt) into
//! its own templates dir must win over the plugin-shipped defaults
//! (first-match-wins across template directories, app dir first).
//!
//! Boots its own App (separate test binary ⇒ separate process-wide
//! statics) with `.templates_dir(<tempdir>)` containing override
//! templates, then sends a verification email and asserts the
//! rendered body carries OUR copy, not the shipped one.

use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;
use umbral_auth::mailer::{AuthMailError, AuthMailer, OutgoingMail};
use umbral_auth::{AuthPlugin, AuthUser};

#[derive(Default, Clone)]
struct Recorder(Arc<Mutex<Vec<OutgoingMail>>>);

#[async_trait::async_trait]
impl AuthMailer for Recorder {
    async fn send(&self, mail: OutgoingMail) -> Result<(), AuthMailError> {
        self.0.lock().unwrap().push(mail);
        Ok(())
    }
}

impl Recorder {
    fn last(&self) -> Option<OutgoingMail> {
        self.0.lock().unwrap().last().cloned()
    }
}

static BOOT: OnceCell<()> = OnceCell::const_new();
static RECORDER: std::sync::OnceLock<Recorder> = std::sync::OnceLock::new();

async fn boot_with_override() -> Recorder {
    BOOT.get_or_init(|| async {
        let settings =
            umbral::Settings::from_env().expect("figment defaults always load in a test env");

        // App templates dir with OVERRIDE auth-email templates. The app
        // dir is searched before plugin dirs (first-match-wins), so
        // these must win over the shipped defaults.
        let tmp = tempfile::tempdir().expect("tempdir");
        let templates = tmp.path().join("templates");
        let email_dir = templates.join("auth/email");
        std::fs::create_dir_all(&email_dir).expect("mkdir templates/auth/email");
        std::fs::write(
            email_dir.join("verify_code.txt"),
            "OVERRIDE-TEXT code={{ code }} for {{ username }}",
        )
        .expect("write override txt");
        std::fs::write(
            email_dir.join("verify_code.html"),
            "<p>OVERRIDE-HTML {{ code }}</p>",
        )
        .expect("write override html");
        std::mem::forget(tmp);

        let db_tmp = tempfile::tempdir().expect("db tempdir");
        let db_path = db_tmp.path().join("umbral_template_override.sqlite");
        std::mem::forget(db_tmp);

        use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
        let options = SqliteConnectOptions::new()
            .busy_timeout(std::time::Duration::from_secs(5))
            .filename(&db_path)
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .expect("sqlite pool");

        let rec = Recorder::default();
        RECORDER.set(rec.clone()).ok();

        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .templates_dir(templates)
            .plugin(
                AuthPlugin::<AuthUser>::default()
                    .disable_password_validation()
                    .disable_throttle()
                    .mailer(rec),
            )
            .build()
            .expect("App::build with template override dir");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
    RECORDER.get().expect("RECORDER set").clone()
}

#[tokio::test]
async fn app_template_override_wins_over_shipped_auth_email_template() {
    let rec = boot_with_override().await;
    let user = umbral_auth::create_user("carol", "carol@example.com", "Sup3r$ecret!")
        .await
        .unwrap();

    umbral_auth::start_email_verification(&user).await.unwrap();

    let mail = rec.last().expect("verification email sent");
    assert!(
        mail.text.contains("OVERRIDE-TEXT"),
        "app override txt must win; body was: {}",
        mail.text
    );
    assert!(
        mail.html.contains("OVERRIDE-HTML"),
        "app override html must win; body was: {}",
        mail.html
    );
    // The shipped copy's distinctive wording must NOT appear.
    assert!(
        !mail.text.contains("fifteen minutes"),
        "shipped default copy must be replaced by the override"
    );
    // And the code still round-trips through the override.
    let code: String = mail.text.chars().filter(|c| c.is_ascii_digit()).collect();
    assert_eq!(
        code.len(),
        6,
        "override still carries the 6-digit code: {}",
        mail.text
    );
}
