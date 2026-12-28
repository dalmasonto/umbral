//! Files through the Data API: what a file or image field accepts, how an upload
//! is checked and stored, how a stored file is described, and
//! `POST <admin base>/api/uploads` for the images a markdown editor embeds.
//!
//! # Writing
//!
//! A record's `POST` and `PATCH` take `multipart/form-data` as well as JSON. One
//! part, `body`, holds the JSON object exactly as a plain request would; every
//! other part is a file named after its field. Per file field: **absent** leaves
//! the stored file alone, **a file part** replaces it, `"field": null` in `body`
//! removes it. A JSON request cannot name a storage key: a file reaches a column
//! only by being uploaded in the same request, so a client cannot point a record
//! at somebody else's file.
//!
//! Every file is checked before anything is stored (size, declared type against
//! the field's `accept`, and a magic-byte sniff for anything claiming to be an
//! image), and nothing is stored when anything in the request is refused. The
//! bytes go through the ambient [`umbral::storage`] seam, which `umbral-storage`
//! wraps so the upload mints a key, passes the active-content guard and gets its
//! `media_file` row; the admin then stamps that row's `owner` with the signed-in
//! user, which is what the media gate compares. A file that is replaced or
//! removed is deleted once the record has saved, and only when no other record
//! still names its key.
//!
//! # Reading
//!
//! A file column is `null` or a descriptor
//! `{ key, filename, mime, size, preview_kind, url, thumbnail_url, language,
//! width, height }`. `filename`, `mime` and `size` come from the file's
//! `media_file` row (one lookup for a whole page), else from the key and its
//! extension with `size: null`. `width` and `height` are only known for a file
//! uploaded in this request (the write answer and `POST /api/uploads`): nothing
//! stores them, and reading every image on every read is not worth it.

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::body::Bytes;
use axum::http::StatusCode;
use serde_json::{Map, Value, json};
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::DynQuerySet;
use umbral::web::multipart::{FilePart, MultipartError, is_multipart, parse_multipart_capped};
use umbral::web::{HeaderMap, IntoResponse, Json, Response};

use super::error::ApiError;
use super::{csrf, gate, labels};
use crate::config::AdminConfig;
use crate::discovery::find_model;
use crate::rows::{WriteMode, readonly_set};
use crate::view::input_kind;

/// The largest upload a field takes unless its `AdminModel` says otherwise.
pub(crate) const DEFAULT_MAX_SIZE: u64 = 10 * 1024 * 1024;

/// The most a whole request may weigh, whatever its fields accept. The body
/// limit on the routes that take uploads is this; a model's own cap is lower.
pub(crate) const MAX_REQUEST_BYTES: usize = 128 * 1024 * 1024;

/// The largest JSON body a record write takes (the limit axum applies when a
/// route sets none).
const MAX_JSON_BYTES: usize = 2 * 1024 * 1024;

/// Room, in a multipart request, for the `body` part next to its files.
const JSON_ALLOWANCE: usize = 1024 * 1024;

/// What an image field accepts unless its `AdminModel` says otherwise.
/// SVG is excluded by default because it can carry active script; opt in per
/// field with `file_field("icon").accept(["image/svg+xml"])` (gaps9 #42).
pub(crate) const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// The limits of one file field.
#[derive(Debug, Clone)]
pub(crate) struct Rules {
    pub(crate) max_size: u64,
    /// MIME types (`image/png`) or families (`image/*`); empty accepts any.
    pub(crate) accept: Vec<String>,
}

/// Whether `col` holds a stored file (a `file` or `image` field).
pub(crate) fn is_file_column(col: &Column) -> bool {
    matches!(input_kind(col), "file" | "image")
}

/// The limits that apply to `col`: the `AdminModel`'s `file_field(..)` options,
/// else 10 MiB and, for an image field, the image types.
pub(crate) fn rules_for(cfg: Option<&AdminConfig>, col: &Column) -> Rules {
    let own = cfg.and_then(|c| c.file_options(&col.name));
    let default_accept: Vec<String> = if input_kind(col) == "image" {
        IMAGE_TYPES.iter().map(|t| (*t).to_string()).collect()
    } else {
        Vec::new()
    };
    Rules {
        max_size: own.and_then(|o| o.max_size).unwrap_or(DEFAULT_MAX_SIZE),
        accept: own.and_then(|o| o.accept.clone()).unwrap_or(default_accept),
    }
}

