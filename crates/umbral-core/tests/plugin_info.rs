//! `migrate::plugin_info()` — what a built app knows about each installed
//! plugin: its declared dependencies and the commands it contributes.
//!
//! `App::build()` consumes the `Box<dyn Plugin>` list, so a running app (an
//! admin "Plugins" screen, a doctor command) could not otherwise say which
//! plugin depends on which. The record rides in the same cell as the
//! migration walk order, which these tests also pin: widening the cell must
//! not change `plugin_order()` for anyone.
//!
//! The app below is built with its plugins registered in the REVERSE of
//! their dependency order, so a passing order assertion proves the
//! topological sort ran rather than that registration order happened to match.
//! Neither plugin contributes a model, which is what separates `plugin_info()`
//! (every installed plugin) from `registered_plugins()` (only plugins that own
//! at least one model).
//!
//! One `App` per test binary: `App::build` publishes process-wide `OnceLock`s,
//! so every test here shares one boot.

use tokio::sync::OnceCell;

use umbral::cli::{CliError, PluginCommand, clap};
use umbral::migrate::{APP_PLUGIN_NAME, plugin_info, plugin_order, registered_plugins};
use umbral::plugin::{Plugin, PluginCommandInfo, PluginInfo};
use umbral::{App, Settings};
use umbral_core::orm::Post;

/// A command with a name and an optional one-line description.
struct Cmd {
    name: &'static str,
    about: Option<&'static str>,
}

#[umbral::async_trait]
impl PluginCommand for Cmd {
    fn command(&self) -> clap::Command {
        let command = clap::Command::new(self.name);
        match self.about {
            Some(about) => command.about(about),
            None => command,
        }
    }

    async fn run(&self, _matches: &clap::ArgMatches) -> Result<(), CliError> {
        Ok(())
    }
}

/// A plugin that declares dependencies and commands and nothing else.
struct Declared {
    name: &'static str,
    deps: &'static [&'static str],
    commands: &'static [(&'static str, Option<&'static str>)],
}

impl Plugin for Declared {
    fn name(&self) -> &'static str {
        self.name
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.deps
    }

    fn commands(&self) -> Vec<Box<dyn PluginCommand>> {
        self.commands
            .iter()
            .map(|&(name, about)| Box::new(Cmd { name, about }) as Box<dyn PluginCommand>)
            .collect()
    }
}

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = Settings::from_env().expect("figment defaults always load in a test env");
        let pool = umbral::db::connect_sqlite("sqlite::memory:")
            .await
            .expect("in-memory sqlite should always connect");

        // The dependent plugin is registered FIRST on purpose.
        App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<Post>()
            .plugin(Declared {
                name: "info_child",
                deps: &["info_base"],
                commands: &[
                    ("child-plain", None),
                    ("child-doc", Some("Documented child.")),
                ],
            })
            .plugin(Declared {
                name: "info_base",
                deps: &[],
                commands: &[("base-cmd", Some("Run the base."))],
            })
            .command(Cmd {
                name: "app-cmd",
                about: Some("A project command."),
            })
            .build()
            .expect("App::build() should succeed on the happy path");
    })
    .await;
}

fn cmd(name: &str, about: &str) -> PluginCommandInfo {
    PluginCommandInfo {
        name: name.to_string(),
        about: about.to_string(),
    }
}

/// The migration engine's walk order is unchanged by widening the cell:
/// dependencies first, the implicit `app` plugin last.
#[tokio::test]
async fn plugin_order_is_unchanged() {
    boot().await;
    assert_eq!(
        plugin_order(),
        vec![
            "info_base".to_string(),
            "info_child".to_string(),
            APP_PLUGIN_NAME.to_string(),
        ],
    );
}

/// Every plugin reports exactly what it declared: dependencies in declaration
/// order, commands with their `about` text (empty when the command has none),
/// and the implicit `app` plugin carries the project's own commands.
#[tokio::test]
async fn plugin_info_carries_dependencies_and_commands() {
    boot().await;
    assert_eq!(
        plugin_info(),
        vec![
            PluginInfo {
                name: "info_base".to_string(),
                dependencies: vec![],
                commands: vec![cmd("base-cmd", "Run the base.")],
            },
            PluginInfo {
                name: "info_child".to_string(),
                dependencies: vec!["info_base".to_string()],
                commands: vec![
                    cmd("child-plain", ""),
                    cmd("child-doc", "Documented child.")
                ],
            },
            PluginInfo {
                name: APP_PLUGIN_NAME.to_string(),
                dependencies: vec![],
                commands: vec![cmd("app-cmd", "A project command.")],
            },
        ],
    );
}

/// One source of truth: the names `plugin_info()` lists are the order
/// `plugin_order()` walks, so the two can never disagree.
#[tokio::test]
async fn plugin_info_names_match_plugin_order() {
    boot().await;
    let names: Vec<String> = plugin_info().into_iter().map(|p| p.name).collect();
    assert_eq!(names, plugin_order());
}

/// A plugin that owns no model is still an installed plugin. It is absent from
/// `registered_plugins()` (which lists model owners only) and present in
/// `plugin_info()`, which is why a "Plugins" screen must read the latter.
#[tokio::test]
async fn model_less_plugin_is_listed_by_plugin_info_only() {
    boot().await;
    assert!(
        !registered_plugins().contains(&"info_base".to_string()),
        "info_base owns no model, so registered_plugins() must not list it: {:?}",
        registered_plugins(),
    );
    assert!(
        plugin_info().iter().any(|p| p.name == "info_base"),
        "plugin_info() must list every installed plugin, model-less ones included",
    );
}
