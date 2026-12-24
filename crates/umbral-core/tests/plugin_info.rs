//! `migrate::plugin_info()` — what a built app knows about each installed
//! plugin: its title, its declared dependencies and the commands it contributes.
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
use umbral::migrate::{
    APP_PLUGIN_NAME, plugin_info, plugin_order, plugin_title, registered_plugins,
};
use umbral::plugin::{Plugin, PluginCommandInfo, PluginInfo, default_title};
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

/// A plugin that declares dependencies and commands and nothing else. `title` is
/// `None` for a plugin that states no title of its own.
struct Declared {
    name: &'static str,
    title: Option<&'static str>,
    deps: &'static [&'static str],
    commands: &'static [(&'static str, Option<&'static str>)],
}

impl Plugin for Declared {
    fn name(&self) -> &'static str {
        self.name
    }

    fn title(&self) -> String {
        self.title
            .map_or_else(|| default_title(self.name), str::to_string)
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
                title: Some("The child"),
                deps: &["info_base"],
                commands: &[
                    ("child-plain", None),
                    ("child-doc", Some("Documented child.")),
                ],
            })
            .plugin(Declared {
                name: "info_base",
                title: None,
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
    PluginCommandInfo::new(name, about)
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

/// Every plugin reports exactly what it declared: its title (its own, or the key in
/// title case when it states none), dependencies in declaration order, commands with
/// their `about` text (empty when the command has none), and the implicit `app` plugin
/// carries the project's own commands.
#[tokio::test]
async fn plugin_info_carries_dependencies_and_commands() {
    boot().await;
    assert_eq!(
        plugin_info(),
        vec![
            PluginInfo::new("info_base").commands([cmd("base-cmd", "Run the base.")]),
            PluginInfo::new("info_child")
                .title("The child")
                .dependencies(["info_base"])
                .commands([
                    cmd("child-plain", ""),
                    cmd("child-doc", "Documented child."),
                ]),
            PluginInfo::new(APP_PLUGIN_NAME).commands([cmd("app-cmd", "A project command.")]),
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

/// `plugin_title` answers from what the installed plugin states: a plugin's own title
/// wins, a plugin that states none is its key in title case, and the implicit `app`
/// plugin is written by the same rule. A key no plugin stands behind (the owner of a
/// model registered by hand) is still written, not refused: the caller names owners,
/// and an owner is not always a plugin.
#[tokio::test]
async fn plugin_title_follows_what_the_plugin_states_and_falls_back_to_the_key() {
    boot().await;
    assert_eq!(plugin_title("info_child"), "The child");
    assert_eq!(plugin_title("info_base"), "Info Base");
    assert_eq!(plugin_title(APP_PLUGIN_NAME), "App");
    assert_eq!(plugin_title("not_installed"), "Not Installed");
    assert_eq!(plugin_title(""), "");
}

/// The default of `Plugin::title`: the key split on `_`, `-` and spaces, each word
/// capitalized. It does not guess spellings (`rest` is `Rest`: a plugin that is an
/// acronym states its own), and a word already in capitals keeps them.
#[test]
fn the_default_title_is_the_key_in_title_case() {
    assert_eq!(default_title("plugin_directory"), "Plugin Directory");
    assert_eq!(default_title("umbral-oauth"), "Umbral Oauth");
    assert_eq!(default_title("ecommerce"), "Ecommerce");
    assert_eq!(default_title("rest"), "Rest");
    assert_eq!(default_title("USD_rates"), "USD Rates");
    assert_eq!(default_title("a__b - c"), "A B C");
    assert_eq!(default_title(""), "");
}

/// `PluginInfo` is `#[non_exhaustive]`, so a plugin or a test builds one with `new` and the
/// setters: a key's title in title case, nothing declared, until a setter says otherwise.
#[test]
fn a_plugin_info_is_built_with_new_and_its_setters() {
    let bare = PluginInfo::new("plugin_directory");
    assert_eq!(bare.name, "plugin_directory");
    assert_eq!(bare.title, "Plugin Directory");
    assert!(bare.dependencies.is_empty());
    assert!(bare.commands.is_empty());

    let full = PluginInfo::new("rest")
        .title("REST")
        .dependencies(["auth", "sessions"])
        .commands([cmd("openapi", "Print the schema.")]);
    assert_eq!(full.title, "REST");
    assert_eq!(full.dependencies, vec!["auth", "sessions"]);
    assert_eq!(full.commands, vec![cmd("openapi", "Print the schema.")]);
    // Setting one thing leaves the rest as they were.
    assert_eq!(
        full.clone().title("Rest API").dependencies,
        full.dependencies
    );
}

/// `PluginCommandInfo` is `#[non_exhaustive]` like `PluginInfo`: built with `new`, read by field.
#[test]
fn a_plugin_command_info_is_built_with_new() {
    let command = PluginCommandInfo::new("clearsessions", "Delete expired sessions.");
    assert_eq!(command.name, "clearsessions");
    assert_eq!(command.about, "Delete expired sessions.");
    // A command that declared no description has an empty one.
    assert_eq!(PluginCommandInfo::new("bare", "").about, "");
}