// ---------------------------------------------------------------------------
// Reading the request
// ---------------------------------------------------------------------------

/// A record write, whichever way it arrived: its JSON body and the files in it.
pub(crate) struct Incoming {
    pub(crate) json: Map<String, Value>,
    pub(crate) files: Vec<FilePart>,
}

/// Read a record write's body: JSON, or `multipart/form-data` with a `body` part
/// and file parts. A multipart request is capped at what the model's file fields
/// accept in all, plus room for the JSON.
pub(crate) async fn read(
    headers: &HeaderMap,
    body: Bytes,
    meta: &ModelMeta,
    cfg: Option<&AdminConfig>,
) -> Result<Incoming, ApiError> {
    let content_type = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !is_multipart(content_type) {
        // The route takes a body as large as an upload may be; a plain JSON
        // write keeps the limit it always had.
        if body.len() > MAX_JSON_BYTES {
            return Err(ApiError::TooLarge(format!(
                "The request body is larger than {}.",
                human_size(MAX_JSON_BYTES as u64)
            )));
        }
        return Ok(Incoming {
            json: super::records::json_object(&body)?,
            files: Vec::new(),
        });
    }
    let capacity: u64 = meta
        .fields
        .iter()
        .filter(|c| is_file_column(c))
        .map(|c| rules_for(cfg, c).max_size)
        .sum();
    let cap = usize::try_from(capacity)
        .unwrap_or(usize::MAX)
        .saturating_add(JSON_ALLOWANCE)
        .min(MAX_REQUEST_BYTES);
    let form = parse_multipart_capped(content_type, body, cap)
        .await
        .map_err(multipart_error)?;
    let json = match form.field("body") {
        Some(raw) => super::records::json_object(&Bytes::copy_from_slice(raw.as_bytes()))?,
        None => Map::new(),
    };
    Ok(Incoming {
        json,
        files: form.files,
    })
}

fn multipart_error(e: MultipartError) -> ApiError {
    match e {
        MultipartError::TooLarge { limit, .. } => ApiError::TooLarge(format!(
            "The upload is larger than {}.",
            human_size(limit as u64)
        )),
        MultipartError::MissingBoundary => {
            ApiError::BadRequest("The multipart body has no boundary.".to_string())
        }
        MultipartError::Parse(why) => {
            tracing::warn!(error = %why, "umbral-admin: api upload: multipart parse failed");
            ApiError::BadRequest("The multipart body could not be read.".to_string())
        }
    }
}

// ---------------------------------------------------------------------------
// Checking a file
// ---------------------------------------------------------------------------

/// A file that passed [`check`], waiting to be stored.
pub(crate) struct Checked {
    pub(crate) field: String,
    pub(crate) filename: String,
    pub(crate) mime: String,
    pub(crate) bytes: Vec<u8>,
}

/// `4 MB`, `512 KB`: how a size reads in an error message.
pub(crate) fn human_size(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        let whole = bytes / MIB;
        let tenth = (bytes % MIB) * 10 / MIB;
        if tenth == 0 {
            format!("{whole} MB")
        } else {
            format!("{whole}.{tenth} MB")
        }
    } else {
        format!("{} KB", bytes.div_ceil(1024).max(1))
    }
}

/// `image/png` is "PNG"; a type without a short name is shown as it is.
fn type_label(mime: &str) -> String {
    match mime {
        "image/svg+xml" => "SVG".to_string(),
        m if m.ends_with("/*") => format!("any {}", m.trim_end_matches("/*")),
        m if m.starts_with("image/") || m == "application/pdf" => {
            m.split('/').nth(1).unwrap_or(m).to_ascii_uppercase()
        }
        m => m.to_string(),
    }
}

/// Whether `accept` lets `mime` through: empty means anything, an entry is an
/// exact type or a `family/*`.
fn accepts(accept: &[String], mime: &str) -> bool {
    accept.is_empty()
        || accept.iter().any(|entry| {
            let entry = entry.trim().to_ascii_lowercase();
            match entry.strip_suffix("/*") {
                Some(family) => mime
                    .split('/')
                    .next()
                    .is_some_and(|m| m.eq_ignore_ascii_case(family)),
                None => entry == mime,
            }
        })
}

