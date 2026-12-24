//! `prune-media`: remove the `media_file` rows of files that are no longer stored.
//!
//! The ledger and the storage backend are meant to agree, and before 0.0.14 they did not. Deleting
//! a record deleted the blobs behind it and left their rows saying `ready` (gaps8 #128), and the
//! admin, which used to be the only place to clear such a row by hand, now shows the Media files
//! table read-only. Fixing the cause stops new rows; this clears the ones earlier versions left.
//!
//! One rule decides every row, and it is the rule that keeps the ledger honest when a file is
//! deleted (`delete_blob_best_effort`): a row goes only when the backend says the object is
//! **absent**. A backend that cannot answer (a bucket that is down, a permission error, a key it
//! cannot read) says nothing about the file, so the row is kept and reported, never removed.
//!
//! Only `ready` rows are looked at. A `processing` row can be an upload whose bytes a background
//! write has not stored yet, and a `failed` row is the record of a write that did not finish:
//! neither is "a file that was deleted", so neither is touched.

use std::path::PathBuf;
use std::sync::Arc;

use umbral::storage::{Storage, StorageError};

use crate::media::{MediaError, MediaFile, STATUS_READY, media_file};

/// How many ledger rows are read at a time. The table is walked by primary key in pages, so a
/// ledger of any size is never held in memory whole.
const PAGE: u64 = 500;

/// What a [`prune_media`] run found, and (when it was allowed to) did.
#[derive(Debug, Default)]
pub struct PruneReport {
    /// `ready` rows whose object was looked for.
    pub checked: usize,
    /// Rows whose object the backend reports absent. A dry run lists them; an applied run
    /// removes them.
    pub absent: Vec<MediaFile>,
    /// Rows deleted. Always `0` for a dry run.
    pub removed: usize,
    /// Rows kept because the backend could not say whether the object is there (any error other
    /// than "not found"), each with the backend's reason.
    pub unchecked: Vec<(MediaFile, String)>,
    /// Rows left alone because they are not `ready` (`processing` or `failed`).
    pub not_ready: usize,
}

/// Is the object under `key` stored?
enum Presence {
    Present,
    /// The backend reports it absent (not found).
    Absent,
    /// The backend could not say. Carries its reason.
    Unknown(String),
}

/// Ask `storage` about `key`, strictly.
///
/// `Storage::exists` is the cheap question, and a backend that answers `Ok(true)` is believed. A
/// `false` is not taken at its word: the trait's default `exists` is `retrieve(..).is_ok()`, which
/// answers `false` for any failure, a backend that is down included. So an object `exists` does
/// not vouch for is confirmed by opening it (`retrieve_stream`, which reads nothing it does not
/// have to), and only that call's own `NotFound` counts as absent.
async fn presence(storage: &dyn Storage, key: &str) -> Presence {
    if matches!(storage.exists(key).await, Ok(true)) {
        return Presence::Present;
    }
    match storage.retrieve_stream(key).await {
        Ok(_) => Presence::Present,
        Err(StorageError::NotFound) => Presence::Absent,
        Err(other) => Presence::Unknown(other.to_string()),
    }
}

/// Find the `ready` rows of `media_file` whose object `storage` reports absent, and, when `apply`
/// is true, delete those rows. With `apply` false nothing is changed.
///
/// `storage` is the backend the app stores its media in. A row whose object cannot be checked is
/// kept and returned in [`PruneReport::unchecked`]. Rows are removed one by one by their id AND
/// key, so a row that changed since it was read is not deleted by mistake, and the run can be
/// repeated: what a stopped run did not reach, the next one finds.
pub async fn prune_media(storage: &dyn Storage, apply: bool) -> Result<PruneReport, MediaError> {
    let mut report = PruneReport::default();
    let mut after = 0_i64;
    loop {
        let page = MediaFile::objects()
            .filter(media_file::ID.gt(after))
            .order_by(media_file::ID.asc())
            .limit(PAGE)
            .fetch()
            .await
            .map_err(|e| MediaError::Storage(format!("could not read media_file: {e}")))?;
        let Some(last) = page.last() else { break };
        after = last.id;
        for row in page {
            if row.status != STATUS_READY {
                report.not_ready += 1;
                continue;
            }
            report.checked += 1;
            match presence(storage, &row.key).await {
                Presence::Present => {}
                Presence::Absent => report.absent.push(row),
                Presence::Unknown(why) => report.unchecked.push((row, why)),
            }
        }
    }

    if apply {
        for row in &report.absent {
            let deleted = MediaFile::objects()
                .filter(media_file::ID.eq(row.id))
                .filter(media_file::KEY.eq(row.key.as_str()))
                .delete()
                .await
                .map_err(|e| {
                    MediaError::Storage(format!(
                        "could not delete media_file {} ({}): {e}",
                        row.id, row.key
                    ))
                })?;
            report.removed += deleted as usize;
        }
    }
    Ok(report)
}

/// The built-in `prune-media` management command. Contributed only when a media side is
/// configured: with none there is no `media_file` table to prune.
pub(crate) struct PruneMediaCommand {
    storage: Arc<dyn Storage>,
    /// Where the files are, for the line the command prints so the person running it can see
    /// WHICH storage it looked in (a wrong working directory is a wrong media root).
    location: String,
}