/// The type a part declared, lower-cased, without parameters.
fn declared_type(part: &FilePart) -> String {
    part.content_type
        .as_deref()
        .unwrap_or("application/octet-stream")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// The raster image type `bytes` start as, by their magic bytes.
pub(crate) fn sniff_raster_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// SVG is text with no signature: it must at least start as markup.
fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    head.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<')
}

/// The pixel size of a PNG, GIF or JPEG, read from its header, or `None` for
/// anything else (including a WebP, which this does not read).
pub(crate) fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    match sniff_raster_image(bytes)? {
        "image/png" if bytes.len() >= 24 => {
            let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
            let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
            Some((w, h))
        }
        "image/gif" if bytes.len() >= 10 => {
            let w = u16::from_le_bytes([bytes[6], bytes[7]]);
            let h = u16::from_le_bytes([bytes[8], bytes[9]]);
            Some((u32::from(w), u32::from(h)))
        }
        "image/jpeg" => jpeg_size(bytes),
        _ => None,
    }
}

/// Walk a JPEG's segments to its first start-of-frame marker.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    while at + 9 < bytes.len() {
        if bytes[at] != 0xFF {
            at += 1;
            continue;
        }
        let marker = bytes[at + 1];
        if marker == 0xFF {
            at += 1;
            continue;
        }
        // Markers with no length: standalone, restart and start-of-image.
        if marker == 0x01 || (0xD0..=0xD9).contains(&marker) {
            at += 2;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        let is_frame = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_frame {
            let h = u16::from_be_bytes([bytes[at + 5], bytes[at + 6]]);
            let w = u16::from_be_bytes([bytes[at + 7], bytes[at + 8]]);
            return Some((u32::from(w), u32::from(h)));
        }
        at += 2 + length;
    }
    None
}

/// `Ok(declared type)` when `part` may be stored under `rules`, else the message
/// for the field.
pub(crate) fn check(rules: &Rules, part: &FilePart) -> Result<String, String> {
    if part.bytes.is_empty() {
        return Err("The file is empty.".to_string());
    }
    if part.bytes.len() as u64 > rules.max_size {
        return Err(format!(
            "The file is larger than {}.",
            human_size(rules.max_size)
        ));
    }
    let declared = declared_type(part);
    if !accepts(&rules.accept, &declared) {
        let allowed = rules
            .accept
            .iter()
            .map(|t| type_label(t.trim()))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "This file type is not allowed. Accepted: {allowed}."
        ));
    }
    // Whatever a field accepts, a file that CLAIMS to be an image must be one: a
    // script labelled image/png must not get through on its label.
    if declared == "image/svg+xml" {
        if !looks_like_svg(&part.bytes) {
            return Err("This file does not look like an SVG.".to_string());
        }
    } else if IMAGE_TYPES.contains(&declared.as_str())
        && sniff_raster_image(&part.bytes) != Some(declared.as_str())
    {
        return Err(format!(
            "This file does not look like a {}.",
            type_label(&declared)
        ));
    }
    Ok(declared)
}

/// Check the files of a record write against the model's file fields and put
/// each problem on its field in `reject`. Returns the files that passed.
///
/// `cleared` are the fields the JSON body sets to `null`: a field cannot be
/// both cleared and uploaded. `mode` is whether the write creates the record or
/// changes it: a `noedit` column takes its file on a create only, so a file part
/// for one on an update is refused by name, not silently dropped (a file is always
/// a change; the descriptor a read returned, sent back as JSON, is the "unchanged"
/// form and never reaches here).
pub(crate) fn attach(
    meta: &ModelMeta,
    cfg: Option<&AdminConfig>,
    mode: WriteMode,
    files: Vec<FilePart>,
    cleared: &HashSet<String>,
    mut reject: impl FnMut(&str, &str),
) -> Vec<Checked> {
    let password_field = cfg.and_then(|c| c.password_field.as_deref());
    let readonly = readonly_set(meta, cfg, mode);
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for part in files {
        let field = part.field_name.clone();
        let Some(col) = meta.fields.iter().find(|c| c.name == field) else {
            reject(&field, "Unknown field.");
            continue;
        };
        if labels::is_hidden_for(col, password_field) {
            reject(&field, "Unknown field.");
            continue;
        }
        if !is_file_column(col) {
            reject(&field, "This field does not take a file.");
            continue;
        }
        if mode == WriteMode::Update && col.noedit {
            reject(&field, "This field cannot be changed after it is created.");
            continue;
        }
        if super::records::server_managed(col) || readonly.contains(&field) {
            continue;
        }
        if !seen.insert(field.clone()) {
            reject(&field, "Send one file for this field.");
            continue;
        }
        if cleared.contains(&field) {
            reject(&field, "Send a file or null, not both.");
            continue;
        }
        match check(&rules_for(cfg, col), &part) {
            Ok(mime) => out.push(Checked {
                filename: part
                    .filename
                    .clone()
                    .filter(|f| !f.is_empty())
                    .unwrap_or_else(|| "upload".to_string()),
                field,
                mime,
                bytes: part.bytes,
            }),
            Err(message) => reject(&field, &message),
        }
    }
    out
}

/// A create must give every file field the model needs a file: a file column
/// that is not nullable and has no default is required, and its file can only
/// arrive in this request. `uploaded` are the fields that did get one.
pub(crate) fn require_files(
    meta: &ModelMeta,
    cfg: Option<&AdminConfig>,
    uploaded: &HashSet<String>,
    mut reject: impl FnMut(&str, &str),
) {
    let password_field = cfg.and_then(|c| c.password_field.as_deref());
    let readonly = readonly_set(meta, cfg, WriteMode::Create);
    for col in &meta.fields {
        if is_file_column(col)
            && !col.nullable
            && col.default.is_empty()
            && !labels::is_hidden_for(col, password_field)
            && !super::records::server_managed(col)
            && !readonly.contains(&col.name)
            && !uploaded.contains(&col.name)
        {
            reject(&col.name, "This file is required.");
        }
    }
}

// ---------------------------------------------------------------------------
// Storing
// ---------------------------------------------------------------------------

/// A file that is now in storage.
pub(crate) struct Stored {
    pub(crate) field: String,
    pub(crate) key: String,
    pub(crate) url: String,
    pub(crate) filename: String,
    pub(crate) mime: String,
    pub(crate) size: u64,
    pub(crate) dimensions: Option<(u32, u32)>,
}

/// Store the checked files through the ambient backend and bind each to `owner`
/// (the signed-in user's id), or store none of them.
pub(crate) async fn store(checked: Vec<Checked>, owner: &str) -> Result<Vec<Stored>, ApiError> {
    if checked.is_empty() {
        return Ok(Vec::new());
    }
    let Some(storage) = umbral::storage::storage_opt() else {
        return Err(ApiError::Conflict(
            "Uploads need a storage backend: add StoragePlugin.".to_string(),
        ));
    };
    let mut done: Vec<Stored> = Vec::new();
    for item in checked {
        match storage.store(&item.filename, &item.mime, &item.bytes).await {
            Ok(file) => {
                stamp_owner(&file.key, owner).await;
                done.push(Stored {
                    dimensions: image_size(&item.bytes),
                    field: item.field,
                    key: file.key,
                    url: file.url,
                    filename: item.filename,
                    mime: item.mime,
                    size: file.size,
                });
            }
            Err(e) => {
                tracing::error!(
                    field = %item.field, error = %e,
                    "umbral-admin: api upload: storing the file failed"
                );
                discard(&done).await;
                return Err(ApiError::Internal);
            }
        }
    }
    Ok(done)
}

/// Bind the `media_file` row of `key` to `owner`, so the media gate that checks
/// owners lets this person fetch it. The row exists when `umbral-storage` wraps
/// the backend; without that plugin there is no such table and no gate.
async fn stamp_owner(key: &str, owner: &str) {
    let Some((_, meta)) = find_model("media_file") else {
        return;
    };
    match DynQuerySet::for_meta(&meta)
        .filter_eq_string("key", key)
        .update_server_column("owner", owner)
        .await
    {
        Ok(0) => tracing::warn!(
            key,
            "umbral-admin: api upload: no media_file row to bind to its owner; an owner-gated \
             media mount will refuse this file"
        ),
        Ok(_) => {}
        Err(e) => tracing::warn!(
            key, error = %e,
            "umbral-admin: api upload: binding the file to its owner failed; an owner-gated \
             media mount will refuse it"
        ),
    }
}