impl PruneMediaCommand {
    pub(crate) fn new(storage: Arc<dyn Storage>, dir: Option<PathBuf>) -> Self {
        let location = match dir {
            Some(dir) => format!(
                "the filesystem, under {}",
                std::path::absolute(&dir).unwrap_or(dir).display()
            ),
            None => "the configured storage backend".to_string(),
        };
        Self { storage, location }
    }
}

#[async_trait::async_trait]
impl umbral::cli::PluginCommand for PruneMediaCommand {
    fn command(&self) -> clap::Command {
        clap::Command::new("prune-media")
            .about(
                "List the media_file rows whose stored file is gone, and remove them with --apply",
            )
            .long_about(
                "List the media_file rows whose stored file the backend reports absent, as a \
                 dry run that changes nothing. Add --apply to remove those rows. A file the \
                 backend cannot be asked about (an error other than not-found) keeps its row \
                 and is reported. Only `ready` rows are looked at.",
            )
            .after_help(
                "Run it from the directory the app runs in: a filesystem media root is \
                 relative to it, and the line it prints says which one it used.\n\nExample:\n  \
                 cargo run -- prune-media\n  cargo run -- prune-media --apply",
            )
            .arg(
                clap::Arg::new("apply")
                    .long("apply")
                    .help("Remove the rows listed. Without it nothing is changed.")
                    .action(clap::ArgAction::SetTrue),
            )
    }

    async fn run(&self, matches: &clap::ArgMatches) -> Result<(), umbral::cli::CliError> {
        let apply = matches.get_flag("apply");
        let report = prune_media(self.storage.as_ref(), apply)
            .await
            .map_err(|e| -> umbral::cli::CliError { e.to_string().into() })?;

        print!("{}", render(&report, apply, &self.location));
        if report.unchecked.is_empty() {
            Ok(())
        } else {
            // The run is complete for every row it could check; the exit code says that some
            // could not be, so a script does not take "nothing found" for "everything checked".
            Err(format!(
                "{} row(s) could not be checked and were kept (see KEPT above)",
                report.unchecked.len()
            )
            .into())
        }
    }
}

/// What the command tells the person running it: how many files it looked for and where, each row
/// it found (key, filename, when it was uploaded), each it could not check, and what it did or
/// would do. A function of the report so the wording is tested as it is shown.
fn render(report: &PruneReport, apply: bool, location: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Looked for {} media file(s) in {location}.",
        report.checked
    );
    if report.not_ready > 0 {
        let _ = writeln!(
            out,
            "Left {} row(s) alone: only `ready` rows are looked at, not `processing` or `failed`.",
            report.not_ready
        );
    }
    for row in &report.absent {
        let _ = writeln!(
            out,
            "  absent  id={}  uploaded {}  key={}  filename={}",
            row.id,
            row.uploaded_at.to_rfc3339(),
            row.key,
            row.filename
        );
    }
    for (row, why) in &report.unchecked {
        let _ = writeln!(
            out,
            "  KEPT    id={}  key={}  the storage could not say whether it is there: {why}",
            row.id, row.key
        );
    }
    match (apply, report.absent.len()) {
        (_, 0) => {
            let _ = writeln!(out, "No row names a file that is gone.");
        }
        (true, n) => {
            let _ = writeln!(out, "Removed {} of {n} row(s).", report.removed);
        }
        (false, n) => {
            let _ = writeln!(
                out,
                "{n} row(s) name a file that is gone. Nothing was changed; run `prune-media \
                 --apply` to remove them."
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, key: &str, filename: &str) -> MediaFile {
        MediaFile {
            id,
            key: key.to_string(),
            filename: filename.to_string(),
            content_type: "application/pdf".to_string(),
            size: 4,
            uploaded_at: chrono::DateTime::parse_from_rfc3339("2026-12-23T10:11:12+00:00")
                .expect("a date")
                .with_timezone(&chrono::Utc),
            status: STATUS_READY.to_string(),
            owner: None,
        }
    }

    #[test]
    fn a_dry_run_lists_each_row_with_its_key_filename_and_date_and_says_nothing_changed() {
        let report = PruneReport {
            checked: 5,
            absent: vec![row(3, "u-1-report.pdf", "report.pdf")],
            removed: 0,
            unchecked: vec![(
                row(4, "u-2-down.pdf", "down.pdf"),
                "the bucket is down".into(),
            )],
            not_ready: 1,
        };
        let text = render(&report, false, "the filesystem, under /srv/media");
        for expected in [
            "Looked for 5 media file(s) in the filesystem, under /srv/media.",
            "id=3  uploaded 2026-12-23T10:11:12+00:00  key=u-1-report.pdf  filename=report.pdf",
            "KEPT    id=4  key=u-2-down.pdf  the storage could not say whether it is there: the bucket is down",
            "Left 1 row(s) alone",
            "1 row(s) name a file that is gone. Nothing was changed; run `prune-media --apply` to remove them.",
        ] {
            assert!(
                text.contains(expected),
                "`{expected}` missing from:\n{text}"
            );
        }
    }

    #[test]
    fn an_applied_run_says_how_many_it_removed_and_a_clean_ledger_says_so() {
        let mut report = PruneReport {
            checked: 2,
            absent: vec![row(1, "a", "a.pdf"), row(2, "b", "b.pdf")],
            removed: 2,
            ..PruneReport::default()
        };
        assert!(render(&report, true, "x").contains("Removed 2 of 2 row(s)."));
        report.absent.clear();
        report.removed = 0;
        assert!(render(&report, true, "x").contains("No row names a file that is gone."));
    }
}