/// Delete files that were stored for a write that then failed. Best effort,
/// logged: an orphan costs disk, never correctness.
pub(crate) async fn discard(stored: &[Stored]) {
    for file in stored {
        remove_object(&file.key).await;
    }
}

async fn remove_object(key: &str) {
    if let Some(storage) = umbral::storage::storage_opt()
        && let Err(e) = storage.delete(key).await
    {
        tracing::warn!(key, error = %e, "umbral-admin: api upload: deleting a file failed");
    }
    if let Some((_, meta)) = find_model("media_file")
        && let Err(e) = DynQuerySet::for_meta(&meta)
            .filter_eq_string("key", key)
            .delete()
            .await
    {
        tracing::warn!(
            key, error = %e,
            "umbral-admin: api upload: deleting a file's media_file row failed"
        );
    }
}

/// Delete `keys`, the files a saved record no longer holds, unless some record of
/// any model still names one (a key copied by hand, or imported). Best effort.
pub(crate) async fn release(keys: &[String]) {
    // A column can hold an `https://` link instead of a stored key, or a legacy value
    // that is neither; neither names anything in storage, so there is nothing to delete.
    for key in keys.iter().filter(|k| names_stored_file(k)) {
        if still_referenced(key).await {
            tracing::warn!(
                key = key.as_str(),
                "umbral-admin: api upload: kept a replaced file because another record names it"
            );
            continue;
        }
        remove_object(key).await;
    }
}

/// Whether any record of any model holds `key` in a file column.
async fn still_referenced(key: &str) -> bool {
    for meta in umbral::migrate::registered_models() {
        for col in meta.fields.iter().filter(|c| is_file_column(c)) {
            let held = DynQuerySet::for_meta(&meta)
                .filter_eq_string(&col.name, key)
                .count()
                .await;
            match held {
                Ok(0) => {}
                // Anything but a clean zero keeps the file: deleting what a
                // record may still need is the worse mistake.
                Ok(_) | Err(_) => return true,
            }
        }
    }
    false
}

/// The keys the record `id` of `meta` holds now in `fields`, so the ones an
/// update replaces or removes can be released after it saves.
pub(crate) async fn current_keys(
    meta: &ModelMeta,
    pk: &Column,
    id: &str,
    fields: &[String],
) -> Vec<(String, String)> {
    if fields.is_empty() {
        return Vec::new();
    }
    match DynQuerySet::for_meta(meta)
        .select_cols(fields)
        .filter_eq_string(&pk.name, id)
        .limit(1)
        .fetch_as_strings()
        .await
    {
        Ok(rows) => rows
            .into_iter()
            .next()
            .map(|row| row.into_iter().filter(|(_, v)| !v.is_empty()).collect())
            .unwrap_or_default(),
        Err(e) => {
            tracing::warn!(
                table = %meta.table, error = %e,
                "umbral-admin: api upload: could not read the files a record holds"
            );
            Vec::new()
        }
    }
}

// ---------------------------------------------------------------------------
// Describing stored files
// ---------------------------------------------------------------------------

/// The MIME type an extension implies, for a file with no `media_file` row.
pub(super) fn guess_mime(filename: &str) -> &'static str {
    match filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// `true` when a file column's value is an `https://` link, not a storage key.
pub(crate) fn is_link(value: &str) -> bool {
    umbral::orm::FileField::from(value).is_link()
}

/// `true` when a stored value breaks the rules a write to a file column is held to:
/// neither a storage key nor an `https://` link. Rows written before the column was a
/// file field (a path under `/static`, an `http://` address), raw SQL and imports can
/// hold one. Reading it never fails; it is shown as it is.
pub(crate) fn is_invalid(value: &str) -> bool {
    umbral::orm::FileField::value_problem(value).is_some()
}

/// `true` when a stored value names an object in storage: not empty, not a link and not
/// [`is_invalid`]. Only such a value is looked up, signed or deleted; the rest is not a
/// key, so storage is never asked about it.
pub(crate) fn names_stored_file(value: &str) -> bool {
    !value.is_empty() && !is_link(value) && !is_invalid(value)
}

/// `true` when a body gives a file column the descriptor of what it already holds: a
/// stored file (`key`), or a stored value that is neither a key nor a link
/// (`kind: "invalid"`). It is what a read returned, sent back with the rest of the
/// record, and it means "unchanged": nothing is written and nothing is judged. The one
/// place the admin decides it, so the two rules that need it (an ordinary file column
/// and a `noedit` one) cannot drift.
pub(crate) fn is_echoed_descriptor(value: &Value) -> bool {
    value.as_object().is_some_and(|d| {
        d.contains_key("key") || d.get("kind").and_then(Value::as_str) == Some("invalid")
    })
}

/// The value a file column's body entry stands for when it is compared with the stored
/// column: the text of a link (`{ "url": ... }`, which is also how a stored link is
/// read), or anything else as it is. A client echoing a stored link sends the object a
/// read returned; the column holds the link's text.
pub(crate) fn stands_for(value: &Value) -> &Value {
    match value.as_object().and_then(|o| o.get("url")) {
        Some(url) if url.is_string() => url,
        _ => value,
    }
}

/// A stored value that is neither a key nor a link, as the API describes it: the value
/// exactly as stored, and nothing a file has (no key, size, type or url), because there
/// is no file to describe and nothing to open. `kind` says what it is, as it does for a
/// link, so a client tells the three apart without guessing from the other keys.
pub(crate) fn invalid_descriptor(value: &str) -> Value {
    json!({ "kind": "invalid", "value": value })
}

/// A link as the API describes it: where it goes and the host to show, and nothing a
/// stored file has (no key, size, type, dimensions or thumbnail), because the admin
/// never fetches it. `url` is for an `href`, never an `src`; `host` is the parser's
/// normalised form (lower case, an internationalised name in its ASCII form).
pub(crate) fn link_descriptor(link: &str) -> Value {
    json!({
        "kind": "link",
        "url": link,
        "host": umbral::orm::FileField::from(link).link_host(),
    })
}

/// One stored file as the API describes it.
pub(crate) fn descriptor(
    key: &str,
    filename: &str,
    mime: &str,
    size: Option<u64>,
    url: &str,
    dimensions: Option<(u32, u32)>,
) -> Value {
    let kind = crate::files::resolve_preview_kind(mime, filename);
    let language = if kind == "code" {
        Some(filename.rsplit('.').next().unwrap_or("text").to_string())
    } else {
        None
    };
    json!({
        "key": key,
        "filename": filename,
        "mime": mime,
        "size": size,
        "preview_kind": kind,
        "url": url,
        "thumbnail_url": Value::Null,
        "language": language,
        "width": dimensions.map(|(w, _)| w),
        "height": dimensions.map(|(_, h)| h),
    })
}

/// The descriptor of a file just stored.
pub(crate) fn stored_descriptor(file: &Stored, viewer: i64) -> Value {
    descriptor(
        &file.key,
        &file.filename,
        &file.mime,
        Some(file.size),
        &super::file_url::browser_url(&file.key, &file.url, viewer),
        file.dimensions,
    )
}

/// Replace every file column's stored key in `rows` with its descriptor (or
/// `null` for no file). One lookup of `media_file` serves the whole page.
#[allow(dead_code)]
pub(crate) async fn describe_in_place(
    meta: &ModelMeta,
    rows: &mut [Map<String, Value>],
    viewer: i64,
) {
    describe_in_place_for(meta, rows, viewer, None).await;
}

pub(crate) async fn describe_in_place_for(
    meta: &ModelMeta,
    rows: &mut [Map<String, Value>],
    viewer: i64,
    password_field: Option<&str>,
) {
    let columns: Vec<&str> = meta
        .fields
        .iter()
        .filter(|c| is_file_column(c) && !labels::is_hidden_for(c, password_field))
        .map(|c| c.name.as_str())
        .collect();
    if columns.is_empty() {
        return;
    }
    let mut keys: Vec<String> = Vec::new();
    for row in rows.iter() {
        for column in &columns {
            if let Some(Value::String(key)) = row.get(*column)
                && names_stored_file(key)
                && !keys.contains(key)
            {
                keys.push(key.clone());
            }
        }
    }
    let known = tracked(&keys).await;
    let storage = umbral::storage::storage_opt();
    for row in rows.iter_mut() {
        for column in &columns {
            let Some(value) = row.get_mut(*column) else {
                continue;
            };
            *value = match value {
                Value::String(stored) if is_invalid(stored) => invalid_descriptor(stored),
                Value::String(link) if is_link(link) => link_descriptor(link),
                Value::String(key) if !key.is_empty() => {
                    let url = storage
                        .as_ref()
                        .map(|s| super::file_url::browser_url(key, &s.url(key), viewer))
                        .unwrap_or_default();
                    match known.get(key.as_str()) {
                        Some((filename, mime, size)) => {
                            descriptor(key, filename, mime, *size, &url, None)
                        }
                        None => {
                            let filename = key.rsplit('/').next().unwrap_or(key).to_string();
                            let mime = guess_mime(&filename);
                            descriptor(key, &filename, mime, None, &url, None)
                        }
                    }
                }
                _ => Value::Null,
            };
        }
    }
}

/// `key -> (filename, content_type, size)` for the keys `umbral-storage` tracks.
async fn tracked(keys: &[String]) -> HashMap<String, (String, String, Option<u64>)> {
    let mut out = HashMap::new();
    if keys.is_empty() {
        return out;
    }
    let Some((_, meta)) = find_model("media_file") else {
        return out;
    };
    let columns = ["key", "filename", "content_type", "size"].map(String::from);
    match DynQuerySet::for_meta(&meta)
        .select_cols(&columns)
        .filter_in_strings("key", keys)
        .fetch_as_strings()
        .await
    {
        Ok(rows) => {
            for row in rows {
                let (Some(key), Some(filename), Some(mime)) =
                    (row.get("key"), row.get("filename"), row.get("content_type"))
                else {
                    continue;
                };
                let size = row.get("size").and_then(|s| s.parse::<u64>().ok());
                out.insert(key.clone(), (filename.clone(), mime.clone(), size));
            }
        }
        Err(e) => tracing::warn!(
            error = %e,
            "umbral-admin: api upload: could not read media_file; files are described from their keys"
        ),
    }
    out
}

// ---------------------------------------------------------------------------
// POST /api/uploads
// ---------------------------------------------------------------------------

/// `POST /api/uploads`: store one image for an editor to embed, answering
/// `{ key, url, filename, mime, size, width, height }`.
///
/// Staff only, CSRF-checked, multipart with one file part named `file`. It takes
/// images (the editor's use) up to the default size; a file field of a record is
/// written through the record's own endpoint instead, which knows that field's
/// limits.
pub(crate) async fn upload(headers: HeaderMap, body: Bytes) -> Result<Response, ApiError> {
    csrf::verify(&headers)?;
    let user = gate::staff(&headers).await?;
    let content_type = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !is_multipart(content_type) {
        return Err(ApiError::BadRequest(
            "An upload is multipart/form-data with one file part named `file`.".to_string(),
        ));
    }
    let cap = (DEFAULT_MAX_SIZE as usize).saturating_add(JSON_ALLOWANCE);
    let form = parse_multipart_capped(content_type, body, cap)
        .await
        .map_err(multipart_error)?;
    let Some(part) = form.files.into_iter().find(|f| f.field_name == "file") else {
        return Err(invalid_file("Send the image as the part named `file`."));
    };
    let rules = Rules {
        max_size: DEFAULT_MAX_SIZE,
        accept: IMAGE_TYPES.iter().map(|t| (*t).to_string()).collect(),
    };
    let mime = check(&rules, &part).map_err(|message| invalid_file(&message))?;
    let checked = vec![Checked {
        field: "file".to_string(),
        filename: part
            .filename
            .clone()
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "upload".to_string()),
        mime,
        bytes: part.bytes,
    }];
    let stored = store(checked, &user.id.to_string()).await?;
    let file = stored.first().ok_or(ApiError::Internal)?;
    Ok((StatusCode::CREATED, Json(stored_descriptor(file, user.id))).into_response())
}

fn invalid_file(message: &str) -> ApiError {
    let mut fields = BTreeMap::new();
    fields.insert("file".to_string(), vec![message.to_string()]);
    ApiError::Validation {
        fields,
        non_field: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str, content_type: &str, bytes: &[u8]) -> FilePart {
        FilePart {
            field_name: name.to_string(),
            filename: Some("a.bin".to_string()),
            content_type: Some(content_type.to_string()),
            bytes: bytes.to_vec(),
        }
    }

    /// A PNG signature plus an IHDR chunk saying 640 by 480.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0]);
        b
    }

    #[test]
    fn sizes_read_as_people_say_them() {
        assert_eq!(human_size(10 * 1024 * 1024), "10 MB");
        assert_eq!(human_size(1536 * 1024), "1.5 MB");
        assert_eq!(human_size(512 * 1024), "512 KB");
        assert_eq!(human_size(1), "1 KB");
    }

    #[test]
    fn accept_takes_exact_types_and_families_and_empty_takes_anything() {
        let list = |items: &[&str]| items.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert!(accepts(&[], "application/zip"));
        assert!(accepts(&list(&["image/png"]), "image/png"));
        assert!(!accepts(&list(&["image/png"]), "image/jpeg"));
        assert!(accepts(&list(&["image/*"]), "image/webp"));
        assert!(!accepts(&list(&["image/*"]), "application/pdf"));
        assert!(accepts(&list(&["IMAGE/PNG"]), "image/png"));
    }

    #[test]
    fn a_type_reads_as_its_short_name() {
        assert_eq!(type_label("image/png"), "PNG");
        assert_eq!(type_label("image/svg+xml"), "SVG");
        assert_eq!(type_label("application/pdf"), "PDF");
        assert_eq!(type_label("image/*"), "any image");
        assert_eq!(type_label("application/zip"), "application/zip");
    }

    #[test]
    fn a_file_is_checked_for_size_type_and_what_it_claims_to_be() {
        let rules = Rules {
            max_size: 100,
            accept: vec!["image/png".to_string(), "image/jpeg".to_string()],
        };
        let real = png(2, 3);
        assert_eq!(
            check(&rules, &part("f", "image/png", &real)),
            Ok("image/png".to_string())
        );
        assert_eq!(
            check(&rules, &part("f", "image/png", &[])),
            Err("The file is empty.".to_string())
        );
        let too_big = vec![0u8; 101];
        assert_eq!(
            check(&rules, &part("f", "image/png", &too_big)),
            Err("The file is larger than 1 KB.".to_string())
        );
        assert_eq!(
            check(&rules, &part("f", "application/pdf", &real)),
            Err("This file type is not allowed. Accepted: PNG, JPEG.".to_string())
        );
        // A script that says it is a PNG is not one.
        assert_eq!(
            check(
                &rules,
                &part("f", "image/png", b"<script>alert(1)</script>")
            ),
            Err("This file does not look like a PNG.".to_string())
        );
        // A real PNG that says it is a JPEG is not accepted either.
        assert_eq!(
            check(&rules, &part("f", "image/jpeg", &real)),
            Err("This file does not look like a JPEG.".to_string())
        );
    }

    #[test]
    fn an_svg_must_start_as_markup() {
        let rules = Rules {
            max_size: 1000,
            accept: vec![],
        };
        assert!(check(&rules, &part("f", "image/svg+xml", b"  <svg/>")).is_ok());
        assert_eq!(
            check(&rules, &part("f", "image/svg+xml", b"not markup")),
            Err("This file does not look like an SVG.".to_string())
        );
    }

    #[test]
    fn an_image_size_is_read_from_the_header() {
        assert_eq!(image_size(&png(640, 480)), Some((640, 480)));
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[0x20, 0x01, 0xF0, 0x00]);
        assert_eq!(image_size(&gif), Some((288, 240)));
        // SOI, an APP0 segment of length 4, then SOF0: 8-bit, 120 high, 160 wide.
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00,
            0x78, 0x00, 0xA0, 0x01, 0x01, 0x11, 0x00,
        ];
        assert_eq!(image_size(&jpeg), Some((160, 120)));
        assert_eq!(image_size(b"plain text, not an image"), None);
    }

    #[test]
    fn a_file_with_no_tracking_row_is_described_from_its_key() {
        let d = descriptor(
            "2026/12/ab12-report.pdf",
            "ab12-report.pdf",
            guess_mime("ab12-report.pdf"),
            None,
            "/media/2026/12/ab12-report.pdf",
            None,
        );
        assert_eq!(d["preview_kind"], "pdf");
        assert_eq!(d["mime"], "application/pdf");
        assert!(d["size"].is_null());
        assert!(d["width"].is_null());
    }
}
