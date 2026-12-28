//! Derive and attribute macros for umbral: `#[derive(Model)]`, `#[task]`, etc.
//!
//! Do not depend on this crate directly. Use the `umbral` facade, which
//! re-exports the derives so user code only ever imports `umbral`.
//!
//! Status: M3 ships `#[derive(Model)]` this milestone; more derives land
//! as their milestones do. See `docs/specs/04-orm-model-and-fields.md`
//! for the target shape. What M2's hand-written `impl Model for Post`
//! looks like is exactly what the derive emits.
//!
//! # Examples
//!
//! The minimum-viable derive. A struct of plain fields turns into a real
//! `Model` impl: table name from the snake_case of the struct, one
//! `FieldSpec` per field.
//!
//! ```
//! use umbral::orm::Model;
//!
//! #[derive(Debug, sqlx::FromRow, umbral::orm::Model)]
//! struct Comment {
//!     id: i64,
//!     body: String,
//! }
//!
//! fn main() {
//!     // The derive emits the TABLE constant from the snake_case struct name.
//!     assert_eq!(<Comment as Model>::TABLE, "comment");
//!     assert_eq!(Comment::FIELDS.len(), 2);
//! }
//! ```
//!
//! The sibling column module and the `objects()` entry point. The derive
//! emits a module named after the table, with one typed column constant
//! per field, and an inherent `objects()` returning a `Manager<Self>`.
//!
//! ```
//! use umbral::orm::Model;
//!
//! #[derive(Debug, sqlx::FromRow, umbral::orm::Model)]
//! struct Comment {
//!     id: i64,
//!     body: String,
//! }
//!
//! fn main() {
//!     // The derive emits a sibling `comment` module with typed column
//!     // constants used in predicates.
//!     let _predicate = comment::BODY.eq("hello");
//!
//!     // It also emits `Comment::objects()` returning a `Manager<Comment>`.
//!     // Constructing a Manager doesn't touch the database.
//!     let _manager = Comment::objects();
//! }
//! ```
//!
//! Nullable handling. `Option<chrono::DateTime<chrono::Utc>>` becomes a
//! `NullableDateTimeCol`, which is the only column type exposing
//! `is_null` / `is_not_null`. The mapping is one-to-one with the field
//! type catalogue in spec 04.
//!
//! ```
//! use umbral::orm::Model;
//!
//! #[derive(Debug, sqlx::FromRow, umbral::orm::Model)]
//! struct Article {
//!     id: i64,
//!     title: String,
//!     body: String,
//!     published_at: Option<chrono::DateTime<chrono::Utc>>,
//! }
//!
//! fn main() {
//!     // The Option<DateTime<Utc>> field becomes a NullableDateTimeCol so
//!     // is_null / is_not_null are available in predicates.
//!     let _draft_predicate = article::PUBLISHED_AT.is_null();
//!     assert_eq!(<Article as Model>::TABLE, "article");
//! }
//! ```

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Field, Fields, GenericArgument, ItemFn, PathArguments, ReturnType, Type,
    TypePath, parse_macro_input,
};
use umbral_casing::to_snake_case;

/// Generate `impl Model` for a struct.
///
/// Emits the trait impl, the sibling column module, and an inherent
/// `objects()` entry point. The emitted shape matches M2's hand-written
/// `impl Model for Post` in `umbral-core::orm::post`, but uses `::umbral`
/// facade paths so the derive works from any user crate.
///
/// Key rules:
///
/// - The struct must declare a primary-key field — either named `id`,
///   explicitly marked `#[umbral(primary_key)]` (supporting `i32`, `i64`,
///   `String`, `uuid::Uuid`, or a custom `PrimaryKey`), or inherited via
///   a `#[derive(ModelBase)]` base.
/// - Supported field types include signed/small unsigned ints, `f32`/`f64`,
///   `bool`, `String`, `chrono` date/time types, `uuid::Uuid`, `Vec<u8>`,
///   `serde_json::Value`, Postgres-only types (`Vec<T>`, `IpNetwork`,
///   `MacAddress`, `Decimal`, `BigDecimal`, PostGIS `Geometry`), `Option<T>`,
///   and relation wrappers (`ForeignKey<T>`, `OneToOne<T>`, `M2M<T>`,
///   `ReverseSet<T>`).
/// - Struct-level `#[umbral(...)]` attributes include `table`, `plugin`,
///   `display`, `str`, `icon`, `database`, `singleton`, `soft_delete`,
///   `audited`, `internal`, `admin_create`, `view`, `materialized_view`,
///   `unique_together`, `indexes`, and `ordering`. Field-level attributes cover `primary_key`, `max_length`,
///   `index`, `unique`, `default`, `choices`, `on_delete`, `on_update`,
///   `noform`, `noedit`, `nolink`, `privileged`, `private`, `secret`, `signal_skip`,
///   `auto_now`, `auto_now_add`, `auto_uuid`, `auto_user`, `auto_user_add`,
///   and more. Foreign derive attributes (`#[serde(...)]`, `#[sqlx(...)]`, …)
///   are ignored.
#[proc_macro_derive(Model, attributes(umbral))]
pub fn derive_model(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_model(input, EmitMode::Model)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// `#[derive(ModelBase)]` — a reusable group of model fields (the Django
/// abstract-base-model pattern). The base declares shared columns once,
/// with the full `#[umbral(...)]` attribute set; a model embeds it via a
/// `#[umbral(flatten)]` field and inherits those columns as if inline.
///
/// Emits an `impl ModelBase` carrying the base's `FieldSpec`s, its PK
/// column name/type, and a PK getter — everything the embedding model's
/// `#[derive(Model)]` needs to splice the base in.
#[proc_macro_derive(ModelBase, attributes(umbral))]
pub fn derive_model_base(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_model(input, EmitMode::Base)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Which impl `expand_model` emits: a full `Model` (the default) or just
/// the `ModelBase` impl for a reusable, embeddable field group. Both
/// share the entire field-parsing loop so a base supports the exact same
/// `#[umbral(...)]` attribute set as a model.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EmitMode {
    Model,
    Base,
}

/// `#[derive(New)]` — generate a partial "insert shape" companion struct
/// `<Model>New` that OMITS the fields the ORM manages on write, so a caller
/// constructs a row by naming ONLY the data it must supply — Django's
/// `Model.objects.create(name=…)` at the type level (gaps4 #88).
///
/// Omitted (and filled with `Default::default()` in the generated `From`, which
/// the typed write path then overwrites on insert):
/// - an **autoincrement** primary key (an integer `id` / `#[umbral(primary_key)]`
///   field); a user-supplied PK (`String`/`Uuid` without `auto_uuid`) stays,
/// - `#[umbral(auto_now_add | auto_now | auto_uuid | auto_user_add | auto_user)]`,
/// - relation fields that own no column: `M2M<T>`, `ReverseSet<T>`, `OneToOne<T>`.
///
/// Everything else — scalar columns and `ForeignKey<T>` (the caller must set the
/// link) — is kept. Emits `From<<Model>New> for <Model>`, so with the
/// `impl Into<T>` arguments on `create` / `get_or_create` / `update_or_create`,
/// `Model::objects().create(<Model>New { … })` just works.
///
/// Opt-in and additive: a model without `#[derive(New)]` is untouched. Not yet
/// supported on `#[model(base = …)]` / `#[umbral(flatten)]` models (a clear
/// compile error points here).
#[proc_macro_derive(New, attributes(umbral))]
pub fn derive_new(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_new(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_new(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let struct_name = &input.ident;
    reject_reserved_model_name(struct_name)?;
    let new_name = format_ident!("{}New", struct_name);
    let vis = &input.vis;

    let fields = match &input.data {
        syn::Data::Struct(syn::DataStruct {
            fields: syn::Fields::Named(f),
            ..
        }) => &f.named,
        _ => {
            return Err(syn::Error::new_spanned(
                struct_name,
                "#[derive(New)] only works on structs with named fields",
            ));
        }
    };

    // PK resolution mirrors the Model derive: an explicit `#[umbral(primary_key)]`
    // wins, else the field literally named `id`.
    let mut pk_ident: Option<&syn::Ident> = None;
    for f in fields.iter() {
        if parse_umbral_field_attr(&f.attrs)?.primary_key {
            pk_ident = f.ident.as_ref();
            break;
        }
    }
    if pk_ident.is_none() {
        pk_ident = fields
            .iter()
            .find(|f| f.ident.as_ref().is_some_and(|i| i == "id"))
            .and_then(|f| f.ident.as_ref());
    }

    let mut new_fields = Vec::new(); // `vis name: ty` for kept fields
    let mut from_inits = Vec::new(); // `name: n.name` or `name: Default::default()`

    for field in fields.iter() {
        let ident = field.ident.as_ref().unwrap();
        let ty = &field.ty;
        let field_vis = &field.vis;
        let attr = parse_umbral_field_attr(&field.attrs)?;

        if attr.flatten {
            return Err(syn::Error::new_spanned(
                field,
                "#[derive(New)] does not yet support `#[umbral(flatten)]` / \
                 `#[model(base = …)]` models — construct the based model directly \
                 with `..Default::default()` for now (gaps4 #88; multi-base is #89)",
            ));
        }

        let (kind, _) = classify_model_field(field);
        let is_pk = pk_ident.is_some_and(|p| p == ident);
        let is_autoincrement_pk = is_pk
            && matches!(
                kind,
                FieldKind::SmallInt | FieldKind::Integer | FieldKind::BigInt
            );
        let is_relation_only = matches!(
            kind,
            FieldKind::Many2Many(_) | FieldKind::ReverseSet(_) | FieldKind::OneToOne(_)
        );
        let omit = is_autoincrement_pk
            || is_relation_only
            || attr.auto_now_add
            || attr.auto_now
            || attr.auto_uuid
            || attr.auto_user_add
            || attr.auto_user;

        if omit {
            from_inits.push(quote! { #ident: ::core::default::Default::default() });
        } else {
            new_fields.push(quote! { #field_vis #ident: #ty });
            from_inits.push(quote! { #ident: n.#ident });
        }
    }

    Ok(quote! {
        #[derive(Debug, Clone)]
        #vis struct #new_name {
            #(#new_fields,)*
        }

        impl ::core::convert::From<#new_name> for #struct_name {
            fn from(n: #new_name) -> Self {
                Self {
                    #(#from_inits,)*
                }
            }
        }
    })
}

/// `mixin_cols!(Model: Base1, Base2)` — generate the typed column consts
/// for a model's `#[umbral(flatten)]`-inherited base fields, bound to the
/// model (gaps5 #105). Emits `impl Model { … }` carrying, per base
/// column, a `pub const NAME: <Col>Col<Model>` — so `Model::CREATED_AT`
/// works in `filter` / `order_by`, exactly like a model's own field const.
///
/// The consts come from a `macro_rules!` the `#[derive(ModelBase)]` on the
/// base emitted. That macro is `#[macro_export]` (crate root), so a base
/// in the same crate is referenced unqualified; a base in another crate
/// must be spelled with its crate (`mixin_cols!(Model: their_crate::Base)`)
/// so the macro resolves.
#[proc_macro]
pub fn mixin_cols(input: TokenStream) -> TokenStream {
    let parsed = parse_macro_input!(input as MixinCols);
    let model = &parsed.model;
    let invocations = parsed.bases.iter().map(|base| {
        let macro_path = base_cols_macro_path(base);
        quote! { #macro_path!(#model); }
    });
    quote! {
        impl #model {
            #(#invocations)*
        }
    }
    .into()
}

/// `#[model(base = TimeStamped)]` — embed a `#[derive(ModelBase)]` base as
/// REAL, top-level fields, so a based model reads and writes flat: `country.id`
/// and `country.created_at`, never `country.base.id` (gaps4 #62). A single
/// `#[model(base = …)]` replaces the old three-attribute incantation
/// (`#[umbral(flatten)] #[serde(flatten)] #[sqlx(flatten)]` on a nested field —
/// gaps4 #64), and the base's typed column consts (`Country::CREATED_AT`) come
/// for free with no hand-written `mixin_cols!` line (gaps4 #67).
///
/// # Ordering: this MUST sit ABOVE the `#[derive(...)]` line
///
/// Attribute macros on an item expand top-to-bottom, so `#[model(base = …)]`
/// has to run *before* `#[derive(Model, …)]` sees the struct — it splices the
/// base's fields in first, then hands the now-flat struct to the derives. Write
/// it above the derive line, exactly like `serde_with::serde_as`:
///
/// ```ignore
/// #[model(base = TimeStamped)]
/// #[derive(Debug, Clone, serde::Serialize, serde::Deserialize, sqlx::FromRow, umbral::orm::Model)]
/// #[umbral(table = "country")]
/// pub struct Country {
///     pub name: String,
/// }
/// ```
///
/// # How it works
///
/// The macro does almost nothing itself: it repackages the untouched struct
/// tokens as the argument to `__umbral_base_fields_<Base>!`, a companion
/// `macro_rules!` the base's own `#[derive(ModelBase)]` exported. That macro
/// pattern-matches `struct $name { $fields }` and re-emits the struct with the
/// base's real field declarations inlined ahead of the user's own, then
/// auto-invokes the base's `mixin_cols!`. The result is an ordinary flat struct
/// with an ordinary `#[derive(Model, …)]` — the derive's existing `flatten_bases`
/// path never triggers, so this is purely additive and coexists with the old
/// `#[umbral(flatten)]` mechanism.
///
/// # Multiple bases (gaps4 #89)
///
/// `#[model(base = A, B, …)]` composes several bases: their fields splice in as
/// flat, native fields in declaration order (A's, then B's, then the model's
/// own). A naive nesting `A!{ B!{ struct } }` can't work — a macro's arguments
/// aren't pre-expanded, so `A`'s matcher would see B's unexpanded invocation
/// rather than a struct. Instead each base companion macro carries `@compose`
/// arms that re-invoke the NEXT base's macro (drawn from a queue this attribute
/// seeds) after prepending its own fields; the last (queue-empty) emits the flat
/// struct. Single-base still uses the direct splice arm unchanged.
#[proc_macro_attribute]
pub fn model(attr: TokenStream, item: TokenStream) -> TokenStream {
    let args = match syn::parse::<ModelAttrArgs>(attr) {
        Ok(a) => a,
        Err(e) => return e.to_compile_error().into(),
    };
    let item2: TokenStream2 = item.into();

    // Cheap ordering safety net (see doc above). The tokens below
    // `#[model(...)]` should carry a `#[derive(..., Model)]`. If a
    // well-formed struct parses but names no `Model` derive, the most
    // likely cause is `#[model(...)]` written BELOW the derive line, or the
    // derive omitted entirely — turn that into a clear message rather than a
    // downstream "no primary key" / trait-bound error.
    if !derives_mention_model(&item2) {
        let msg = "`#[model(base = ...)]` found no `#[derive(..., Model)]` on the struct \
                   below it. `#[model(...)]` must be written ABOVE `#[derive(...)]` \
                   (attribute macros expand top-to-bottom and this one has to run first) — \
                   check the attribute order. (If you use a renamed import such as \
                   `use umbral::orm::Model as Mdl;`, this heuristic can't see it — spell the \
                   derive `Model` or ignore this note.)";
        return syn::Error::new(proc_macro2::Span::call_site(), msg)
            .to_compile_error()
            .into();
    }

    // gaps4 #89: single base uses the direct splice arm (unchanged); N bases use
    // the continuation-passing `@compose` arms so each base's fields are spliced
    // in turn — a nested `A!{ B!{…} }` can't work (macro args aren't
    // pre-expanded), so each base re-invokes the NEXT from a queue and the last
    // (queue-empty) emits the flat struct, in declaration order.
    if args.bases.len() == 1 {
        let macro_path = base_fields_macro_path(&args.bases[0]);
        return quote! { #macro_path! { #item2 } }.into();
    }
    // Nest so the FIRST-declared base ends up first in the struct: the outermost
    // call is the LAST base, and it re-invokes the remaining bases in reverse
    // (each `@compose` arm PREPENDS its own fields), so the innermost is the
    // first-declared base and emits the final struct.
    let (last, rest) = args.bases.split_last().expect("len >= 2 checked above");
    let outer = base_fields_macro_path(last);
    let queue: Vec<TokenStream2> = rest
        .iter()
        .rev()
        .map(|b| {
            let p = base_fields_macro_path(b);
            quote! { [ #p ! ] }
        })
        .collect();
    quote! { #outer! { @compose q[ #(#queue)* ] #item2 } }.into()
}

/// Parsed form of `#[model(base = A)]` or `#[model(base = A, B, …)]` — one or
/// more `#[derive(ModelBase)]` bases spliced in as flat, native fields.
struct ModelAttrArgs {
    bases: Vec<syn::TypePath>,
}

impl syn::parse::Parse for ModelAttrArgs {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let key: syn::Ident = input.parse().map_err(|_| {
            syn::Error::new(
                input.span(),
                "expected `#[model(base = <Base>)]` — one or more `#[derive(ModelBase)]` bases",
            )
        })?;
        if key != "base" {
            return Err(syn::Error::new(
                key.span(),
                format!(
                    "unknown `#[model(...)]` argument `{key}`; expected `base = <Base>` \
                     (or `base = A, B, …` for several)"
                ),
            ));
        }
        input.parse::<syn::Token![=]>()?;
        // A comma-separated list of base type paths: `A` or `A, B, C`.
        let mut bases = vec![input.parse::<syn::TypePath>()?];
        while input.peek(syn::Token![,]) {
            input.parse::<syn::Token![,]>()?;
            if input.is_empty() {
                break; // tolerate a trailing comma
            }
            bases.push(input.parse::<syn::TypePath>()?);
        }
        if !input.is_empty() {
            return Err(syn::Error::new(
                input.span(),
                "`#[model(base = …)]` expects one base or a comma-separated list \
                 (`base = A, B`) — unexpected trailing tokens",
            ));
        }
        Ok(ModelAttrArgs { bases })
    }
}

/// Best-effort check that the struct below `#[model(base = …)]` carries a
/// `#[derive(..., Model)]`. Returns `true` (don't block) when the tokens
/// don't parse as a struct — the downstream expansion will surface any real
/// error. Only a well-formed struct with no `Model`-naming derive returns
/// `false`, driving the ordering-hint error in `model`.
fn derives_mention_model(item: &TokenStream2) -> bool {
    let Ok(di) = syn::parse2::<DeriveInput>(item.clone()) else {
        return true;
    };
    for attr in &di.attrs {
        if attr.path().is_ident("derive") {
            let mut found = false;
            let _ = attr.parse_nested_meta(|meta| {
                if meta
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "Model")
                {
                    found = true;
                }
                Ok(())
            });
            if found {
                return true;
            }
        }
    }
    false
}

/// Parsed form of `mixin_cols!(Model: Base1, Base2 [+ …])`.
struct MixinCols {
    model: syn::Type,
    bases: Vec<syn::TypePath>,
}

impl syn::parse::Parse for MixinCols {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let model: syn::Type = input.parse()?;
        input.parse::<syn::Token![:]>()?;
        let mut bases = Vec::new();
        loop {
            bases.push(input.parse::<syn::TypePath>()?);
            if input.peek(syn::Token![,]) {
                input.parse::<syn::Token![,]>()?;
            } else if input.peek(syn::Token![+]) {
                input.parse::<syn::Token![+]>()?;
            } else {
                break;
            }
            if input.is_empty() {
                break;
            }
        }
        Ok(MixinCols { model, bases })
    }
}

/// Path to the `__umbral_base_cols_<Base>` macro the base's `ModelBase`
/// derive emitted. `#[macro_export]` places it at the base crate's ROOT
/// (not the base's module), so: a base named with a leading foreign-crate
/// segment resolves as `<crate>::__umbral_base_cols_<Base>`; a same-crate
/// base (bare, or `crate::`/`self::`/`super::`-prefixed) resolves
/// unqualified.
fn base_cols_macro_path(base: &syn::TypePath) -> TokenStream2 {
    base_companion_macro_path(base, "__umbral_base_cols_")
}

/// Path to the `__umbral_base_fields_<Base>` macro the base's `ModelBase`
/// derive emits (gaps4 #62/#64/#67) — the sibling of the `__umbral_base_cols_`
/// resolver, sharing the identical same-crate/cross-crate spelling rule.
fn base_fields_macro_path(base: &syn::TypePath) -> TokenStream2 {
    base_companion_macro_path(base, "__umbral_base_fields_")
}

/// Shared same-crate/cross-crate resolver for a base's `#[macro_export]`
/// companion macros (`__umbral_base_cols_<Base>`, `__umbral_base_fields_
/// <Base>`). `#[macro_export]` hoists the macro to the base crate's ROOT,
/// so a base named with a leading foreign-crate segment resolves as
/// `<crate>::<prefix><Base>`; a same-crate base (bare, or `crate::` /
/// `self::` / `super::`-prefixed) resolves unqualified.
fn base_companion_macro_path(base: &syn::TypePath, prefix: &str) -> TokenStream2 {
    let segs = &base.path.segments;
    let last = segs.last().expect("a type path has at least one segment");
    let macro_ident = format_ident!("{}{}", prefix, last.ident);
    let first = &segs.first().unwrap().ident;
    let leading_is_crate = matches!(
        first.to_string().as_str(),
        "crate" | "self" | "super" | "Self"
    );
    if segs.len() > 1 && !leading_is_crate {
        quote! { #first::#macro_ident }
    } else {
        quote! { #macro_ident }
    }
}

/// Parse the struct-level `#[umbral(...)]` attribute. M3.1 ships
/// `table = "..."` to override the default snake_case-of-struct-name
/// table name. Gap 30 adds `plugin = "..."` so a plugin-owned model
/// opts into a `<plugin>_<table>` namespaced table name, preventing
/// collisions when two plugins each declare a model with the same
/// struct name (e.g. two `Post` models from different plugins).
/// Gap 44 adds `display = "..."` (human-readable label for the admin
/// sidebar) and `icon = "..."` (Lucide icon slug).
///
/// Precedence: `table` > `plugin` > bare snake_case. An explicit
/// `table = "..."` always wins regardless of whether `plugin = "..."`
/// is also present.
struct UmbralStructAttr {
    table: Option<String>,
    plugin: Option<String>,
    display: Option<String>,
    /// `#[umbral(str = "{a} {b}")]` — the per-INSTANCE display template
    /// (Django's `__str__`): a format string whose `{field}` placeholders are
    /// substituted with a row's values to produce a human label. Distinct from
    /// `display`, which is the model's human NAME (verbose_name).
    str_template: Option<String>,
    icon: Option<String>,
    database: Option<String>,
    /// `#[umbral(singleton)]` — single-row model marker.
    /// Closes BUG-9 from bugs/tests/testBugs.md.
    singleton: bool,
    /// Feature #72 — `#[umbral(soft_delete)]`. Set when the model
    /// opts into soft-delete semantics. Emitted as
    /// `Model::SOFT_DELETE = true`; the framework's QuerySet /
    /// Manager paths read this const to inject `WHERE deleted_at
    /// IS NULL` and rewrite delete operations as updates. The
    /// user must declare `pub deleted_at: Option<DateTime<Utc>>`
    /// on the struct themselves (derive macros can't add fields).
    soft_delete: bool,
    /// gaps3 #54 — `#[umbral(audited)]`. Every write to this model records an
    /// `umbral_audit` row: who, when, which row, and which fields changed.
    audited: bool,
    /// gaps8 #31 — `#[umbral(internal)]`. Framework / infrastructure state that
    /// a generic data API (REST) must not serve unless the operator opts in.
    /// Emitted as `Model::INTERNAL = true`.
    internal: bool,
    /// gaps8 #91 — `#[umbral(admin_create = false)]`. Records of this model are
    /// created by the framework, so the admin refuses to create them. Defaults to
    /// `true`. Emitted as `Model::ADMIN_CREATE`.
    admin_create: bool,
    /// gaps8 #18 — `#[umbral(audited(scope = "club_id"))]`. Optional column
    /// name copied into `umbral_audit.scope` on every audited write.
    audit_scope_field: Option<String>,
    /// features #73 — `#[umbral(view = "SELECT ...")]` /
    /// `#[umbral(materialized_view = "SELECT ...")]`. The model is backed by a
    /// database VIEW: the migration engine emits `CREATE [MATERIALIZED] VIEW` and
    /// every write path rejects it as read-only.
    view: Option<String>,
    materialized: bool,
    /// `#[umbral(unique_together = [["a", "b"], ["c"]])]` — composite
    /// UNIQUE constraints. Each inner array names a constraint over the
    /// listed column names. Closes BUG-6.
    unique_together: Vec<Vec<String>>,
    /// `#[umbral(indexes = [["a", "b"], ["status"]])]` — multi-column
    /// indexes (single-column already covered by field-level
    /// `#[umbral(index)]`). Closes BUG-7.
    indexes: Vec<Vec<String>>,
    /// `#[umbral(ordering = ["-published_at", "id"])]` — default
    /// `ORDER BY`. A leading `-` flips the direction to DESC.
    /// Closes BUG-8. Stored as `(column, direction)` pairs.
    ordering: Vec<(String, bool)>,
}

/// Field-level `#[umbral(...)]` attribute parsed from a struct field.
#[derive(Default)]
struct UmbralFieldAttr {
    /// `#[umbral(cidr)]` — on an `IpNetwork` / `Option<IpNetwork>` field,
    /// classify the column as `SqlType::Cidr` (CIDR) instead of the
    /// default `SqlType::Inet` (INET). No-ops on any other field type.
    /// Closes the derive-reachable half of gaps2 #70.
    cidr: bool,
    /// `#[umbral(macaddr)]` — explicit marker for a `mac_address::
    /// MacAddress` / `Option<…>` field. The type already auto-detects to
    /// MACADDR, so this is a no-op confirmation attribute that documents
    /// intent at the field; it never changes a non-MacAddr field. gaps2 #70.
    macaddr: bool,
    /// `#[umbral(xml)]` — on a `String` / `Option<String>` field, declare
    /// it as a Postgres `XML` column instead of `Text`. gaps2 #70.
    xml: bool,
    /// `#[umbral(ltree)]` — on a `String` / `Option<String>` field,
    /// declare it as a Postgres `LTREE` column. gaps2 #70.
    ltree: bool,
    /// `#[umbral(bit)]` — on a `String` / `Option<String>` field, declare
    /// it as a Postgres `BIT VARYING` column. gaps2 #70.
    bit: bool,
    /// `#[umbral(geometry = "point")]` — a PostGIS `geometry(<kind>, <srid>)`
    /// column. The value is the subtype (`point`, `polygon`, …, or `geometry`
    /// for the unconstrained base type). gaps5 #22.
    geometry: Option<String>,
    /// `#[umbral(geography = "point")]` — a PostGIS `geography` column (metres,
    /// spheroidal). Mutually exclusive with `geometry`. gaps5 #22.
    geography: Option<String>,
    /// `#[umbral(srid = 4326)]` — the SRID for a spatial column. Defaults to
    /// 4326 (WGS84) when omitted.
    srid: Option<i32>,
    /// `#[umbral(precision = N)]` — total significant digits for a
    /// `rust_decimal::Decimal` column, rendering `numeric(N, scale)` instead of
    /// the default `numeric(19, 4)`. gaps5 (decimal dimensions).
    precision: Option<u16>,
    /// `#[umbral(scale = M)]` — digits after the decimal point. Defaults to 0
    /// when `precision` is given without it.
    scale: Option<u16>,
    /// `#[umbral(noform)]` — never show on any form.
    noform: bool,
    /// `#[umbral(signal_skip)]` — strip this field from ORM signal payloads
    /// (audit_2 core-app-config #10). Keeps password hashes / tokens / PII out
    /// of the `pre/post_save`/`delete`/`update` payloads that fan out to every
    /// subscriber (an audit-log subscriber would otherwise copy them to logs).
    signal_skip: bool,
    /// `#[umbral(privileged)]` — server-managed/privileged field: the untrusted
    /// JSON write path strips it unless the caller authorizes it via
    /// `DynQuerySet::allow_privileged`. Default-deny mass-assignment guard for
    /// `is_superuser`/ownership FKs (audit_2 H3). Still shown on admin forms
    /// (skipped by `#[derive(Form)]`).
    privileged: bool,

    /// `#[umbral(private)]` — confidential, but legitimately viewable by SOME callers.
    /// Stripped from every serialized response unless the read explicitly unlocks it via
    /// `DynQuerySet::allow_private`. The read-path twin of `privileged`.
    private: bool,

    /// `#[umbral(secret)]` — must never be serialized to a client, by anyone, ever. There
    /// is deliberately no unlock. `Masked<T>` fields get this automatically.
    secret: bool,
    /// `#[umbral(db_constraint = false)]` — keep the FK logical (column +
    /// `fk_target`) but emit no physical `FOREIGN KEY ... REFERENCES`
    /// constraint. Disables the physical FK constraint.
    /// Required for an FK whose target lives on a different database
    /// (a DB constraint can't span databases); the boot guard in
    /// `App::build` rejects an un-opted-out cross-DB FK. Defaults to
    /// `true` (emit the constraint). gaps2 #22.
    db_constraint: bool,
    /// `#[umbral(noedit)]` — a value supplied once, when the record is created, and
    /// shown read-only on the edit form afterwards (an account's `email` or
    /// `username`). See `Column::noedit`.
    noedit: bool,
    /// `#[umbral(nolink)]` — a `FileField` / `ImageField` that takes an upload only:
    /// a link written to it is refused. See `Column::nolink`.
    nolink: bool,
    /// `#[umbral(primary_key)]` — explicitly nominate this field as the
    /// model's primary key. Used when the PK field isn't named `id`
    /// (the macro's historical convention). Example: a `Permission`
    /// model keyed by a string codename uses
    /// `#[umbral(primary_key)] pub codename: String` instead of
    /// `pub id: String`.
    primary_key: bool,
    /// `#[umbral(no_reverse)]` — suppress the Gap-30 reverse-FK
    /// accessor (`<child>_set` on the parent type) for this FK.
    /// Required when the FK target is defined in another crate
    /// (e.g. `ForeignKey<AuthUser>` from `umbral-auth`), because
    /// Rust's orphan rules forbid emitting an inherent `impl
    /// AuthUser { ... }` from the child's crate. Without this
    /// opt-out, the Model derive produces an E0116. No-ops on
    /// non-FK fields and on `Option<ForeignKey<_>>` (nullable FKs
    /// already skip reverse-set generation).
    no_reverse: bool,
    /// `#[umbral(string)]` — display-string marker. The admin's
    /// default `list_display` falls back to this field when the model
    /// has no explicit `list_display` config, so the table shows a
    /// human label instead of every column. Only meaningful on
    /// `String`-typed fields.
    is_string_repr: bool,
    /// Model-level presentation / query metadata markers (gaps4 #95).
    /// Each aggregates this field's column name into a struct-level const
    /// (`Model::LIST_DISPLAY` / `SEARCH_FIELDS` / `LIST_FILTER` /
    /// `INLINE_EDIT_FIELDS` / `READONLY_FIELDS`) so any plugin — admin, rest —
    /// reads the model's declared display+query intent from one place.
    /// `#[umbral(list_display)]`.
    list_display: bool,
    /// `#[umbral(search)]`.
    search: bool,
    /// `#[umbral(list_filter)]`.
    list_filter: bool,
    /// `#[umbral(inline_edit)]`.
    inline_edit: bool,
    /// `#[umbral(readonly)]` — render read-only in forms (distinct from
    /// `noedit`, which is a form-render detail; this feeds the model's
    /// declared `READONLY_FIELDS` metadata that plugins read).
    readonly: bool,
    /// `#[umbral(max_length = N)]` — soft limit. The admin truncates
    /// the value at this many characters in `list_display` so a long
    /// body doesn't blow out a column. `0` means no truncation.
    max_length: u32,
    /// `#[umbral(choices)]` — the field's type implements
    /// [`umbral::orm::ChoiceField`]. The Model derive emits the field
    /// as `SqlType::Text` and pulls the variant list from the trait
    /// at derive time. Stored as `Some(TypeTokens)` for the choices
    /// type when set, so the emitted FieldSpec can reference
    /// `<T as ChoiceField>::VALUES`.
    choices_ty: Option<proc_macro2::TokenStream>,
    /// `#[umbral(default = "...")]` — SQL `DEFAULT` clause for this
    /// column. Accepts a string literal; the migration engine emits
    /// it verbatim on `CREATE TABLE` and `ALTER TABLE ADD COLUMN`.
    /// `None` means no default.
    default: Option<String>,
    /// `#[umbral(unique)]` — emit a column-level `UNIQUE` constraint
    /// at `CREATE TABLE` time. Closes gap #65. v1 scope: new
    /// tables only; toggling on an existing column doesn't auto-
    /// migrate (the diff engine watches type and nullable, not
    /// constraint flags).
    unique: bool,
    /// `#[umbral(on_delete = "cascade" | "restrict" | "set_null" |
    /// "no_action")]` — emit `ON DELETE <action>` in the
    /// `REFERENCES ...` tail. FK columns only. Closes gap #68.
    /// Stored as the lowercase string supplied; the FieldSpec
    /// emitter parses it into `umbral::orm::FkAction` at codegen
    /// time and rejects unknown values with a compile error.
    on_delete: Option<String>,
    /// `#[umbral(on_update = "...")]` — emit `ON UPDATE <action>`.
    /// Same vocabulary as `on_delete`.
    on_update: Option<String>,
    /// `#[umbral(index)]` — single-column index. Closes BUG-4 from
    /// bugs/tests/testBugs.md.
    index: bool,
    /// `#[umbral(auto_now_add)]` — populate with `Utc::now()` on
    /// create. Closes BUG-5 from bugs/tests/testBugs.md.
    auto_now_add: bool,
    /// `#[umbral(auto_uuid)]` — generate a fresh `Uuid::new_v4()` on
    /// create when the field is omitted / nil (a public opaque id).
    auto_uuid: bool,
    /// `#[umbral(auto_user_add)]` — stamp the authenticated caller's id on
    /// INSERT only (the row's author). Nothing is magic about the column's
    /// *name*: a plain `created_by` field with no attribute is left alone.
    auto_user_add: bool,
    /// `#[umbral(auto_user)]` — stamp the authenticated caller's id on every
    /// write (who touched it last).
    auto_user: bool,
    /// `#[umbral(auto_now)]` — populate with `Utc::now()` on every
    /// write. Closes BUG-5.
    auto_now: bool,
    /// `#[umbral(trim)]` — strip surrounding whitespace on the dynamic
    /// write path. String columns only (gaps3 #34).
    trim: bool,
    /// `#[umbral(lowercase)]` — lowercase on the dynamic write path.
    /// String columns only (gaps3 #34).
    lowercase: bool,
    /// `#[umbral(case_insensitive)]` — DB-level case-insensitive column
    /// (Postgres `citext` / SQLite `COLLATE NOCASE`). String columns only
    /// (gaps3 #35).
    case_insensitive: bool,
    /// `#[umbral(help = "...")]` — column help text. Flows to
    /// OpenAPI `description` and admin form hints. Closes
    /// playground-openapi-gaps item 5.
    help: Option<String>,
    /// `#[umbral(example = "...")]` — sample value rendered as
    /// OpenAPI `example`. Closes playground-openapi-gaps item 6.
    example: Option<String>,
    /// `#[umbral(widget = "markdown" | "rte" | "textarea" | ...)]` —
    /// presentation hint for form renderers (admin + plugins).
    /// Metadata only; no DB effect. features.md #4.
    widget: Option<String>,
    /// `#[umbral(backend = "postgres")]` — restrict this field to a
    /// specific backend (or several). The boot system check fails
    /// when the active backend isn't in the list. Closes IMP-5
    /// from `bugs/tests/testBugs.md`. Accept multiple via repeat:
    /// `#[umbral(backend = "postgres"), umbral(backend = "mysql")]`.
    backends: Vec<String>,
    /// `#[umbral(min = N)]` — numeric lower bound. Closes IMP-3.
    min: Option<i64>,
    /// `#[umbral(max = N)]` — numeric upper bound. Closes IMP-3.
    max: Option<i64>,
    /// `#[umbral(slug_from = "title")]` — auto-derive this column from
    /// a sibling column at write time. Gap 109. Only meaningful on
    /// `Slug` / `String` columns; the runtime in
    /// `umbral-core::orm::write` computes the slug when the column
    /// itself isn't supplied on the body, leaving explicit
    /// user-supplied slugs alone.
    slug_from: Option<String>,
    /// Gap #44 — `#[umbral(reverse_fk = "post")]` on a
    /// `ReverseSet<Comment>` field names the FK column on `Comment`
    /// that points back at this parent. The macro emits one
    /// `ReverseFkRelationSpec` entry per such field and wires
    /// `set_parent_id` / `set_fk_column` / `set_reverse_fk_resolved_json`
    /// arms so `prefetch_related("comment_set")` lights up.
    /// Required when the field type is `ReverseSet<C>`; ignored on
    /// any other field type.
    /// `#[umbral(audit = "skip" | "redact")]` — per-field audit trail privacy
    /// policy (gaps8 #19). `"skip"` omits the field from `umbral_audit.changes`;
    /// `"redact"` records `"changed"` without values.
    audit: Option<String>,
    reverse_fk: Option<String>,
    /// `#[umbral(email)]` / `#[umbral(url)]` / `#[umbral(slug)]` — declare
    /// the text format of a plain `String` field, exactly the marker the
    /// `Email` / `Url` / `Slug` newtypes emit. Same vocabulary as
    /// `#[derive(Validate)]` (gaps4 #35): the dynamic write path runs the
    /// matching validator and OpenAPI emits the format key, without
    /// retyping the field (which would break every construction site).
    text_format: Option<String>,
    /// `#[umbral(flatten)]` — the field's type is a `#[derive(ModelBase)]`
    /// struct whose columns are spliced into this model's `FIELDS` as if
    /// declared inline (the Django abstract-base-model pattern). Pair with
    /// `#[serde(flatten)]` + `#[sqlx(flatten)]` so the nested struct's
    /// values round-trip on write/read.
    flatten: bool,
}

/// Detect `#[sqlx(skip)]` on a struct field. Used by the OneToOne
/// dispatch: a `OneToOne<T>` field with `#[sqlx(skip)]` is the
/// PARENT-side back-link (no DB column); without `#[sqlx(skip)]` it
/// is the CHILD-side sugar (equivalent to `#[umbral(unique)] pub
/// <f>: ForeignKey<T>`). We can't tell from the type alone; the
/// sqlx attr is the disambiguator.
fn has_sqlx_skip(attrs: &[syn::Attribute]) -> bool {
    for attr in attrs {
        if !attr.path().is_ident("sqlx") {
            continue;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("skip") {
                found = true;
            }
            Ok(())
        });
        if found {
            return true;
        }
    }
    false
}

/// The DB column name a field maps to, honouring `#[sqlx(rename = "…")]`.
///
/// sqlx's `FromRow` derive reads a renamed field from that column, so umbral
/// must use the SAME name for `FieldSpec.name` and the generated column
/// constant — otherwise the migration would create a `foo` column while
/// `FromRow` reads `foo_id`, a silent mismatch. This also powers `inspectdb
/// --framework django`, which emits a pretty Rust field (`author`) bound to the
/// database's `author_id` column via `#[sqlx(rename = "author_id")]`.
fn sqlx_rename(attrs: &[syn::Attribute]) -> Option<String> {
    for attr in attrs {
        if !attr.path().is_ident("sqlx") {
            continue;
        }
        let mut renamed = None;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename")
                && let Ok(value) = meta.value()
                && let Ok(lit) = value.parse::<syn::LitStr>()
            {
                renamed = Some(lit.value());
            }
            Ok(())
        });
        if renamed.is_some() {
            return renamed;
        }
    }
    None
}

/// Canonical `#[derive(Model)]` field classification, shared by BOTH passes
/// over the struct's fields so the OneToOne→unique-FK rewrite can never
/// desync between them.
///
/// Returns `(kind, force_unique)`:
///  - A CHILD-side `OneToOne<T>` (no `#[sqlx(skip)]`) is sugar for
///    `#[umbral(unique)] pub <f>: ForeignKey<T>`. It is rewritten here to
///    `FieldKind::ForeignKey(T)` with `force_unique = true`, so every
///    downstream code path (column spec, hydrate arms, reverse-FK and
///    reverse-O2O accessors) treats it identically to a unique FK.
///  - A PARENT-side `OneToOne<T>` (`#[sqlx(skip)]`, the back-link with no
///    DB column) is left as `FieldKind::OneToOne(T)`, `force_unique = false`.
///  - Every other kind passes through unchanged, `force_unique = false`.
fn classify_model_field(field: &syn::Field) -> (FieldKind, bool) {
    let kind = classify_field_type(&field.ty);
    if let FieldKind::OneToOne(inner) = kind {
        if !has_sqlx_skip(&field.attrs) {
            return (FieldKind::ForeignKey(inner), true);
        }
        return (FieldKind::OneToOne(inner), false);
    }
    (kind, false)
}

fn parse_umbral_field_attr(attrs: &[syn::Attribute]) -> syn::Result<UmbralFieldAttr> {
    let mut parsed = UmbralFieldAttr {
        cidr: false,
        macaddr: false,
        xml: false,
        ltree: false,
        bit: false,
        geometry: None,
        geography: None,
        srid: None,
        precision: None,
        scale: None,
        noform: false,
        signal_skip: false,
        privileged: false,
        private: false,
        secret: false,
        db_constraint: true,
        noedit: false,
        nolink: false,
        primary_key: false,
        no_reverse: false,
        is_string_repr: false,
        list_display: false,
        search: false,
        list_filter: false,
        inline_edit: false,
        readonly: false,
        max_length: 0,
        choices_ty: None,
        default: None,
        unique: false,
        on_delete: None,
        on_update: None,
        index: false,
        auto_now_add: false,
        auto_uuid: false,
        auto_user_add: false,
        auto_user: false,
        auto_now: false,
        trim: false,
        lowercase: false,
        case_insensitive: false,
        help: None,
        example: None,
        widget: None,
        backends: Vec::new(),
        min: None,
        max: None,
        slug_from: None,
        audit: None,
        reverse_fk: None,
        text_format: None,
        flatten: false,
    };
    for attr in attrs {
        if !attr.path().is_ident("umbral") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("cidr") {
                // `#[umbral(cidr)]` — upgrade an `IpNetwork` /
                // `Option<IpNetwork>` field from INET to CIDR. The Rust
                // type stays `ipnetwork::IpNetwork`; only the SqlType
                // changes. Closes the derive-reachable half of gaps2 #70.
                parsed.cidr = true;
                Ok(())
            } else if meta.path.is_ident("macaddr") {
                // `#[umbral(macaddr)]` — explicit MACADDR marker. The
                // `mac_address::MacAddress` type already auto-detects to
                // MacAddr, so this only documents intent; the upgrade
                // step below leaves a non-MacAddr field untouched. gaps2 #70.
                parsed.macaddr = true;
                Ok(())
            } else if meta.path.is_ident("xml") {
                // `#[umbral(xml)]` — declare a String field as Postgres XML.
                parsed.xml = true;
                Ok(())
            } else if meta.path.is_ident("ltree") {
                // `#[umbral(ltree)]` — declare a String field as Postgres LTREE.
                parsed.ltree = true;
                Ok(())
            } else if meta.path.is_ident("bit") {
                // `#[umbral(bit)]` — declare a String field as Postgres BIT VARYING.
                parsed.bit = true;
                Ok(())
            } else if meta.path.is_ident("geometry") {
                // `#[umbral(geometry = "point")]` — a PostGIS geometry column.
                let lit: syn::LitStr = meta.value()?.parse()?;
                parsed.geometry = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("geography") {
                // `#[umbral(geography = "point")]` — a PostGIS geography column.
                let lit: syn::LitStr = meta.value()?.parse()?;
                parsed.geography = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("srid") {
                // `#[umbral(srid = 4326)]` — SRID for a spatial column.
                let lit: syn::LitInt = meta.value()?.parse()?;
                parsed.srid = Some(lit.base10_parse()?);
                Ok(())
            } else if meta.path.is_ident("precision") {
                // `#[umbral(precision = N)]` — numeric(N, scale) dimensions.
                let lit: syn::LitInt = meta.value()?.parse()?;
                parsed.precision = Some(lit.base10_parse()?);
                Ok(())
            } else if meta.path.is_ident("scale") {
                // `#[umbral(scale = M)]` — numeric(precision, M) dimensions.
                let lit: syn::LitInt = meta.value()?.parse()?;
                parsed.scale = Some(lit.base10_parse()?);
                Ok(())
            } else if meta.path.is_ident("noform") {
                parsed.noform = true;
                Ok(())
            } else if meta.path.is_ident("signal_skip") {
                // `#[umbral(signal_skip)]` — strip from signal payloads.
                parsed.signal_skip = true;
                Ok(())
            } else if meta.path.is_ident("private") {
                // `#[umbral(private)]` — confidential; stripped from serialized
                // output unless the reader explicitly unlocks it.
                parsed.private = true;
                Ok(())
            } else if meta.path.is_ident("secret") {
                // `#[umbral(secret)]` — never serialized. No unlock exists.
                parsed.secret = true;
                Ok(())
            } else if meta.path.is_ident("privileged") {
                // `#[umbral(privileged)]` — server-managed field; stripped from
                // the untrusted JSON write path unless explicitly authorized.
                parsed.privileged = true;
                Ok(())
            } else if meta.path.is_ident("db_constraint") {
                // `#[umbral(db_constraint = false)]` / `= true`. Bare
                // `#[umbral(db_constraint)]` reads as `true` (the
                // default), matching the `string` marker's shape.
                if let Ok(value) = meta.value() {
                    let lit: syn::LitBool = value.parse()?;
                    parsed.db_constraint = lit.value;
                } else {
                    parsed.db_constraint = true;
                }
                Ok(())
            } else if meta.path.is_ident("noedit") {
                parsed.noedit = true;
                Ok(())
            } else if meta.path.is_ident("nolink") {
                parsed.nolink = true;
                Ok(())
            } else if meta.path.is_ident("primary_key") {
                parsed.primary_key = true;
                Ok(())
            } else if meta.path.is_ident("no_reverse") {
                parsed.no_reverse = true;
                Ok(())
            } else if meta.path.is_ident("flatten") {
                // `#[umbral(flatten)]` — the field is an embedded
                // `#[derive(ModelBase)]` struct; its columns splice into
                // this model's FIELDS. Handled at the top of the field
                // loop (the field itself contributes no scalar column).
                parsed.flatten = true;
                Ok(())
            } else if meta.path.is_ident("string") {
                // Both `#[umbral(string)]` and `#[umbral(string = true)]` work.
                if let Ok(value) = meta.value() {
                    let lit: syn::LitBool = value.parse()?;
                    parsed.is_string_repr = lit.value;
                } else {
                    parsed.is_string_repr = true;
                }
                Ok(())
            } else if meta.path.is_ident("list_display") {
                // gaps4 #95 — include this column in the model's declared
                // list_display (admin table columns), in field order.
                parsed.list_display = true;
                Ok(())
            } else if meta.path.is_ident("search") {
                // gaps4 #95 — mark this column searchable (REST ?search=,
                // admin list search).
                parsed.search = true;
                Ok(())
            } else if meta.path.is_ident("list_filter") {
                // gaps4 #95 — offer this column as a list filter / facet.
                parsed.list_filter = true;
                Ok(())
            } else if meta.path.is_ident("inline_edit") {
                // gaps4 #95 — allow inline editing of this column in the list.
                parsed.inline_edit = true;
                Ok(())
            } else if meta.path.is_ident("readonly") {
                // gaps4 #95 — render this column read-only in forms.
                parsed.readonly = true;
                Ok(())
            } else if meta.path.is_ident("max_length") {
                let value = meta.value()?;
                let lit: syn::LitInt = value.parse()?;
                parsed.max_length = lit.base10_parse()?;
                Ok(())
            } else if meta.path.is_ident("choices") {
                // `#[umbral(choices)]` — marker. The Rust field type
                // is the choices enum; no explicit type token needed.
                // We stamp Some(()) here and read the *field's* Rust
                // type at the FieldSpec emission site to fill in the
                // `<T as ChoiceField>::VALUES` tokens.
                parsed.choices_ty = Some(quote!(()));
                Ok(())
            } else if meta.path.is_ident("default") {
                // `#[umbral(default = "...")]` — SQL DEFAULT clause.
                // String literal only at v1; the migration engine
                // emits the value verbatim as a quoted SQL string on
                // both CREATE TABLE and ADD COLUMN.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.default = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("unique") {
                // `#[umbral(unique)]` — marker. Emits a column-level
                // UNIQUE constraint at CREATE TABLE time. Closes
                // gap #65.
                parsed.unique = true;
                Ok(())
            } else if meta.path.is_ident("on_delete") {
                // `#[umbral(on_delete = "cascade" | "restrict" |
                // "set_null" | "no_action")]` — emit
                // `ON DELETE <action>` in the REFERENCES tail.
                // Closes gap #68.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.on_delete = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("on_update") {
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.on_update = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("index") {
                // `#[umbral(index)]` — marker. Emits a single-column
                // `CREATE INDEX idx_<table>_<column>` alongside the
                // CREATE TABLE. Skipped for PK / UNIQUE columns
                // (already indexed by the constraint).
                parsed.index = true;
                Ok(())
            } else if meta.path.is_ident("auto_user_add") {
                parsed.auto_user_add = true;
                Ok(())
            } else if meta.path.is_ident("auto_user") {
                parsed.auto_user = true;
                Ok(())
            } else if meta.path.is_ident("auto_now_add") {
                parsed.auto_now_add = true;
                Ok(())
            } else if meta.path.is_ident("auto_uuid") {
                parsed.auto_uuid = true;
                Ok(())
            } else if meta.path.is_ident("auto_now") {
                parsed.auto_now = true;
                Ok(())
            } else if meta.path.is_ident("trim") {
                parsed.trim = true;
                Ok(())
            } else if meta.path.is_ident("lowercase") {
                parsed.lowercase = true;
                Ok(())
            } else if meta.path.is_ident("case_insensitive") {
                parsed.case_insensitive = true;
                Ok(())
            } else if meta.path.is_ident("help") {
                // `#[umbral(help = "human text")]` — column
                // description string. Flows to OpenAPI
                // `description` and admin form hints.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.help = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("example") {
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.example = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("widget") {
                // `#[umbral(widget = "markdown")]` — form-renderer
                // presentation hint. Metadata only; no DB effect.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.widget = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("backend") {
                // `#[umbral(backend = "postgres")]` — restrict to
                // one backend. Repeat the attribute to add more.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.backends.push(lit.value());
                Ok(())
            } else if meta.path.is_ident("min") {
                let value = meta.value()?;
                let lit: syn::LitInt = value.parse()?;
                parsed.min = Some(lit.base10_parse()?);
                Ok(())
            } else if meta.path.is_ident("max") {
                let value = meta.value()?;
                let lit: syn::LitInt = value.parse()?;
                parsed.max = Some(lit.base10_parse()?);
                Ok(())
            } else if meta.path.is_ident("slug_from") {
                // `#[umbral(slug_from = "title")]` — auto-derive at
                // write time. Gap 109. The string is a sibling column
                // name (snake_case form, matching FieldSpec::name).
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.slug_from = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("reverse_fk") {
                // Gap #44 — `#[umbral(reverse_fk = "post")]` on a
                // `ReverseSet<Comment>` field names the FK column on
                // `Comment` that points back at this parent. Required
                // for ReverseSet fields; ignored on others.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.reverse_fk = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("audit") {
                // gaps8 #19: per-field audit privacy policy: `"skip"` omits the
                // column from `umbral_audit.changes`; `"redact"` records
                // `"changed"` without capturing before/after values.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                let mode = lit.value();
                if mode != "skip" && mode != "redact" {
                    return Err(syn::Error::new_spanned(
                        &lit,
                        "umbral: `audit` expects `\"skip\"` or `\"redact\"`",
                    ));
                }
                parsed.audit = Some(mode);
                Ok(())
            } else if meta.path.is_ident("email") {
                // gaps4 #35 — text-format markers on a plain String field,
                // same vocabulary as #[derive(Validate)]. The Email/Url/
                // Slug newtypes emit the identical marker; the attr form
                // exists so a model can adopt validation without retyping
                // the field.
                parsed.text_format = Some("email".to_string());
                Ok(())
            } else if meta.path.is_ident("url") {
                parsed.text_format = Some("url".to_string());
                Ok(())
            } else if meta.path.is_ident("slug") {
                parsed.text_format = Some("slug".to_string());
                Ok(())
            } else {
                // Unknown key. Report it with the known set so the
                // common typo case (`is_string_repr` instead of
                // `string`, an old name from an earlier doc draft, a
                // struct-level key on a field) doesn't manifest as the
                // opaque "expected `,`" parser error.
                //
                // Consume any `= value` part first so the outer parser
                // doesn't trip on `=` after we hand back control —
                // otherwise the user sees the wrong span and the wrong
                // error message.
                if let Ok(value) = meta.value() {
                    // Best-effort: parse + discard whatever comes next.
                    let _: syn::Expr = value.parse()?;
                }
                let path = meta
                    .path
                    .get_ident()
                    .map(|i| i.to_string())
                    .unwrap_or_else(|| "<unknown>".to_string());
                Err(meta.error(format!(
                    "unknown field-level umbral attribute `{path}` — known keys are \
                     `cidr`, `macaddr`, `xml`, `ltree`, `bit`, \
                     `geometry = \"...\"`, `geography = \"...\"`, `srid = N`, \
                     `precision = N`, `scale = M`, `flatten`, \
                     `noform`, `signal_skip`, `privileged`, `private`, `secret`, \
                     `db_constraint = false`, `noedit`, `nolink`, \
                     `primary_key`, `no_reverse`, \
                     `string` (or `string = true`), \
                     `list_display`, `search`, `list_filter`, `inline_edit`, `readonly`, \
                     `max_length = N`, `choices`, `default = \"...\"`, \
                     `unique`, `on_delete = \"...\"`, \
                     `on_update = \"...\"`, `index`, `auto_now`, \
                     `auto_now_add`, `auto_uuid`, `auto_user`, `auto_user_add`, `trim`, `lowercase`, \
                     `case_insensitive`, \
                     `help = \"...\"`, \
                     `example = \"...\"`, `widget = \"...\"`, \
                     `backend = \"...\"`, \
                     `min = N`, `max = N`, `slug_from = \"...\"`, \
                     `reverse_fk = \"...\"`, and the text-format markers \
                     `email`, `url`, `slug`"
                )))
            }
        })?;
    }
    Ok(parsed)
}

/// Translate the user-supplied `on_delete` / `on_update` string into
/// a path token referring to `umbral::orm::FkAction::<Variant>`.
/// `None` resolves to `NoAction` so a missing attribute is the
/// default. An unknown value or a non-FK field with the attribute
/// set produces a typed compile error at the field's span.
fn fk_action_tokens(
    value: &Option<String>,
    field_ty: &syn::Type,
    is_fk_field: bool,
    attr_name: &str,
) -> syn::Result<proc_macro2::TokenStream> {
    let Some(raw) = value else {
        return Ok(quote!(::umbral::orm::FkAction::NoAction));
    };
    if !is_fk_field {
        return Err(syn::Error::new_spanned(
            field_ty,
            format!(
                "umbral: `{attr_name}` is only meaningful on `ForeignKey<T>` / \
                 `Option<ForeignKey<T>>` fields"
            ),
        ));
    }
    let normalised = raw.to_lowercase();
    let variant_ident = match normalised.as_str() {
        "no_action" | "no action" => "NoAction",
        "cascade" => "Cascade",
        "restrict" => "Restrict",
        "set_null" | "set null" => {
            // `ON DELETE SET NULL` on a NOT NULL FK is a runtime footgun: the
            // DB tries to null the child column on parent-delete and violates
            // the NOT NULL constraint. A non-`Option<ForeignKey<T>>` field is
            // NOT NULL, so reject it at the field span instead of shipping a
            // migration that errors at delete time.
            if attr_name == "on_delete" && option_inner_type(field_ty).is_none() {
                return Err(syn::Error::new_spanned(
                    field_ty,
                    "umbral: `on_delete = \"set_null\"` requires a nullable FK — \
                     use `Option<ForeignKey<T>>`, or the DB would violate NOT NULL \
                     when the referenced row is deleted",
                ));
            }
            "SetNull"
        }
        other => {
            return Err(syn::Error::new_spanned(
                field_ty,
                format!(
                    "umbral: unknown `{attr_name}` value `{other}` — accepted: \
                     `cascade`, `restrict`, `set_null`, `no_action`"
                ),
            ));
        }
    };
    let variant = syn::Ident::new(variant_ident, proc_macro2::Span::call_site());
    Ok(quote!(::umbral::orm::FkAction::#variant))
}

/// Lower a `Vec<Vec<String>>` (e.g. `unique_together` / `indexes`)
/// into a `&'static [&'static [&'static str]]` token stream the
/// `Model` trait consts can hold without allocation. Closes BUG-6/7.
fn render_str_groups(groups: &[Vec<String>]) -> TokenStream2 {
    if groups.is_empty() {
        return quote!(&[]);
    }
    let groups_tokens = groups.iter().map(|group| {
        let lits = group.iter().map(|s| quote!(#s));
        quote! { &[#(#lits),*] as &'static [&'static str] }
    });
    quote!(&[#(#groups_tokens),*])
}

/// Read a `[ "a", "b", "c" ]` literal expression into a `Vec<String>`,
/// or accept a single bare string literal `"a"` as a one-element list.
/// `context` names the attribute for the error message so the user sees
/// e.g. "umbral: `unique_together` entries must be string literals."
/// Closes BUG-6/7/8 parser helpers.
fn parse_str_array(expr: &syn::Expr, context: &str) -> syn::Result<Vec<String>> {
    match expr {
        syn::Expr::Array(arr) => {
            let mut out = Vec::with_capacity(arr.elems.len());
            for elem in &arr.elems {
                let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(lit),
                    ..
                }) = elem
                else {
                    return Err(syn::Error::new_spanned(
                        elem,
                        format!("umbral: `{context}` entries must be string literals"),
                    ));
                };
                out.push(lit.value());
            }
            Ok(out)
        }
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(lit),
            ..
        }) => Ok(vec![lit.value()]),
        _ => Err(syn::Error::new_spanned(
            expr,
            format!("umbral: `{context}` must be a string-literal array"),
        )),
    }
}

fn parse_umbral_struct_attr(attrs: &[syn::Attribute]) -> syn::Result<UmbralStructAttr> {
    let mut parsed = UmbralStructAttr {
        table: None,
        plugin: None,
        display: None,
        str_template: None,
        icon: None,
        database: None,
        singleton: false,
        soft_delete: false,
        audited: false,
        internal: false,
        admin_create: true,
        audit_scope_field: None,
        unique_together: Vec::new(),
        indexes: Vec::new(),
        ordering: Vec::new(),
        view: None,
        materialized: false,
    };
    for attr in attrs {
        if !attr.path().is_ident("umbral") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("table") {
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.table = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("plugin") {
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.plugin = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("display") {
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.display = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("str") {
                // `#[umbral(str = "{first_name} {last_name}")]` — the
                // per-instance display template (Django's `__str__`). `{field}`
                // placeholders are substituted with a row's values wherever the
                // framework needs a human label (admin FK chips, list column,
                // page titles). Distinct from `display` (the model's name).
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.str_template = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("icon") {
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.icon = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("database") {
                // `#[umbral(database = "analytics")]` — pin this model
                // to a specific pool alias when the app registers
                // more than one via `AppBuilder::database(...)`. Wins
                // over the owning plugin's `Plugin::database()`.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.database = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("singleton") {
                // `#[umbral(singleton)]` — single-row marker. Closes
                // BUG-9. The admin reads `Model::SINGLETON` to
                // redirect list view to the row's edit page and to
                // hide the "+ New" button.
                parsed.singleton = true;
                Ok(())
            } else if meta.path.is_ident("audited") {
                parsed.audited = true;
                // gaps8 #18: accept both bare `#[umbral(audited)]` and
                // `#[umbral(audited(scope = "club_id"))]`.
                if meta.input.peek(syn::token::Paren) {
                    meta.parse_nested_meta(|nested| {
                        if nested.path.is_ident("scope") {
                            let val = nested.value()?;
                            let lit: syn::LitStr = val.parse()?;
                            parsed.audit_scope_field = Some(lit.value());
                            Ok(())
                        } else {
                            Err(nested.error(
                                "umbral: `audited(...)` accepts only `scope = \"<column>\"`",
                            ))
                        }
                    })?;
                }
                Ok(())
            } else if meta.path.is_ident("view") {
                // features #73 — `#[umbral(view = "SELECT ...")]`. The body is an
                // opaque string; the framework never parses it. What it DOES do is
                // scan it for the names of tables it knows about, to order the
                // CREATE VIEW after them.
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.view = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("internal") {
                // gaps8 #31 — default-exposure marker for framework tables. A
                // bare flag, like `singleton`: a value (`internal = false`) would
                // only invite the question "why write it at all".
                parsed.internal = true;
                Ok(())
            } else if meta.path.is_ident("admin_create") {
                // gaps8 #91 — `admin_create = false` marks a table the framework owns:
                // the admin may list, edit and delete its rows but never create one.
                // Unlike `internal` this takes a value, because the default is `true`.
                let value = meta.value()?;
                let lit: syn::LitBool = value.parse()?;
                parsed.admin_create = lit.value;
                Ok(())
            } else if meta.path.is_ident("materialized_view") {
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                parsed.view = Some(lit.value());
                parsed.materialized = true;
                Ok(())
            } else if meta.path.is_ident("soft_delete") {
                // Feature #72 — soft-delete marker. The user MUST
                // also declare `pub deleted_at:
                // Option<DateTime<Utc>>` on the struct (derive
                // macros can't add fields). The framework reads
                // `Model::SOFT_DELETE` to inject
                // `WHERE deleted_at IS NULL` on QuerySet terminals
                // and to rewrite delete() as an UPDATE.
                parsed.soft_delete = true;
                Ok(())
            } else if meta.path.is_ident("unique_together") {
                // `#[umbral(unique_together = [["a","b"], ["c"]])]`
                // — composite UNIQUE constraints. Closes BUG-6.
                let value = meta.value()?;
                let outer: syn::ExprArray = value.parse()?;
                for inner in outer.elems {
                    parsed
                        .unique_together
                        .push(parse_str_array(&inner, "unique_together")?);
                }
                Ok(())
            } else if meta.path.is_ident("indexes") {
                // `#[umbral(indexes = [["a","b"], ["c"]])]` —
                // multi-column indexes. Closes BUG-7.
                let value = meta.value()?;
                let outer: syn::ExprArray = value.parse()?;
                for inner in outer.elems {
                    parsed.indexes.push(parse_str_array(&inner, "indexes")?);
                }
                Ok(())
            } else if meta.path.is_ident("ordering") {
                // `#[umbral(ordering = ["-published_at", "id"])]` —
                // default ORDER BY. Closes BUG-8. A leading `-` on a
                // column name flips the direction to DESC.
                let value = meta.value()?;
                let outer: syn::ExprArray = value.parse()?;
                let names = parse_str_array(&syn::Expr::Array(outer), "ordering")?;
                for raw in names {
                    let (name, desc) = if let Some(stripped) = raw.strip_prefix('-') {
                        (stripped.to_string(), true)
                    } else {
                        (raw, false)
                    };
                    parsed.ordering.push((name, desc));
                }
                Ok(())
            } else {
                Err(meta.error(
                    "umbral::Model derive accepts struct-level `table = \"...\"`, `plugin = \"...\"`, \
                     `display = \"...\"`, `str = \"{field} …\"`, `icon = \"...\"`, `database = \"...\"`, `singleton`, `soft_delete`, `audited`, `internal`, `admin_create = false`, \
                     `view = \"SELECT ...\"`, `materialized_view = \"SELECT ...\"`, \
                     `unique_together = [[...]]`, `indexes = [[...]]`, `ordering = [\"-col\", \"col\"]` \
                     (field-level attributes such as `max_length`, `index`, `default`, `choices`, `on_delete`, `noform`, `noedit`, `nolink` belong on individual fields)",
                ))
            }
        })?;
    }
    Ok(parsed)
}

/// Top-level expansion: parse the input, validate the shape, emit the
/// three pieces (trait impl, inherent `objects`, sibling column module).
///
/// Errors here are user-facing (wrong struct shape, missing `id`). Per-
/// field errors are produced inside the field loop and woven into the
/// output so the user sees every problem at once rather than fixing one,
/// recompiling, and discovering the next.
/// Rust strict, reserved, and path/special keywords (gaps7 #66 / MACROS-3).
const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "try", "typeof", "unsized", "virtual", "yield", "gen", "union",
];

fn is_rust_keyword(name: &str) -> bool {
    RUST_KEYWORDS.contains(&name)
}

/// Strip a leading `r#` raw-ident prefix for building derived identifiers
/// (e.g. `r#type` -> `"type"` so `format_ident!("{}_set", raw_stripped)` never
/// panics inside `quote`).
fn strip_raw_ident(s: &str) -> &str {
    s.strip_prefix("r#").unwrap_or(s)
}

/// Reject model names whose struct name or derived snake_case module name
/// collides with a Rust keyword or special path word (`self`, `Self`, `super`,
/// `crate`, `match`, `type`, `mod`, ...) — avoids invalid `pub mod match` and
/// raw-ident leakage across URLs, SQL tables, and generated modules (gaps7 #66).
fn reject_reserved_model_name(struct_name: &syn::Ident) -> syn::Result<()> {
    let name_str = struct_name.to_string();
    let raw = strip_raw_ident(&name_str);
    let snake = to_snake_case(raw);
    if is_rust_keyword(raw) || is_rust_keyword(&snake) {
        return Err(syn::Error::new_spanned(
            struct_name,
            format!(
                "model name `{struct_name}` collides with Rust reserved/special keyword `{snake}` — \
                 rename the struct (e.g. `{struct_name}Record`)"
            ),
        ));
    }
    Ok(())
}

fn expand_model(input: DeriveInput, mode: EmitMode) -> syn::Result<TokenStream2> {
    let struct_name = &input.ident;
    reject_reserved_model_name(struct_name)?;
    // The generated column-token module inherits the model's visibility so its
    // `pub const FIELD` tokens aren't "more public than" a non-`pub` model
    // (`clippy::private_interfaces`). A `pub` model → `pub mod` (unchanged); a
    // private test fixture → a private module whose consts are reachable only
    // where the model is.
    let struct_vis = &input.vis;

    // Only named-field structs are valid models. Enums, unions, tuple
    // structs, and unit structs all fail with the same message so the
    // user knows the shape M3 expects.
    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => &named.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    struct_name,
                    "umbral::Model can only be derived on structs with named fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                struct_name,
                "umbral::Model can only be derived on structs with named fields",
            ));
        }
    };

    // Primary-key field detection:
    //   1. First-match: any field carrying `#[umbral(primary_key)]`.
    //      The explicit marker lets a model name its PK something
    //      domain-specific — e.g. `Permission` with
    //      `#[umbral(primary_key)] pub codename: String`.
    //   2. Fallback: a field literally named `id`. The historical
    //      default, kept so existing models compile unchanged.
    //
    // Either way the PK type (the field's Rust type) isn't validated
    // here: any type implementing `umbral::orm::PrimaryKey` works. The
    // trait ships impls for every Rust integer width, `uuid::Uuid`,
    // and `String`; user crates can add their own with
    // `impl PrimaryKey for MyId {}`.
    //
    // The `PrimaryKey` associated type echoes the user-written field
    // type verbatim so user crate paths (`uuid::Uuid`, `::uuid::Uuid`,
    // bare `Uuid`) round-trip unchanged through the emitted tokens.
    let explicit_pk = fields
        .iter()
        .find(|f| match parse_umbral_field_attr(&f.attrs) {
            Ok(attrs) => attrs.primary_key,
            Err(_) => false,
        });
    let id_field = explicit_pk.or_else(|| {
        fields
            .iter()
            .find(|f| f.ident.as_ref().is_some_and(|i| i == "id"))
    });
    // PK resolution is DEFERRED until after the field loop. A model with
    // no PK field of its own can still inherit one from an embedded
    // `#[derive(ModelBase)]` (via `#[umbral(flatten)]`) — which we only
    // discover while walking the fields. And in `EmitMode::Base` a base
    // may legitimately declare no PK at all. So `id_field` stays optional
    // here; the "no PK" error (or the base fallback) is decided below.
    //
    // The id field's type isn't validated: any type implementing
    // `umbral::orm::PrimaryKey` works (every integer width, `uuid::Uuid`,
    // `String`, or a user newtype). The trait bound on `Model::PrimaryKey`
    // rejects a non-conforming type with a real Rust diagnostic.
    let pk_field_name: Option<&syn::Ident> = id_field.and_then(|f| f.ident.as_ref());
    let pk_ty_tokens: Option<&syn::Type> = id_field.map(|f| &f.ty);

    // The default table name is snake_case of the struct name. Two opt-in
    // attribute keys change this, with explicit-table winning over plugin
    // prefix:
    //
    //   1. `#[umbral(plugin = "blog")]` — prefixes the snake_case struct
    //      name: `Post` → `"blog_post"`. Prevents table collisions when
    //      multiple plugins each ship a model with the same struct name.
    //   2. `#[umbral(table = "...")]` — explicit override, always wins.
    //      Even if `plugin` is also set, the explicit table is used.
    //
    // Built-in plugins (auth, sessions, admin, tasks) keep their existing
    // bare names and do NOT use `plugin = "..."` — their table names are
    // stable DB identifiers that existing users must not have renamed.
    let struct_attr = parse_umbral_struct_attr(&input.attrs)?;
    let bare_name = to_snake_case(&struct_name.to_string());
    // gaps2 #80g: the `#[umbral(plugin = "...")]` value is the authoritative
    // app_label (the owning plugin's name). Capture it BEFORE `struct_attr.plugin`
    // is moved into the table-name computation below. Absent attribute →
    // `"app"`, the registry's default key. umbral-permissions reads this off
    // `Model::APP_LABEL` to build collision-free permission codenames rather
    // than splitting the table name at the first `_`.
    let app_label_lit = struct_attr
        .plugin
        .clone()
        .unwrap_or_else(|| "app".to_string());
    let table_name = if let Some(explicit) = struct_attr.table {
        // Explicit table always wins over the plugin prefix.
        explicit
    } else if let Some(plugin_prefix) = struct_attr.plugin {
        // `"app"` is the implicit namespace for user-binary models
        // (everything registered via `App::builder().model::<T>()`).
        // Tagging a model `#[umbral(plugin = "app")]` is a no-op for
        // the prefix — the bare snake_case table name stays, so the
        // model continues to land in the "app" admin sidebar bucket
        // without forcing a destructive rename migration on existing
        // databases. Any other prefix means "this model belongs to
        // plugin <X>; prefix the table for collision-free coexistence
        // with other plugins' same-named models."
        if plugin_prefix == "app" {
            bare_name
        } else {
            format!("{}_{}", plugin_prefix, bare_name)
        }
    } else {
        bare_name
    };
    // Gap 44: DISPLAY defaults to the struct name; overridden by
    // `#[umbral(display = "...")]`. ICON defaults to `"table"`;
    // overridden by `#[umbral(icon = "...")]`.
    let display_lit = struct_attr
        .display
        .unwrap_or_else(|| struct_name.to_string());
    let str_template_tokens = match &struct_attr.str_template {
        Some(tmpl) => quote! { ::core::option::Option::Some(#tmpl) },
        None => quote! { ::core::option::Option::None },
    };
    let icon_lit = struct_attr.icon.unwrap_or_else(|| "table".to_string());
    let database_tokens = match struct_attr.database {
        Some(alias) => quote! { ::core::option::Option::Some(#alias) },
        None => quote! { ::core::option::Option::None },
    };
    let audited_lit = struct_attr.audited;
    let internal_lit = struct_attr.internal;
    let admin_create_lit = struct_attr.admin_create;
    let view_tokens = match &struct_attr.view {
        Some(sql) => quote! { ::core::option::Option::Some(#sql) },
        None => quote! { ::core::option::Option::None },
    };
    let materialized_lit = struct_attr.materialized;
    let soft_delete_lit = if struct_attr.soft_delete {
        quote!(true)
    } else {
        quote!(false)
    };
    let singleton_lit = if struct_attr.singleton {
        quote!(true)
    } else {
        quote!(false)
    };
    // BUG-6/7/8: render the struct-level attributes as `&'static [...]`
    // slices so they can sit as `Model::UNIQUE_TOGETHER` / `INDEXES` /
    // `ORDERING` associated consts. Slice-of-slices keeps `Model` Copy.
    let unique_together_tokens = render_str_groups(&struct_attr.unique_together);
    let indexes_tokens = render_str_groups(&struct_attr.indexes);
    let ordering_pairs = struct_attr
        .ordering
        .iter()
        .map(|(name, desc)| {
            let desc_lit = if *desc { quote!(true) } else { quote!(false) };
            quote! { (#name, #desc_lit) }
        })
        .collect::<Vec<_>>();
    let ordering_tokens = if ordering_pairs.is_empty() {
        quote!(&[])
    } else {
        quote!(&[#(#ordering_pairs),*])
    };

    // gaps4 #95: aggregate the per-field presentation/query markers
    // (`#[umbral(list_display|search|list_filter|inline_edit|readonly)]`) into
    // struct-level `&[&str]` consts of COLUMN names (honoring `#[sqlx(rename)]`,
    // so the arrays match what a plugin queries/renders), in field-declaration
    // order. Re-parsing the field attrs here (cheap, and done elsewhere in this
    // macro too) keeps this self-contained instead of threading five vectors
    // through the main field loop.
    let mut list_display_cols: Vec<String> = Vec::new();
    let mut search_cols: Vec<String> = Vec::new();
    let mut list_filter_cols: Vec<String> = Vec::new();
    let mut inline_edit_cols: Vec<String> = Vec::new();
    let mut readonly_cols: Vec<String> = Vec::new();
    for field in fields.iter() {
        let Some(ident) = field.ident.as_ref() else {
            continue;
        };
        let col = sqlx_rename(&field.attrs).unwrap_or_else(|| ident.to_string());
        let fa = parse_umbral_field_attr(&field.attrs).unwrap_or_default();
        if fa.list_display {
            list_display_cols.push(col.clone());
        }
        if fa.search {
            search_cols.push(col.clone());
        }
        if fa.list_filter {
            list_filter_cols.push(col.clone());
        }
        if fa.inline_edit {
            inline_edit_cols.push(col.clone());
        }
        if fa.readonly {
            readonly_cols.push(col.clone());
        }
    }
    let render_str_slice = |cols: &[String]| -> TokenStream2 {
        if cols.is_empty() {
            quote!(&[])
        } else {
            quote!(&[#(#cols),*])
        }
    };
    let list_display_tokens = render_str_slice(&list_display_cols);
    let search_fields_tokens = render_str_slice(&search_cols);
    let list_filter_tokens = render_str_slice(&list_filter_cols);
    let inline_edit_tokens = render_str_slice(&inline_edit_cols);
    let readonly_tokens = render_str_slice(&readonly_cols);

    // The sibling column module's identifier is always snake_case of
    // the struct name (the user-facing path is `<snake_struct>::FIELD`).
    // Leaving it untouched keeps existing user code working when a
    // table-name override lands.
    let module_name = format_ident!("{}", to_snake_case(&struct_name.to_string()));

    // Field-spec entries for the trait's FIELDS const, and column-const
    // declarations for the sibling module. Built side by side so the
    // declaration order matches between the two.
    let mut field_specs: Vec<TokenStream2> = Vec::new();
    let mut column_consts: Vec<TokenStream2> = Vec::new();
    // gaps2 #38: associated-const aliases (`Model::COL`) mirroring each
    // `column_consts` entry (`module::COL`). Emitted in an `impl Struct {}`.
    let mut assoc_consts: Vec<TokenStream2> = Vec::new();
    let mut m2m_specs: Vec<TokenStream2> = Vec::new();
    // Gap #44 — one entry per `ReverseSet<C>` field. Emitted as
    // `Model::REVERSE_FK_RELATIONS` so the prefetch_related dispatch
    // can look them up at terminal time.
    let mut reverse_fk_specs: Vec<TokenStream2> = Vec::new();
    // OneToOne — same collector trio as ReverseSet but emits to
    // ONE_TO_ONE_RELATIONS, set_m2m_parent_ids (parent_id only —
    // no fk_column, that's resolved at runtime), and
    // set_one_to_one_resolved_json.
    let mut one_to_one_specs: Vec<TokenStream2> = Vec::new();
    let mut one_to_one_parent_arms: Vec<TokenStream2> = Vec::new();
    let mut one_to_one_resolved_arms: Vec<TokenStream2> = Vec::new();
    // Arms for the macro-emitted `set_m2m_parent_ids` body: each
    // calls `set_parent_id(__pk)` + `set_fk_column("<fk_col>")` on
    // one ReverseSet field, so the slot knows which children to
    // associate with itself.
    let mut reverse_fk_parent_arms: Vec<TokenStream2> = Vec::new();
    // Match arms for the per-field
    // `HydrateRelated::set_reverse_fk_resolved_json` body.
    let mut reverse_fk_resolved_arms: Vec<TokenStream2> = Vec::new();
    // Heavy-relations epic, Task 2b — one entry per declared `ReverseSet<C>`
    // field: (field ident, child type, fk column). Drives a cache-aware
    // INHERENT `fn <field>(&self) -> QuerySet<C>` emitted alongside
    // `Model::objects()` below, so `post.comment_set()` serves the field's
    // own `.prefetch_related("comment_set")` cache with zero further
    // queries. This is DISTINCT from (and takes priority over, by Rust's
    // inherent-over-trait method resolution) the always-queries trait
    // accessor `reverse_fk_impls` emits on the FK's target type from the
    // CHILD's own derive expansion — that one has no visibility into
    // whether the parent declared a matching `ReverseSet` field at all.
    let mut reverse_set_field_accessors: Vec<(syn::Ident, syn::Type, String)> = Vec::new();

    // Embedded `#[umbral(flatten)]` bases, in declaration order. Each
    // entry records how many of the model's OWN column specs preceded it
    // (so the base's columns can be spliced back into `FIELDS` at the
    // right position), the base's type, and the flatten field's ident
    // (used to read the base's PK when the PK lives on the base).
    let mut flatten_bases: Vec<(usize, syn::Type, syn::Ident)> = Vec::new();

    for field in fields.iter() {
        let field_name = field.ident.as_ref().unwrap();
        let field_name_str = field_name.to_string();
        // The DB column name: the Rust field name, unless `#[sqlx(rename)]`
        // remaps it (which `FromRow` honours, so the migration + column const
        // must match). `field_name_str` stays the Rust-facing identity (const
        // name, serde/relation keys); `column_name_str` is the SQL identity.
        let column_name_str = sqlx_rename(&field.attrs).unwrap_or_else(|| field_name_str.clone());
        // PK detection: the field this iteration is on is the PK iff it
        // matches the one `id_field` resolved above — either explicitly
        // tagged `#[umbral(primary_key)]` or named `id` as the default.
        let is_primary_key = pk_field_name.is_some_and(|pk| field_name == pk);

        // `#[umbral(flatten)]`: an embedded ModelBase. It owns no scalar
        // column of its own — its columns come from the base's
        // `BASE_FIELDS` and are spliced into `FIELDS` below. Record it and
        // skip the rest of the per-field pipeline (classify would reject
        // the struct type). Values round-trip through `#[serde(flatten)]`
        // + `#[sqlx(flatten)]` on the field, which the user declares.
        if parse_umbral_field_attr(&field.attrs)
            .map(|a| a.flatten)
            .unwrap_or(false)
        {
            flatten_bases.push((field_specs.len(), field.ty.clone(), field_name.clone()));
            continue;
        }

        // Canonical classification (see `classify_model_field`): a child-side
        // `OneToOne<T>` is already rewritten to a unique FK here, so `kind` /
        // `force_unique` are computed ONCE and reused verbatim in the second
        // pass below — the two can't drift.
        let (kind, force_unique) = classify_model_field(field);

        // BUG-16: M2M<T> fields have no column on the parent table.
        // Skip them for FIELDS/column_consts and collect them into
        // M2M_RELATIONS instead.
        if let FieldKind::Many2Many(ref inner_ty) = kind {
            // Gap #73: an `M2M<T>` field stores no column on the parent
            // table, but this derive can't inject `#[sqlx(skip)]` for the
            // SIBLING `#[derive(sqlx::FromRow)]`. Without that attribute
            // FromRow generates a decoder that reads `<field>` as a real
            // column, so the FIRST fetch fails at RUNTIME with
            // `Sqlx(ColumnNotFound("<field>"))` — it compiles clean and only
            // blows up on read. Detect the mismatch here (the derive DOES see
            // every field's full attribute list) and turn the runtime crash
            // into a spanned compile error that names the fix.
            if !has_sqlx_skip(&field.attrs) {
                let err = syn::Error::new_spanned(
                    field,
                    "an `#[umbral(m2m = ...)] M2M<T>` field needs a sibling `#[sqlx(skip)]` \
                     attribute. M2M stores no column on this table, so without `#[sqlx(skip)]` \
                     the `#[derive(sqlx::FromRow)]` decoder tries to read it as a real column \
                     and the first fetch fails at RUNTIME with `ColumnNotFound`. \
                     Add `#[sqlx(skip)]` above this field (it is the `sqlx::FromRow` derive's \
                     attribute, which any model with an `M2M` field also derives in order to \
                     be fetchable).",
                );
                field_specs.push(err.to_compile_error());
                continue;
            }
            let inner = inner_ty.as_ref();
            m2m_specs.push(quote! {
                ::umbral::orm::M2MRelationSpec {
                    field_name: #field_name_str,
                    target_table: <#inner as ::umbral::orm::Model>::TABLE,
                    target_name: <#inner as ::umbral::orm::Model>::NAME,
                }
            });
            continue;
        }

        // Gap #44: ReverseSet<C> fields also have no column on the
        // parent table. Skip from FIELDS/column_consts; collect into
        // reverse_fk_specs (plus the field ident so the hydrate /
        // set_parent_id arms can reference it later). The
        // `#[umbral(reverse_fk = "...")]` attribute is REQUIRED on
        // ReverseSet fields — without it we'd have no FK column
        // name to filter children on. Emit a compile-error if
        // missing so the failure surfaces at the right span.
        if let FieldKind::ReverseSet(ref inner_ty) = kind {
            // Gap #73: same runtime `ColumnNotFound` hazard as `M2M<T>`.
            // A `ReverseSet<C>` stores no column on the parent table, so the
            // sibling `#[derive(sqlx::FromRow)]` needs `#[sqlx(skip)]` or the
            // first fetch panics at RUNTIME. The derive can't inject the attr
            // for FromRow, so require it and fail at compile time with a
            // spanned message instead.
            if !has_sqlx_skip(&field.attrs) {
                let err = syn::Error::new_spanned(
                    field,
                    "an `#[umbral(reverse_fk = ...)] ReverseSet<C>` field needs a sibling \
                     `#[sqlx(skip)]` attribute. ReverseSet stores no column on this table, so \
                     without `#[sqlx(skip)]` the `#[derive(sqlx::FromRow)]` decoder tries to \
                     read it as a real column and the first fetch fails at RUNTIME with \
                     `ColumnNotFound`. Add `#[sqlx(skip)]` above this field (it is the \
                     `sqlx::FromRow` derive's attribute, which any model with a `ReverseSet` \
                     field also derives in order to be fetchable).",
                );
                field_specs.push(err.to_compile_error());
                continue;
            }
            let inner = inner_ty.as_ref();
            let field_attr = match parse_umbral_field_attr(&field.attrs) {
                Ok(a) => a,
                Err(e) => {
                    field_specs.push(e.to_compile_error());
                    continue;
                }
            };
            let Some(fk_col) = field_attr.reverse_fk.as_ref() else {
                let err = syn::Error::new_spanned(
                    field,
                    "ReverseSet<C> fields require `#[umbral(reverse_fk = \"<fk_column>\")]` \
                     naming the FK column on the child model that points back at this parent",
                );
                field_specs.push(err.to_compile_error());
                continue;
            };
            reverse_fk_specs.push(quote! {
                ::umbral::orm::ReverseFkRelationSpec {
                    field_name: #field_name_str,
                    target_table: <#inner as ::umbral::orm::Model>::TABLE,
                    target_name: <#inner as ::umbral::orm::Model>::NAME,
                    fk_column: #fk_col,
                    soft_delete: <#inner as ::umbral::orm::Model>::SOFT_DELETE,
                }
            });
            let field_ident = field.ident.as_ref().expect("named field has ident").clone();
            let fk_col_lit = fk_col.clone();
            reverse_fk_parent_arms.push(quote! {
                self.#field_ident.set_parent_id(__pk_json.clone());
                self.#field_ident.set_fk_column(#fk_col_lit);
            });
            reverse_fk_resolved_arms.push(quote! {
                #field_name_str => {
                    let mut decoded: ::std::vec::Vec<#inner> = ::std::vec::Vec::with_capacity(rows.len());
                    for row in rows {
                        // A failing row is skipped, but never silently: see
                        // `__hydrate_failed` for what the old `.ok()` hid.
                        match ::umbral::_serde::Deserialize::deserialize(&row) {
                            ::core::result::Result::Ok(c) => decoded.push(c),
                            ::core::result::Result::Err(err) => {
                                ::umbral::orm::__hydrate_failed(
                                    <#struct_name as ::umbral::orm::Model>::NAME,
                                    #field_name_str,
                                    &err,
                                );
                            }
                        }
                    }
                    self.#field_ident.__set_resolved(decoded);
                }
            });
            reverse_set_field_accessors.push((field_ident.clone(), inner.clone(), fk_col.clone()));
            continue;
        }

        // OneToOne<T> dispatch:
        //  - With `#[sqlx(skip)]`: PARENT-side back-link. No DB
        //    column on this side. Hydrated by `prefetch_related`
        //    via the back-pointing UNIQUE FK on the child. This
        //    branch runs and `continue`s.
        //  - Without `#[sqlx(skip)]`: CHILD-side sugar — exactly
        //    equivalent to `#[umbral(unique)] pub <f>: ForeignKey<T>`.
        //    We do NOT enter this branch; we let the field fall
        //    through to the FK column emission path below, after
        //    flipping `field_attr.unique = true` and rewriting the
        //    classification to `FieldKind::ForeignKey(T)`. That
        //    keeps the entire downstream code path (column spec,
        //    hydrate arms, reverse-FK and reverse-O2O accessors)
        //    in ONE branch — no parallel implementation to drift.
        if let FieldKind::OneToOne(ref inner_ty) = kind
            && has_sqlx_skip(&field.attrs)
        {
            let inner = inner_ty.as_ref();
            one_to_one_specs.push(quote! {
                ::umbral::orm::OneToOneRelationSpec {
                    field_name: #field_name_str,
                    target_table: <#inner as ::umbral::orm::Model>::TABLE,
                    target_name: <#inner as ::umbral::orm::Model>::NAME,
                }
            });
            let field_ident = field.ident.as_ref().expect("named field has ident").clone();
            one_to_one_parent_arms.push(quote! {
                self.#field_ident.set_parent_id(__pk_json.clone());
            });
            one_to_one_resolved_arms.push(quote! {
                #field_name_str => {
                    let decoded: ::core::option::Option<#inner> = match row {
                        ::core::option::Option::Some(v) =>
                            ::umbral::_serde_json::from_value::<#inner>(v).ok(),
                        ::core::option::Option::None => ::core::option::Option::None,
                    };
                    // Parent-side OneToOne: `__set_resolved_opt` accepts
                    // None to mean "loaded, no matching row". The
                    // `__set_resolved(C)` variant (used by child-side
                    // FK-style hydration) would lose that bit.
                    self.#field_ident.__set_resolved_opt(decoded);
                }
            });
            continue;
        }

        // `kind` may still be upgraded below (cidr/xml/ltree/bit); the
        // OneToOne→unique-FK rewrite already happened in
        // `classify_model_field`, and `force_unique` carries its verdict.
        let mut kind = kind;

        // Parse field-level `#[umbral(noform)]` / `#[umbral(noedit)]` etc.
        let mut field_attr = match parse_umbral_field_attr(&field.attrs) {
            Ok(a) => a,
            Err(e) => {
                field_specs.push(e.to_compile_error());
                column_consts.push(e.to_compile_error());
                continue;
            }
        };
        if force_unique {
            field_attr.unique = true;
        }
        // `#[umbral(cidr)]` on an IpNetwork / Option<IpNetwork> field
        // upgrades the classification from Inet → Cidr (or
        // NullableInet → NullableCidr). No-op on any other kind.
        if field_attr.cidr {
            kind = match kind {
                FieldKind::Inet => FieldKind::Cidr,
                FieldKind::NullableInet => FieldKind::NullableCidr,
                other => other,
            };
        }
        // gaps2 #70 — text-backed Postgres types. `#[umbral(xml)]` /
        // `#[umbral(ltree)]` / `#[umbral(bit)]` upgrade a `String` /
        // `Option<String>` field from Text → the native PG column type.
        // No-op on any other kind. `#[umbral(macaddr)]` is an explicit
        // confirmation marker — the `mac_address::MacAddress` type
        // already detects to MacAddr, so the attribute only documents
        // intent and never re-classifies a non-MacAddr field.
        if field_attr.xml {
            kind = match kind {
                FieldKind::Str => FieldKind::Xml,
                FieldKind::NullableStr => FieldKind::NullableXml,
                other => other,
            };
        }
        if field_attr.ltree {
            kind = match kind {
                FieldKind::Str => FieldKind::Ltree,
                FieldKind::NullableStr => FieldKind::NullableLtree,
                other => other,
            };
        }
        if field_attr.bit {
            kind = match kind {
                FieldKind::Str => FieldKind::Bit,
                FieldKind::NullableStr => FieldKind::NullableBit,
                other => other,
            };
        }
        // `#[umbral(geometry|geography = "...", srid = N)]` — refine the spatial
        // subtype + SRID on a `gis::Geometry` field. A single field can't carry
        // both attributes; `geography` wins if (mis)declared with both, matching
        // the SqlType variant it selects.
        if field_attr.geometry.is_some() || field_attr.geography.is_some() {
            let geography = field_attr.geography.is_some();
            let modifier_attr = field_attr
                .geography
                .clone()
                .or_else(|| field_attr.geometry.clone())
                .unwrap_or_default();
            let modifier = match geom_kind_variant_name(&modifier_attr) {
                Some(m) => m.to_string(),
                None => {
                    return Err(syn::Error::new_spanned(
                        field,
                        format!(
                            "#[umbral(geometry/geography)] unknown subtype `{modifier_attr}`; \
                             expected one of point, linestring, polygon, multipoint, \
                             multilinestring, multipolygon, geometrycollection, geometry"
                        ),
                    ));
                }
            };
            let spec = GeomSpec {
                modifier,
                srid: field_attr.srid.unwrap_or(4326),
                geography,
            };
            kind = match kind {
                FieldKind::Geometry(_) => FieldKind::Geometry(spec),
                FieldKind::NullableGeometry(_) => FieldKind::NullableGeometry(spec),
                _ => {
                    return Err(syn::Error::new_spanned(
                        field,
                        "#[umbral(geometry/geography = \"...\")] is only valid on a \
                         `umbral::orm::gis::Geometry` or `Option<Geometry>` field",
                    ));
                }
            };
        }
        // `#[umbral(precision = N, scale = M)]` — refine a Decimal field to
        // caller-chosen `numeric(N, M)` dimensions. No-op on any non-decimal
        // field (the attribute is only meaningful for `rust_decimal::Decimal`).
        if let Some(precision) = field_attr.precision {
            let scale = field_attr.scale.unwrap_or(0);
            kind = match kind {
                FieldKind::Decimal => FieldKind::DecimalN(precision, scale),
                FieldKind::NullableDecimal => FieldKind::NullableDecimalN(precision, scale),
                other => other,
            };
        }
        let noform_lit = if field_attr.noform {
            quote!(true)
        } else {
            quote!(false)
        };
        let privileged_lit = if field_attr.privileged {
            quote!(true)
        } else {
            quote!(false)
        };
        let private_lit = if field_attr.private {
            quote!(true)
        } else {
            quote!(false)
        };
        // A `Masked<T>` field is encrypted at rest precisely because its plaintext must not
        // be lying around. Serializing it to a client would hand back the very thing the
        // encryption exists to protect, so it is `secret` whether or not anyone said so.
        // Opt-in secrecy fails the moment somebody forgets; this one cannot be forgotten.
        let secret_lit = if field_attr.secret || is_masked_field(&field.ty) {
            quote!(true)
        } else {
            quote!(false)
        };
        let db_constraint_lit = if field_attr.db_constraint {
            quote!(true)
        } else {
            quote!(false)
        };
        let noedit_lit = if field_attr.noedit {
            quote!(true)
        } else {
            quote!(false)
        };
        if field_attr.nolink
            && !matches!(
                kind,
                FieldKind::FileField
                    | FieldKind::NullableFileField
                    | FieldKind::ImageField
                    | FieldKind::NullableImageField
            )
        {
            return Err(syn::Error::new_spanned(
                field,
                "#[umbral(nolink)] is only valid on a `FileField`, `ImageField` or an \
                 `Option` of one: it refuses a link, and no other column takes one",
            ));
        }
        let nolink_lit = if field_attr.nolink {
            quote!(true)
        } else {
            quote!(false)
        };
        let is_string_repr_lit = if field_attr.is_string_repr {
            quote!(true)
        } else {
            quote!(false)
        };
        let max_length_lit = field_attr.max_length;
        let is_choices_field = field_attr.choices_ty.is_some();
        // The other path into "choices-shaped metadata": a field of
        // type `MultiChoice<E>` carries the same closed-set values, but
        // stores them as a CSV. Detected purely from the Rust type — no
        // attribute marker — since `MultiChoice<E>` is already
        // unambiguous.
        let is_multichoice_field = matches!(kind, FieldKind::MultiChoice(_));

        // When `#[umbral(choices)]` is set, the field's Rust type is
        // a `ChoiceField`-implementing enum. Bypass the catalogue and
        // emit `SqlType::Text`. The bind/decode round-trip is handled
        // by the user's `#[derive(Choices)]` (which emits sqlx::Type +
        // Encode + Decode treating the enum as a TEXT value).
        let (sql_ty_tokens, nullable_lit) = if is_choices_field {
            // gaps8 #21: both `T` and `Option<T>` are supported for
            // `#[umbral(choices)]`. `sqlx` provides blanket `Type`/`Encode`/
            // `Decode` impls for `Option<T>`, SQL `CHECK (col IN (...))`
            // permits NULL, and `validate_choices` skips null values.
            if option_inner_type(&field.ty).is_some() {
                (quote!(::umbral::orm::SqlType::Text), quote!(true))
            } else {
                (quote!(::umbral::orm::SqlType::Text), quote!(false))
            }
        } else {
            match kind.sql_type_tokens() {
                Some((ty, nullable)) => (ty, nullable),
                None => {
                    // `Unsupported` lands here. Emit a typed error at
                    // the field's span and keep going so the user sees
                    // every problematic field at once.
                    let err =
                        syn::Error::new_spanned(&field.ty, kind.error_message()).to_compile_error();
                    field_specs.push(err.clone());
                    column_consts.push(err);
                    continue;
                }
            }
        };

        let pk_lit = if is_primary_key {
            quote!(true)
        } else {
            quote!(false)
        };

        // For ForeignKey<T> fields, emit `fk_target: Some(<T as Model>::TABLE)`.
        // For all other fields, emit `fk_target: None`.
        let fk_target_tokens = match &kind {
            FieldKind::ForeignKey(inner_ty) => {
                quote! { Some(<#inner_ty as ::umbral::orm::Model>::TABLE) }
            }
            FieldKind::NullableForeignKey(inner_ty) => {
                quote! { Some(<#inner_ty as ::umbral::orm::Model>::TABLE) }
            }
            _ => quote! { None },
        };

        // For choices fields, emit `choices: <T as ChoiceField>::VALUES`
        // (and the matching label slice). For MultiChoice<E> fields,
        // the inner enum `E` is what implements `ChoiceField`. The
        // user's enum type is passed verbatim into the trait
        // disambiguation so user crate paths round-trip.
        let (choices_tokens, choice_labels_tokens) = if is_choices_field {
            let ty = option_inner_type(&field.ty).unwrap_or(&field.ty);
            (
                quote! { <#ty as ::umbral::orm::ChoiceField>::VALUES },
                quote! { <#ty as ::umbral::orm::ChoiceField>::LABELS },
            )
        } else if let FieldKind::MultiChoice(ref inner) = kind {
            let inner_ty = inner.as_ref();
            (
                quote! { <#inner_ty as ::umbral::orm::ChoiceField>::VALUES },
                quote! { <#inner_ty as ::umbral::orm::ChoiceField>::LABELS },
            )
        } else {
            (quote! { &[] }, quote! { &[] })
        };

        // `#[umbral(default = "...")]` lifts to a static-str default.
        // Empty string means none.
        let default_tokens = match &field_attr.default {
            Some(s) => quote! { #s },
            None => quote! { "" },
        };
        let is_multichoice_lit = if is_multichoice_field {
            quote!(true)
        } else {
            quote!(false)
        };
        let unique_lit = if field_attr.unique {
            quote!(true)
        } else {
            quote!(false)
        };
        let index_lit = if field_attr.index {
            quote!(true)
        } else {
            quote!(false)
        };
        let auto_user_add_lit = field_attr.auto_user_add;
        let auto_user_lit = field_attr.auto_user;
        let auto_now_add_lit = if field_attr.auto_now_add {
            quote!(true)
        } else {
            quote!(false)
        };
        let auto_uuid_lit = if field_attr.auto_uuid {
            quote!(true)
        } else {
            quote!(false)
        };
        let auto_now_lit = if field_attr.auto_now {
            quote!(true)
        } else {
            quote!(false)
        };
        // `#[umbral(trim)]` / `#[umbral(lowercase)]` / `#[umbral(case_insensitive)]`
        // only make sense on a plain string column (`String` / `Option<String>`).
        // On anything else — choices (would break the CHECK), xml/ltree/bit
        // (format-sensitive), numbers, timestamps — reject at compile time so the
        // mistake surfaces at the field, not as a silently-ignored attribute
        // (gaps3 #34 / #35).
        if (field_attr.trim || field_attr.lowercase || field_attr.case_insensitive)
            && !matches!(kind, FieldKind::Str | FieldKind::NullableStr)
        {
            return Err(syn::Error::new_spanned(
                field,
                "#[umbral(trim)] / #[umbral(lowercase)] / #[umbral(case_insensitive)] are only \
                 valid on `String` or `Option<String>` fields",
            ));
        }
        let trim_lit = if field_attr.trim {
            quote!(true)
        } else {
            quote!(false)
        };
        let lowercase_lit = if field_attr.lowercase {
            quote!(true)
        } else {
            quote!(false)
        };
        let case_insensitive_lit = if field_attr.case_insensitive {
            quote!(true)
        } else {
            quote!(false)
        };
        let help_tokens = match &field_attr.help {
            Some(s) => quote! { #s },
            None => quote! { "" },
        };
        let example_tokens = match &field_attr.example {
            Some(s) => quote! { #s },
            None => quote! { "" },
        };
        // Type-derived default widget. A `FileField` defaults to the
        // `"file"` widget and an `ImageField` to `"image"`, so the admin
        // (a later wave) renders a file input / image preview without the
        // model author writing `#[umbral(widget = ...)]`. An explicit
        // `#[umbral(widget = "...")]` always wins — it's checked first.
        let default_widget = match kind {
            FieldKind::FileField | FieldKind::NullableFileField => Some("file"),
            FieldKind::ImageField | FieldKind::NullableImageField => Some("image"),
            FieldKind::Masked | FieldKind::NullableMasked => Some("masked"),
            _ => None,
        };
        // A `Masked<T>` field ALWAYS carries the `"masked"` widget — it is the
        // encrypt-at-rest signal the dynamic write path keys off of (audit_2
        // core-orm C1), so an explicit `#[umbral(widget = ...)]` override must
        // NOT be able to silently disable sealing. For every other kind the
        // author's override wins over the type-derived default.
        let is_masked_kind = matches!(kind, FieldKind::Masked | FieldKind::NullableMasked);
        let widget_tokens = if is_masked_kind {
            quote! { ::core::option::Option::Some("masked") }
        } else {
            match (&field_attr.widget, default_widget) {
                (Some(s), _) => quote! { ::core::option::Option::Some(#s) },
                (None, Some(d)) => quote! { ::core::option::Option::Some(#d) },
                (None, None) => quote! { ::core::option::Option::None },
            }
        };
        let backends_tokens = if field_attr.backends.is_empty() {
            quote! { &[] }
        } else {
            let lits = field_attr.backends.iter().map(|s| quote!(#s));
            quote! { &[#(#lits),*] }
        };
        let min_tokens = match field_attr.min {
            Some(n) => {
                let lit = syn::LitInt::new(&format!("{n}_i64"), proc_macro2::Span::call_site());
                quote! { ::core::option::Option::Some(#lit) }
            }
            None => quote! { ::core::option::Option::None },
        };
        let max_tokens = match field_attr.max {
            Some(n) => {
                let lit = syn::LitInt::new(&format!("{n}_i64"), proc_macro2::Span::call_site());
                quote! { ::core::option::Option::Some(#lit) }
            }
            None => quote! { ::core::option::Option::None },
        };

        // `on_delete` / `on_update` → token paths into FkAction. An
        // unknown value (typo, unsupported variant) becomes a
        // compile error pointing at the field so the user sees the
        // wrong attribute in IDE squiggle, not a downstream
        // runtime panic.
        let is_fk_field = matches!(
            kind,
            FieldKind::ForeignKey(_) | FieldKind::NullableForeignKey(_)
        );
        let on_delete_tokens =
            match fk_action_tokens(&field_attr.on_delete, &field.ty, is_fk_field, "on_delete") {
                Ok(t) => t,
                Err(e) => {
                    field_specs.push(e.to_compile_error());
                    column_consts.push(e.to_compile_error());
                    continue;
                }
            };
        let on_update_tokens =
            match fk_action_tokens(&field_attr.on_update, &field.ty, is_fk_field, "on_update") {
                Ok(t) => t,
                Err(e) => {
                    field_specs.push(e.to_compile_error());
                    column_consts.push(e.to_compile_error());
                    continue;
                }
            };

        // BUG-11/12/13: lower validator wrapper types to a
        // `text_format` marker so downstream consumers know which
        // validator to run / which OpenAPI format key to emit. The
        // newtype wins when both are present (they can't disagree — the
        // attr on a newtype field is either redundant or a contradiction
        // the newtype's own validation already settles); the attr form
        // covers plain String fields (gaps4 #35).
        let text_format_tokens = match kind {
            FieldKind::Slug => {
                quote!(::core::option::Option::Some("slug"))
            }
            FieldKind::Email => {
                quote!(::core::option::Option::Some("email"))
            }
            FieldKind::Url => {
                quote!(::core::option::Option::Some("url"))
            }
            _ => match &field_attr.text_format {
                Some(fmt) => quote!(::core::option::Option::Some(#fmt)),
                None => quote!(::core::option::Option::None),
            },
        };

        // Gap 109: `#[umbral(slug_from = "title")]` carries through to
        // FieldSpec so the dynamic write path can auto-derive the
        // slug when the body omits the column.
        let slug_from_tokens = match &field_attr.slug_from {
            Some(s) => quote!(::core::option::Option::Some(#s)),
            None => quote!(::core::option::Option::None),
        };

        field_specs.push(quote! {
            ::umbral::orm::FieldSpec {
                name: #column_name_str,
                ty: #sql_ty_tokens,
                primary_key: #pk_lit,
                nullable: #nullable_lit,
                supported_backends: #backends_tokens,
                fk_target: #fk_target_tokens,
                noform: #noform_lit,
                privileged: #privileged_lit,
                private: #private_lit,
                secret: #secret_lit,
                db_constraint: #db_constraint_lit,
                noedit: #noedit_lit,
                nolink: #nolink_lit,
                is_string_repr: #is_string_repr_lit,
                max_length: #max_length_lit,
                choices: #choices_tokens,
                choice_labels: #choice_labels_tokens,
                default: #default_tokens,
                is_multichoice: #is_multichoice_lit,
                unique: #unique_lit,
                on_delete: #on_delete_tokens,
                on_update: #on_update_tokens,
                index: #index_lit,
                auto_now_add: #auto_now_add_lit,
                auto_uuid: #auto_uuid_lit,
                auto_user_add: #auto_user_add_lit,
                auto_user: #auto_user_lit,
                auto_now: #auto_now_lit,
                trim: #trim_lit,
                lowercase: #lowercase_lit,
                case_insensitive: #case_insensitive_lit,
                help: #help_tokens,
                example: #example_tokens,
                widget: #widget_tokens,
                min: #min_tokens,
                max: #max_tokens,
                text_format: #text_format_tokens,
                slug_from: #slug_from_tokens,
            }
        });

        if is_choices_field || is_multichoice_field {
            // Closed-set TEXT fields (single- or multi-valued) get a
            // `StrCol` (or `NullableStrCol` for `Option<Choices>`) predicate
            // constant so filter chains stay ergonomic:
            // `article::STATUS.eq("draft")`, `ticket::PRIORITY.is_null()`,
            // or `article::TAGS.contains("design")`.
            let const_ident = format_ident!(
                "{}",
                to_screaming_snake_case(strip_raw_ident(&field_name_str))
            );
            let span = field.ty.span();
            let col_ty = if is_choices_field && option_inner_type(&field.ty).is_some() {
                quote!(::umbral::orm::column::NullableStrCol)
            } else {
                quote!(::umbral::orm::column::StrCol)
            };
            column_consts.push(quote_spanned! { span =>
                pub const #const_ident: #col_ty<super::#struct_name> =
                    #col_ty::new(#column_name_str);
            });
            assoc_consts.push(quote_spanned! { span =>
                pub const #const_ident: #col_ty<Self> =
                    #module_name::#const_ident;
            });
        } else {
            let (module_const, assoc_const) = column_const_for(
                struct_name,
                &module_name,
                &field_name_str,
                &column_name_str,
                field,
                &kind,
            );
            column_consts.push(module_const);
            assoc_consts.push(assoc_const);
        }
    }

    // Collect the FK field names and their target types for the
    // HydrateRelated impl. We need (field_name_str, inner_ty) pairs for
    // each ForeignKey<U> or Option<ForeignKey<U>> field.
    let mut hydrate_arms: Vec<TokenStream2> = Vec::new();
    let mut fk_id_arms: Vec<TokenStream2> = Vec::new();
    // Fast positional row decoding (`row.try_get(idx)`) for models whose
    // struct fields map 1-to-1 to `T::FIELDS` in exact declaration order
    // (no flattened bases, no `#[sqlx(...)]` overrides, no skipped relation fields).
    let fast_decode_eligible = flatten_bases.is_empty()
        && fields.iter().all(|f| {
            !f.attrs.iter().any(|a| a.path().is_ident("sqlx"))
                && m2m_inner(&f.ty).is_none()
                && reverse_set_inner(&f.ty).is_none()
                && one_to_one_inner(&f.ty).is_none()
        });
    let fast_row_decode_impls = if fast_decode_eligible {
        let mut sqlite_ok = true;
        let mut pg_ok = true;
        let mut sqlite_inits = Vec::with_capacity(fields.len());
        let mut pg_inits = Vec::with_capacity(fields.len());
        for (idx, f) in fields.iter().enumerate() {
            let inner = option_inner_type(&f.ty).unwrap_or(&f.ty);
            if let syn::Type::Path(tp) = inner
                && let Some(seg) = tp.path.segments.last()
            {
                match seg.ident.to_string().as_str() {
                    "Decimal" | "BigDecimal" | "Geometry" | "Geography" | "Vec" | "IpNetwork"
                    | "MacAddress" | "TsVector" => sqlite_ok = false,
                    "u8" | "u16" | "u32" => pg_ok = false,
                    _ => {}
                }
            }
            if let Some(ref ident) = f.ident {
                sqlite_inits.push(quote! {
                    #ident: ::umbral::_sqlx::Row::try_get(row, #idx)?,
                });
                pg_inits.push(quote! {
                    #ident: ::umbral::_sqlx::Row::try_get(row, #idx)?,
                });
            }
        }
        let sqlite_fn = if sqlite_ok {
            quote! {
                #[inline]
                fn from_sqlite_row_indexed(
                    row: &::umbral::_sqlx::sqlite::SqliteRow,
                ) -> ::core::result::Result<Self, ::umbral::_sqlx::Error> {
                    ::core::result::Result::Ok(Self {
                        #(#sqlite_inits)*
                    })
                }
            }
        } else {
            quote! {}
        };
        let pg_fn = if pg_ok {
            quote! {
                #[inline]
                fn from_pg_row_indexed(
                    row: &::umbral::_sqlx::postgres::PgRow,
                ) -> ::core::result::Result<Self, ::umbral::_sqlx::Error> {
                    ::core::result::Result::Ok(Self {
                        #(#pg_inits)*
                    })
                }
            }
        } else {
            quote! {}
        };
        quote! {
            #sqlite_fn
            #pg_fn
        }
    } else {
        quote! {}
    };
    // Typed-prefetch arms: forward / nullable FK only. Each arm fetches its
    // target rows through the target's own FromRow impl (one batched IN
    // query) and attaches them, skipping the row→JSON→serde double decode.
    let mut prefetch_arms: Vec<TokenStream2> = Vec::new();
    // BUG-16 step 2: collect M2M field idents so the macro can emit a
    // `set_m2m_parent_ids` body that wires the parent's PK into each
    // junction-table accessor at row-decode time. BUG-16 phase 3
    // follow-up: also carry the inner child type so we can emit
    // typed `<field>_contains_any` / `<field>_union_for` helpers on
    // the parent — keeps developers from ever having to spell the
    // auto-generated junction-table name themselves.
    let mut m2m_field_idents: Vec<syn::Ident> = Vec::new();
    let mut m2m_field_children: Vec<syn::Type> = Vec::new();
    // Gap 30: collect (field_ident, parent_type) pairs from every
    // non-nullable ForeignKey field so we can emit reverse-set
    // accessors on the parent type. The token-string of the parent
    // type doubles as the disambiguation key: two FKs to the same
    // type from this Child get `<child_snake>_via_<field>_set`
    // names instead of a colliding `<child_snake>_set`.
    // (field ident, parent type, child FK column name — honours
    // `#[sqlx(rename)]`, needed so the reverse accessor can drive
    // `to_many_hop`'s `HopKind::ReverseFk` with the real SQL column).
    let mut reverse_fk_entries: Vec<(syn::Ident, syn::Type, String)> = Vec::new();
    // Cross-crate reverse-OneToOne accessor — parallel collector. Filled
    // only for `#[umbral(unique)] pub <f>: ForeignKey<Parent>` (the
    // OneToOne shape). Same trait-impl trick as reverse-FK (gap #105),
    // so `parent.<child_snake>().await? -> Option<Child>` works across
    // crates without touching the parent struct.
    // (field ident, parent type, child FK column name). The column is the
    // reverse-O2O hop's driving column, captured in the child's derive.
    let mut reverse_o2o_entries: Vec<(syn::Ident, syn::Type, String)> = Vec::new();
    for field in fields.iter() {
        let field_name = field.ident.as_ref().unwrap();
        let field_name_str = field_name.to_string();
        // Same canonical classification as the first pass: a child-side
        // `OneToOne<T>` (no `#[sqlx(skip)]`) is already rewritten to a unique
        // FK, with `force_unique` flagging it. Reusing the one helper means
        // the reverse-set + reverse-o2o accessors can never disagree with the
        // first pass about which fields are sugar FKs.
        let (kind, force_unique) = classify_model_field(field);
        // Re-parse the field attr here so we can honour `no_reverse`
        // when deciding whether to emit a Gap-30 accessor. The first
        // pass at line ~797 already validated the attrs, so a parse
        // error is impossible here — fall back to defaults to keep
        // the call infallible.
        let mut field_attr = parse_umbral_field_attr(&field.attrs).unwrap_or_default();
        if force_unique {
            field_attr.unique = true;
        }
        match &kind {
            FieldKind::Many2Many(inner_ty) => {
                m2m_field_idents.push(field_name.clone());
                m2m_field_children.push((**inner_ty).clone());
            }
            FieldKind::ForeignKey(inner_ty) => {
                if !field_attr.no_reverse {
                    let fk_col_str =
                        sqlx_rename(&field.attrs).unwrap_or_else(|| field_name_str.clone());
                    reverse_fk_entries.push((field_name.clone(), (**inner_ty).clone(), fk_col_str));
                    // A UNIQUE FK is a OneToOne in disguise — emit the
                    // ergonomic chainable `parent.<child>()` accessor in
                    // addition to `parent.<child>_set()`. The set variant
                    // still works (at most one row); the o2o variant returns
                    // a chainable `Relation<Child>` (Task 5) so a traversal
                    // can continue past the reverse O2O. Capture the child's
                    // FK column (honouring `#[sqlx(rename)]`) — the reverse
                    // hop's driving column, known here in the child's derive.
                    if field_attr.unique {
                        let o2o_fk_col =
                            sqlx_rename(&field.attrs).unwrap_or_else(|| field_name.to_string());
                        reverse_o2o_entries.push((
                            field_name.clone(),
                            (**inner_ty).clone(),
                            o2o_fk_col,
                        ));
                    }
                }
                hydrate_arms.push(quote! {
                    #field_name_str => {
                        // Borrowed deserialize (no whole-row clone) and a
                        // named warning on failure. The old
                        // `if let Ok(..) = from_value(row.clone())` dropped a
                        // failing row in silence — that silence is what hid a
                        // real Postgres bug where every timestamptz decoded
                        // to JSON null, so hydration of any related row with
                        // a datetime column failed invisibly (2026-10-14).
                        match <#inner_ty as ::umbral::_serde::Deserialize>::deserialize(row) {
                            ::core::result::Result::Ok(resolved) => {
                                self.#field_name.__set_resolved(resolved);
                            }
                            ::core::result::Result::Err(err) => {
                                ::umbral::orm::__hydrate_failed(
                                    <#struct_name as ::umbral::orm::Model>::NAME,
                                    #field_name_str,
                                    &err,
                                );
                            }
                        }
                    }
                });
                // PK lift Pass D: serialise the FK's PK through
                // serde_json directly. Returns `Option<Value>` so
                // the value carries its native shape — `Number` for
                // i64 targets, `String` for String / UUID targets.
                // No more i64-coerce-and-drop step.
                fk_id_arms.push(quote! {
                    #field_name_str => ::umbral::_serde_json::to_value(&self.#field_name.id()).ok(),
                });
                prefetch_arms.push(quote! {
                    #field_name_str => {
                        let mut ids: ::std::vec::Vec<::umbral::_serde_json::Value> =
                            ::std::vec::Vec::with_capacity(rows.len());
                        for row in rows.iter() {
                            if let ::core::result::Result::Ok(v) =
                                ::umbral::_serde_json::to_value(row.#field_name.id())
                            {
                                ids.push(v);
                            }
                        }
                        let fetched =
                            ::umbral::orm::__fetch_typed_by_pk::<#inner_ty>(&ids, pool).await?;
                        let mut by_pk: ::std::collections::HashMap<
                            ::std::string::String,
                            #inner_ty,
                        > = ::std::collections::HashMap::with_capacity(fetched.len());
                        for obj in fetched {
                            if let ::core::result::Result::Ok(pk) = ::umbral::_serde_json::to_value(
                                ::umbral::orm::Model::primary_key(&obj),
                            )
                            {
                                by_pk.insert(::umbral::orm::pk_key(&pk), obj);
                            }
                        }
                        for row in rows.iter_mut() {
                            if let ::core::result::Result::Ok(pk) =
                                ::umbral::_serde_json::to_value(row.#field_name.id())
                            {
                                // `get` + clone, not `remove`: many parents
                                // commonly share one FK (many posts, one
                                // author), and the typed fetch returns ONE
                                // decoded row per distinct PK. Cloning that
                                // row is still cheaper than the JSON path's
                                // per-parent row→JSON→serde decode.
                                if let ::core::option::Option::Some(obj) =
                                    by_pk.get(&::umbral::orm::pk_key(&pk))
                                {
                                    row.#field_name
                                        .__set_resolved(::core::clone::Clone::clone(obj));
                                }
                            }
                        }
                        ::core::result::Result::Ok(true)
                    }
                });
            }
            FieldKind::NullableForeignKey(inner_ty) => {
                hydrate_arms.push(quote! {
                    #field_name_str => {
                        if let ::core::option::Option::Some(ref mut fk_mut) = self.#field_name {
                            // Same borrowed-deserialize + named-warning
                            // contract as the non-nullable arm above.
                            match <#inner_ty as ::umbral::_serde::Deserialize>::deserialize(row) {
                                ::core::result::Result::Ok(resolved) => {
                                    fk_mut.__set_resolved(resolved);
                                }
                                ::core::result::Result::Err(err) => {
                                    ::umbral::orm::__hydrate_failed(
                                        <#struct_name as ::umbral::orm::Model>::NAME,
                                        #field_name_str,
                                        &err,
                                    );
                                }
                            }
                        }
                    }
                });
                // PK lift Pass D: see the non-null arm above for the
                // shape change. Nullable FKs absent or unset return
                // None as before; present FKs return their PK as a
                // typed JSON value.
                fk_id_arms.push(quote! {
                    #field_name_str => self.#field_name
                        .as_ref()
                        .and_then(|fk| ::umbral::_serde_json::to_value(&fk.id()).ok()),
                });
                prefetch_arms.push(quote! {
                    #field_name_str => {
                        let mut ids: ::std::vec::Vec<::umbral::_serde_json::Value> =
                            ::std::vec::Vec::with_capacity(rows.len());
                        for row in rows.iter() {
                            if let ::core::option::Option::Some(fk) = row.#field_name.as_ref() {
                                if let ::core::result::Result::Ok(v) =
                                    ::umbral::_serde_json::to_value(fk.id())
                                {
                                    ids.push(v);
                                }
                            }
                        }
                        let fetched =
                            ::umbral::orm::__fetch_typed_by_pk::<#inner_ty>(&ids, pool).await?;
                        let mut by_pk: ::std::collections::HashMap<
                            ::std::string::String,
                            #inner_ty,
                        > = ::std::collections::HashMap::with_capacity(fetched.len());
                        for obj in fetched {
                            if let ::core::result::Result::Ok(pk) = ::umbral::_serde_json::to_value(
                                ::umbral::orm::Model::primary_key(&obj),
                            )
                            {
                                by_pk.insert(::umbral::orm::pk_key(&pk), obj);
                            }
                        }
                        for row in rows.iter_mut() {
                            if let ::core::option::Option::Some(fk) = row.#field_name.as_mut() {
                                if let ::core::result::Result::Ok(pk) =
                                    ::umbral::_serde_json::to_value(fk.id())
                                {
                                    // Same shared-FK rule as the non-null arm:
                                    // one typed decode feeds every parent
                                    // that references it.
                                    if let ::core::option::Option::Some(obj) =
                                        by_pk.get(&::umbral::orm::pk_key(&pk))
                                    {
                                        fk.__set_resolved(::core::clone::Clone::clone(obj));
                                    }
                                }
                            }
                        }
                        ::core::result::Result::Ok(true)
                    }
                });
            }
            _ => {}
        }
    }

    // Sibling module name collision with the struct ident is harmless
    // because Rust's type and value namespaces are separate, but the
    // module-inception clippy lint trips when the snake_case happens to
    // equal the struct ident (e.g. a struct already named `comment`).
    // Silence it the same way `post.rs` does for parity with the M2
    // hand-written shape.
    let struct_name_str = struct_name.to_string();
    // BUG-16 phase 2: emit one `set_parent_id` + `set_junction_table`
    // pair per M2M field. The junction name follows the deterministic
    // `<parent_table>_<field_name>` convention; the migration engine
    // emits CREATE TABLE under the same name, so the two sides agree.
    // `.clone()` on __pk handles models with multiple M2M fields
    // (set_parent_id takes the PK by value).
    // Gap #44: extend the per-field block to cover ReverseSet<C>
    // slots too. The body runs once after each parent is decoded,
    // seeding `parent_id` + (for M2M) `junction_table` / (for
    // reverse-FK) `fk_column` on every relation slot.
    let set_m2m_body = if m2m_field_idents.is_empty()
        && reverse_fk_parent_arms.is_empty()
        && one_to_one_parent_arms.is_empty()
    {
        quote!({})
    } else {
        let m2m_arms = m2m_field_idents.iter().map(|ident| {
            let junction_name = format!("{}_{}", table_name, ident);
            quote! {
                self.#ident.set_parent_id(__pk.clone());
                self.#ident.set_junction_table(#junction_name);
            }
        });
        let rfk_arms = reverse_fk_parent_arms.iter();
        let o2o_arms = one_to_one_parent_arms.iter();
        // PK lift: ReverseSet slots now store the parent PK as a
        // `serde_json::Value` (`__pk_json`), so a String/Uuid-PK parent
        // can carry one. M2M and OneToOne slots still take the typed PK
        // (`__pk`, i64-bound) — lifting those is a follow-up. Each `let`
        // is emitted only when a slot kind that needs it is present, so a
        // model with only a ReverseSet field gets just `__pk_json` (no
        // unused-variable warning).
        let needs_typed_pk = !m2m_field_idents.is_empty();
        let needs_json_pk =
            !reverse_fk_parent_arms.is_empty() || !one_to_one_parent_arms.is_empty();
        let typed_pk_decl = if needs_typed_pk {
            quote! { let __pk = <Self as ::umbral::orm::Model>::primary_key(self); }
        } else {
            quote! {}
        };
        let json_pk_decl = if needs_json_pk {
            quote! {
                let __pk_json = ::umbral::_serde_json::to_value(
                    &<Self as ::umbral::orm::Model>::primary_key(self),
                )
                .unwrap_or(::umbral::_serde_json::Value::Null);
            }
        } else {
            quote! {}
        };
        quote! {{
            #typed_pk_decl
            #json_pk_decl
            #(#m2m_arms)*
            #(#rfk_arms)*
            #(#o2o_arms)*
        }}
    };

    // Form-staged M2M flush body: for each M2M field, drain its pending
    // child ids (seeded by the Form derive's validate()) and write them
    // to the junction table via the existing set_junction_dynamic
    // machinery. parent_id + junction_table were seeded by
    // set_m2m_parent_ids just before this runs in the typed create()
    // path. No M2M fields → empty body (the trait default no-ops).
    let take_pending_m2m_into_override = if m2m_field_idents.is_empty() {
        quote! {}
    } else {
        let move_arms = m2m_field_idents.iter().map(|ident| {
            quote! {
                dest.#ident.set_pending_ids(self.#ident.take_pending_ids());
            }
        });
        quote! {
            fn take_pending_m2m_into(&mut self, dest: &mut Self) {
                #(#move_arms)*
            }
        }
    };

    let write_pending_m2m_override = if m2m_field_idents.is_empty() {
        quote! {}
    } else {
        let arms = m2m_field_idents.iter().map(|ident| {
            quote! {
                {
                    let pending = self.#ident.take_pending_ids();
                    if !pending.is_empty() {
                        // PK lift: the M2M parent id is `P: PrimaryKey`
                        // (Into<sea_query::Value>), not necessarily i64.
                        // Clone it out and convert generically rather than
                        // wrapping a copied i64 in Value::BigInt.
                        if let (
                            ::core::option::Option::Some(parent_id),
                            ::core::option::Option::Some(junction),
                        ) = (
                            self.#ident.parent_id().cloned(),
                            self.#ident.junction_table(),
                        ) {
                            ::umbral::orm::set_junction_dynamic(
                                junction,
                                ::core::convert::Into::into(parent_id),
                                pending,
                                ::core::option::Option::Some(
                                    <Self as ::umbral::orm::Model>::NAME,
                                ),
                            )
                            .await
                            .map_err(::umbral::orm::write::WriteError::Sqlx)?;
                        }
                    }
                }
            }
        });
        quote! {
            fn write_pending_m2m<'a>(
                &'a mut self,
            ) -> ::std::pin::Pin<::std::boxed::Box<
                dyn ::std::future::Future<
                    Output = ::core::result::Result<(), ::umbral::orm::write::WriteError>,
                > + ::core::marker::Send + 'a,
            >> {
                ::std::boxed::Box::pin(async move {
                    #(#arms)*
                    ::core::result::Result::Ok(())
                })
            }
        }
    };

    // BUG-16 phase 3 follow-up: typed bulk-across-parents helpers
    // emitted on the parent's inherent impl. Closes the developer
    // ergonomics gap: the auto-generated junction-table name never
    // appears in user code — these macro-emitted methods derive it
    // from `<parent_table>_<field_name>` internally and pass it to
    // `M2M::<Child>::any_holds` / `holders_of_any`.
    //
    // For a field `pub permissions: M2M<Permission>` on `Group`, the
    // macro emits:
    //
    //   impl Group {
    //       pub async fn permissions_contains_any(
    //           parent_ids: &[<Self as Model>::PrimaryKey],
    //           child_pk: <Permission as Model>::PrimaryKey,
    //       ) -> Result<bool, sqlx::Error>;
    //
    //       pub async fn permissions_union_for(
    //           parent_ids: &[<Self as Model>::PrimaryKey],
    //       ) -> Result<Vec<<Permission as Model>::PrimaryKey>, sqlx::Error>;
    //
    //       pub const fn permissions_junction_table() -> &'static str;
    //   }
    //
    // The `_junction_table()` method is the escape hatch for raw
    // queries against the junction — admin chip-picker HTMX backends
    // and similar low-level integrations. Application code should
    // prefer the typed helpers and never touch the string.
    // Gap 19: per-M2M-field arm for `set_m2m_resolved_json`. For
    // `pub tags: M2M<Tag>` on this model, emit
    // `"tags" => { ... self.tags.__set_resolved(...) }`.
    let m2m_resolved_arms: Vec<TokenStream2> = m2m_field_idents
        .iter()
        .zip(m2m_field_children.iter())
        .map(|(ident, child_ty)| {
            let field_name_str = ident.to_string();
            quote! {
                #field_name_str => {
                    // Per-row failure is skipped with a named warning, never
                    // silently — the same contract as `hydrate_fk`; see
                    // `umbral::orm::__hydrate_failed`.
                    let mut parsed: ::std::vec::Vec<#child_ty> = ::std::vec::Vec::with_capacity(rows.len());
                    for r in rows {
                        match ::umbral::_serde::Deserialize::deserialize(&r) {
                            ::core::result::Result::Ok(c) => parsed.push(c),
                            ::core::result::Result::Err(err) => {
                                ::umbral::orm::__hydrate_failed(
                                    <#struct_name as ::umbral::orm::Model>::NAME,
                                    #field_name_str,
                                    &err,
                                );
                            }
                        }
                    }
                    self.#ident.__set_resolved(parsed);
                }
            }
        })
        .collect();

    let m2m_helper_methods: Vec<TokenStream2> = m2m_field_idents
        .iter()
        .zip(m2m_field_children.iter())
        .map(|(ident, child_ty)| {
            let junction_name = format!("{}_{}", table_name, ident);
            let clean_ident = strip_raw_ident(&ident.to_string()).to_string();
            let junction_fn = format_ident!("{}_junction_table", clean_ident);
            let contains_any_fn = format_ident!("{}_contains_any", clean_ident);
            let union_for_fn = format_ident!("{}_union_for", clean_ident);
            quote! {
                /// The auto-generated M2M junction table name. Exposed
                /// for low-level integrations (raw queries, custom
                /// admin pickers). Most application code should prefer
                /// the typed helpers below.
                pub const fn #junction_fn() -> &'static str {
                    #junction_name
                }

                /// "Do any of `parent_ids` hold the M2M relation to
                /// `child_pk`?" One round-trip via
                /// `SELECT 1 FROM <junction> WHERE parent_id IN (?)
                /// AND child_id = ? LIMIT 1`.
                pub async fn #contains_any_fn(
                    parent_ids: &[<Self as ::umbral::orm::Model>::PrimaryKey],
                    child_pk: <#child_ty as ::umbral::orm::Model>::PrimaryKey,
                ) -> ::core::result::Result<bool, ::umbral::_sqlx::Error> {
                    ::umbral::orm::M2M::<#child_ty, <Self as ::umbral::orm::Model>::PrimaryKey>::any_holds(
                        Self::#junction_fn(),
                        parent_ids,
                        child_pk,
                    ).await
                }

                /// "Distinct union of every child PK any of
                /// `parent_ids` holds." One round-trip via
                /// `SELECT DISTINCT child_id FROM <junction>
                /// WHERE parent_id IN (?)`.
                pub async fn #union_for_fn(
                    parent_ids: &[<Self as ::umbral::orm::Model>::PrimaryKey],
                ) -> ::core::result::Result<
                    ::std::vec::Vec<<#child_ty as ::umbral::orm::Model>::PrimaryKey>,
                    ::umbral::_sqlx::Error,
                >
                where
                    <#child_ty as ::umbral::orm::Model>::PrimaryKey:
                        for<'r> ::umbral::_sqlx::Decode<'r, ::umbral::_sqlx::Sqlite>
                        + for<'r> ::umbral::_sqlx::Decode<'r, ::umbral::_sqlx::Postgres>
                        + ::umbral::_sqlx::Type<::umbral::_sqlx::Sqlite>
                        + ::umbral::_sqlx::Type<::umbral::_sqlx::Postgres>
                        + ::core::marker::Send
                        + ::core::marker::Unpin,
                {
                    ::umbral::orm::M2M::<#child_ty, <Self as ::umbral::orm::Model>::PrimaryKey>::holders_of_any(
                        Self::#junction_fn(),
                        parent_ids,
                    ).await
                }
            }
        })
        .collect();

    // Gap 30 + Gap 105: emit reverse-FK accessors on each FK target
    // type. For every `pub author: ForeignKey<User>` on this Child,
    // emit a trait `<Child><Field>Reverse` plus an
    // `impl ... for User`. Trait-based emission sidesteps Rust's
    // orphan rule, so the accessor works even when the parent type
    // lives in another crate — the canonical case is
    // `ForeignKey<AuthUser>` from `umbral-auth` consumed by a model in
    // an app crate. The user imports the trait
    // (`use blog::PostAuthorReverse;` or `use blog::*;`) and writes
    // `user.post_set()` as a reverse accessor.
    //
    // Trait naming: `<Child><FieldPascal>Reverse`. One trait per
    // `(Child, field)` pair, scoped to this crate, so unique within
    // the consumer's namespace and never collides across plugins.
    //
    // Method naming: `<child_snake>_set` when the child has exactly
    // one FK to this parent type; `<child_snake>_via_<field>_set`
    // when the child has multiple FKs to the same parent (so two
    // `ForeignKey<User>` fields on Post emit `post_via_author_set`
    // and `post_via_reviewer_set`, both impl'd on User — no
    // method-name collision).
    //
    // Limitations:
    //  - parent's PrimaryKey type must satisfy the column-const's
    //    `.eq` bound. For i64-keyed parents (the default) this is
    //    trivially true; non-i64 PKs work too as long as the FK
    //    column's predicate constant accepts the PK type.
    //  - The opt-out `#[umbral(no_reverse)]` still works: it skips
    //    both the trait and the impl, no E0116 because we no longer
    //    emit an inherent impl on the parent.
    let child_snake = to_snake_case(&struct_name.to_string());
    // Group occurrences by the parent type's token-string so the
    // disambiguation decision is local to a single FK target.
    let mut parent_type_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for (_, parent_ty, _) in &reverse_fk_entries {
        let key = quote!(#parent_ty).to_string();
        *parent_type_counts.entry(key).or_insert(0) += 1;
    }
    let reverse_fk_impls: Vec<TokenStream2> = reverse_fk_entries
        .iter()
        .map(|(field_ident, parent_ty, fk_col)| {
            let key = quote!(#parent_ty).to_string();
            let count = parent_type_counts.get(&key).copied().unwrap_or(1);
            let clean_field = strip_raw_ident(&field_ident.to_string()).to_string();
            let accessor_name = if count > 1 {
                format_ident!("{}_via_{}_set", child_snake, clean_field)
            } else {
                format_ident!("{}_set", child_snake)
            };
            let field_pascal = to_pascal_case(&clean_field);
            let trait_name = format_ident!("{}{}Reverse", struct_name, field_pascal);
            let trait_doc = format!(
                "Reverse-FK trait emitted by `#[derive(Model)]` for `{}::{}`. \
                 Importing this trait lets callers spell `parent.{}()` to get \
                 a `QuerySet<{}>` filtered to children whose `{}` FK points at \
                 the parent. Trait-based emission (gap 105) sidesteps the \
                 orphan rule, so the accessor works even when the parent \
                 type is defined in another crate. Implemented for `{0}`, \
                 `Relation<{0}>` and `QuerySet<{0}>` (via `to_many_hop`'s \
                 `HopKind::ReverseFk`) so the accessor also composes as the \
                 LEAF of a deeper traversal — e.g. `x.a().b().{2}()` — not just \
                 object-rooted; Phase 1 supports a reverse-FK hop only as the \
                 final (leaf) hop of a chain, never an inner one.",
                struct_name, field_ident, accessor_name, struct_name, field_ident,
            );
            let hop = quote! {
                ::umbral::orm::relation::HopSpec {
                    kind: ::umbral::orm::relation::HopKind::ReverseFk,
                    from_table: <#parent_ty as ::umbral::orm::Model>::TABLE,
                    to_table: <#struct_name as ::umbral::orm::Model>::TABLE,
                    fk_column: #fk_col,
                    fk_on_from: false,
                    required: false,
                    junction: ::core::option::Option::None,
                }
            };
            quote! {
                #[doc = #trait_doc]
                pub trait #trait_name {
                    fn #accessor_name(&self) -> ::umbral::orm::QuerySet<#struct_name>;
                }
                impl #trait_name for #parent_ty {
                    fn #accessor_name(&self) -> ::umbral::orm::QuerySet<#struct_name> {
                        ::umbral::orm::relation::to_many_hop(self, #hop)
                    }
                }
                impl #trait_name for ::umbral::orm::Relation<#parent_ty> {
                    fn #accessor_name(&self) -> ::umbral::orm::QuerySet<#struct_name> {
                        ::umbral::orm::relation::to_many_hop(self, #hop)
                    }
                }
                impl #trait_name for ::umbral::orm::QuerySet<#parent_ty> {
                    fn #accessor_name(&self) -> ::umbral::orm::QuerySet<#struct_name> {
                        ::umbral::orm::relation::to_many_hop(self, #hop)
                    }
                }
            }
        })
        .collect();

    // Heavy-relations epic, Task 2b — a cache-aware INHERENT accessor for
    // each declared `ReverseSet<C>` field on THIS struct (the parent side),
    // named after the field itself. Rust resolves an inherent method ahead
    // of a trait method of the same name, so when a field is named to match
    // the `reverse_fk_impls` convention above (`<child_snake>_set`, the
    // common case), this inherent method wins the call `parent.field()` —
    // serving `.prefetch_related("field")`'s cache with zero further
    // queries — while the trait-based accessor (which has no visibility
    // into this struct's own fields) remains the always-queries fallback
    // reachable only when no ReverseSet field shadows its name.
    //
    // Ordering-safety mirrors the M2M forward accessor above: the prefetch
    // hydration (`hydrate_reverse_fk_for_field`) applies no ORDER BY, so the
    // cache is served only when the child model declares no default
    // ORDERING — otherwise a fresh query's `#inner::ORDERING` would sort
    // rows the cache never did.
    let reverse_set_accessor_methods: Vec<TokenStream2> = reverse_set_field_accessors
        .iter()
        .map(|(field_ident, inner, fk_col)| {
            let doc = format!(
                "Cache-aware reverse-FK accessor for the `{field_ident}` field. Serves \
                 the `.prefetch_related(\"{field_ident}\")`-loaded `ReverseSet` cache with \
                 zero further queries when present (and `{inner}` declares no default \
                 ordering); otherwise resolves via a fresh query, same as the \
                 auto-generated cross-crate `<child>_set()` accessor (heavy-relations \
                 epic, Task 2b).",
                field_ident = field_ident,
                inner = quote!(#inner),
            );
            let hop = quote! {
                ::umbral::orm::relation::HopSpec {
                    kind: ::umbral::orm::relation::HopKind::ReverseFk,
                    from_table: <#struct_name as ::umbral::orm::Model>::TABLE,
                    to_table: <#inner as ::umbral::orm::Model>::TABLE,
                    fk_column: #fk_col,
                    fk_on_from: false,
                    required: false,
                    junction: ::core::option::Option::None,
                }
            };
            quote! {
                #[doc = #doc]
                pub fn #field_ident(&self) -> ::umbral::orm::QuerySet<#inner> {
                    if <#inner as ::umbral::orm::Model>::ORDERING.is_empty() {
                        if let ::core::option::Option::Some(__c) = self.#field_ident.__resolved_many() {
                            let __rows: ::std::vec::Vec<#inner> = __c.to_vec();
                            return ::umbral::orm::relation::to_many_hop(self, #hop)
                                .__with_prefetched(__rows);
                        }
                    }
                    ::umbral::orm::relation::to_many_hop(self, #hop)
                }
            }
        })
        .collect();

    // Cross-crate reverse-OneToOne accessor — same trait-trick as reverse-FK
    // (above). As of Task 5 the method returns a CHAINABLE `Relation<Child>`
    // (not a bare `Future<Option<Child>>`), so `parent.child()` composes into a
    // deeper traversal (`user.developer().software_groups()…`) AND still awaits
    // to a single child. This UNIFIES the reverse-O2O accessor with Task 5's
    // parent-side-`OneToOne` accessor: there is now exactly ONE `parent.child()`
    // method, no name collision, and it works zero-config (no parent-side field
    // required) for the framework's blessed O2O fixtures.
    //
    // Return-shape / backward-compat note: `Relation<T>` awaits (`IntoFuture`)
    // to `Result<T, sqlx::Error>` — the REQUIRED shape (a missing row is
    // `Err(RowNotFound)`), NOT `Result<Option<T>>`. A reverse O2O is nullable,
    // so callers that want the "absent → None" shape use the explicit
    // `.get_opt().await` terminal (same `sqlx::Error`); `.await` alone yields
    // the child or errors on absence. This is the single deliberate call-site
    // change from the pre-Task-5 `Future<Option<Child>>` accessor.
    //
    // Disambiguation is per-parent-type among the UNIQUE FKs only, separate
    // from the reverse-FK count (a child with `user: FK<U> + unique` AND
    // `manager: FK<U>` gets `customer()` for the o2o and `customer_via_user_set()`
    // + `customer_via_manager_set()` for the FK reverses).
    let mut o2o_parent_type_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for (_, parent_ty, _) in &reverse_o2o_entries {
        let key = quote!(#parent_ty).to_string();
        *o2o_parent_type_counts.entry(key).or_insert(0) += 1;
    }
    let reverse_o2o_impls: Vec<TokenStream2> = reverse_o2o_entries
        .iter()
        .map(|(field_ident, parent_ty, fk_col)| {
            let key = quote!(#parent_ty).to_string();
            let count = o2o_parent_type_counts.get(&key).copied().unwrap_or(1);
            let clean_field = strip_raw_ident(&field_ident.to_string()).to_string();
            let accessor_name = if count > 1 {
                format_ident!("{}_via_{}", child_snake, clean_field)
            } else {
                format_ident!("{}", child_snake)
            };
            let field_pascal = to_pascal_case(&clean_field);
            let trait_name = format_ident!("{}{}OneToOneReverse", struct_name, field_pascal);
            let trait_doc = format!(
                "Reverse-OneToOne trait emitted by `#[derive(Model)]` for the \
                 UNIQUE FK `{}::{}`. Importing this trait lets callers spell \
                 `parent.{}()` to get a chainable `Relation<{}>` for the \
                 (at-most-one) child whose `{}` FK points at the parent — await \
                 it for the child (`.await?`, erroring if absent) or use \
                 `.get_opt().await?` for `Option<{}>`, and continue the \
                 traversal with the child's own relation accessors. Trait-based \
                 emission (mirrors gap #105) sidesteps the orphan rule, so the \
                 accessor works even when the parent type is defined in another \
                 crate — the canonical case is a model in an app crate declaring \
                 `#[umbral(unique)] pub user: ForeignKey<AuthUser>`.",
                struct_name, field_ident, accessor_name, struct_name, field_ident, struct_name,
            );
            quote! {
                #[doc = #trait_doc]
                pub trait #trait_name {
                    fn #accessor_name(&self) -> ::umbral::orm::Relation<#struct_name>;
                }
                impl #trait_name for #parent_ty {
                    fn #accessor_name(&self) -> ::umbral::orm::Relation<#struct_name> {
                        ::umbral::orm::relation::to_one_hop(
                            self,
                            ::umbral::orm::relation::HopSpec {
                                kind: ::umbral::orm::relation::HopKind::O2OReverse,
                                from_table: <#parent_ty as ::umbral::orm::Model>::TABLE,
                                to_table: <#struct_name as ::umbral::orm::Model>::TABLE,
                                fk_column: #fk_col,
                                fk_on_from: false,
                                required: false,
                                junction: ::core::option::Option::None,
                            },
                        )
                    }
                }
            }
        })
        .collect();

    // ------------------------------------------------------------------ //
    // Task 5 — chainable forward-relation accessors: the `<M>Relations`    //
    // trait plus impls for `M` / `&M` / `Relation<M>` / `QuerySet<M>`.     //
    // ------------------------------------------------------------------ //
    //
    // One method per FORWARD relation field on this model:
    //   - forward FK / O2O child-side (a unique forward FK)
    //         → fn <field>(&self) -> Relation<Target>   (via `to_one_hop`)
    //   - M2M forward
    //         → fn <field>(&self) -> QuerySet<Target>   (via `to_many_hop`)
    //
    // The PARENT-side reverse O2O (`user.developer()`) is NOT emitted in this
    // trait: the upgraded reverse-O2O machinery above (`reverse_o2o_impls`)
    // owns that chainable accessor so it also covers zero-config / cross-crate
    // parents. Reverse-FK likewise keeps its separate `<child>_set()` accessor
    // (emitted above); neither is re-emitted here. The trait is LOCAL to the
    // defining crate and
    // every impl target carries the local type parameter `Self`, so impl'ing
    // it for the foreign `Relation<M>` / `QuerySet<M>` is orphan-rule-legal
    // (the precedent is the reverse-FK trait trick above). Emitted only in
    // Model mode — `EmitMode::Base` returned early.
    //
    // Each generated method is a thin `HopSpec` literal + hop-builder call;
    // the resolver (Tasks 1/3/4) owns every byte of SQL, per the ORM rules.
    let relations_trait_name = format_ident!("{}Relations", struct_name);
    // (method ident, return type, is_to_one, HopSpec literal tokens, cache-read
    // expression). The cache-read expression, when present, reads the
    // backing field's `__resolved()` — the codegen-facing cache reader added
    // alongside `ForeignKey`/`OneToOne` (heavy-relations epic, Plan C Task 1)
    // — as an `Option<&Target>` expression assuming `self` is a receiver that
    // actually HAS this field (`M` / `&M`, never `Relation<M>` / `QuerySet<M>`,
    // which carry no model fields — see `make_relations_impl` below). `None`
    // for a to-many hop (M2M/reverse-FK): no local cache slot to check yet
    // (Task 2b).
    let mut rel_accessors: Vec<(
        syn::Ident,
        TokenStream2,
        bool,
        TokenStream2,
        Option<TokenStream2>,
    )> = Vec::new();
    for field in fields.iter() {
        let field_name = field.ident.as_ref().unwrap();
        let field_name_str = field_name.to_string();
        // The SQL column name (honours `#[sqlx(rename)]`) drives the hop's FK.
        let column_name_str = sqlx_rename(&field.attrs).unwrap_or_else(|| field_name_str.clone());
        let (kind, force_unique) = classify_model_field(field);
        match &kind {
            FieldKind::ForeignKey(inner_ty) => {
                // Forward FK, or O2O child side (a unique FK — `force_unique`).
                let target = inner_ty.as_ref();
                let hop_kind = if force_unique {
                    quote!(::umbral::orm::relation::HopKind::O2OForward)
                } else {
                    quote!(::umbral::orm::relation::HopKind::Fk)
                };
                let ret = quote!(::umbral::orm::Relation<#target>);
                let hop = quote! {
                    ::umbral::orm::relation::HopSpec {
                        kind: #hop_kind,
                        from_table: <#struct_name as ::umbral::orm::Model>::TABLE,
                        to_table: <#target as ::umbral::orm::Model>::TABLE,
                        fk_column: #column_name_str,
                        fk_on_from: true,
                        required: true,
                        junction: ::core::option::Option::None,
                    }
                };
                let cache_read = quote!(self.#field_name.__resolved());
                rel_accessors.push((field_name.clone(), ret, true, hop, Some(cache_read)));
            }
            FieldKind::NullableForeignKey(inner_ty) => {
                // Nullable forward FK — same hop, `required: false` so the
                // resolver's `get_opt()` surfaces absence as `None`.
                let target = inner_ty.as_ref();
                let ret = quote!(::umbral::orm::Relation<#target>);
                let hop = quote! {
                    ::umbral::orm::relation::HopSpec {
                        kind: ::umbral::orm::relation::HopKind::Fk,
                        from_table: <#struct_name as ::umbral::orm::Model>::TABLE,
                        to_table: <#target as ::umbral::orm::Model>::TABLE,
                        fk_column: #column_name_str,
                        fk_on_from: true,
                        required: false,
                        junction: ::core::option::Option::None,
                    }
                };
                // The field is `Option<ForeignKey<Target>>` — one extra
                // `.as_ref().and_then(..)` hop to reach `__resolved()`.
                let cache_read =
                    quote!(self.#field_name.as_ref().and_then(|__fk| __fk.__resolved()));
                rel_accessors.push((field_name.clone(), ret, true, hop, Some(cache_read)));
            }
            FieldKind::Many2Many(inner_ty) => {
                // Forward M2M through the auto-generated junction table
                // `<table>_<field>` with the canonical `parent_id`/`child_id`
                // columns (see `orm::m2m`). Widens the chain to a `QuerySet`.
                let target = inner_ty.as_ref();
                let junction_name = format!("{}_{}", table_name, field_name_str);
                let ret = quote!(::umbral::orm::QuerySet<#target>);
                let hop = quote! {
                    ::umbral::orm::relation::HopSpec {
                        kind: ::umbral::orm::relation::HopKind::M2M,
                        from_table: <#struct_name as ::umbral::orm::Model>::TABLE,
                        to_table: <#target as ::umbral::orm::Model>::TABLE,
                        // Unused for M2M (the junction carries both links).
                        fk_column: "",
                        fk_on_from: false,
                        required: false,
                        junction: ::core::option::Option::Some(
                            ::umbral::orm::relation::JunctionSpec {
                                table: #junction_name,
                                parent_column: "parent_id",
                                target_column: "child_id",
                            },
                        ),
                    }
                };
                // Heavy-relations epic, Task 2b: serve `.prefetch_related(field)`'s
                // `M2M::__resolved_many()` cache from the accessor with zero further
                // queries — BUT only when the child model declares no default
                // ORDERING. The prefetch hydration join (`hydrate_prefetch_related`
                // in `queryset/hydration.rs`) applies no ORDER BY, while a fresh
                // `to_many_hop(...).fetch()` DOES apply `#target::ORDERING` at
                // terminal time (`Manager::queryset()` snapshots it into
                // `default_ordering`). Serving the cache when the target has a
                // declared ordering would silently return DB-natural JOIN order
                // instead — gated out here rather than risk that divergence.
                let cache_read = quote! {
                    if <#target as ::umbral::orm::Model>::ORDERING.is_empty() {
                        self.#field_name.__resolved_many()
                    } else {
                        ::core::option::Option::None
                    }
                };
                rel_accessors.push((field_name.clone(), ret, false, hop, Some(cache_read)));
            }
            // A parent-side reverse-O2O back-link (`#[sqlx(skip)] OneToOne<T>`)
            // is intentionally NOT emitted here: the chainable `parent.child()`
            // accessor is generated by the UPGRADED reverse-O2O machinery above
            // (`reverse_o2o_impls`), which returns the same `Relation<Child>`
            // and works zero-config even when the parent declares no back-link
            // field (the cross-crate case). Emitting a second `child()` here
            // would collide with it. `ReverseSet` keeps its existing
            // `<child>_set()`; flatten bases and scalar fields contribute no
            // forward relation accessor.
            _ => {}
        }
    }

    let relations_trait_doc = {
        let d = format!(
            "Chainable forward-relation accessors for [`{0}`], emitted by \
             `#[derive(Model)]` (Phase 1, Task 5). One method per forward \
             relation: a to-one relation (FK / O2O) returns a chainable \
             `Relation<Target>`; a to-many relation (M2M) returns a \
             `QuerySet<Target>`. Implemented for `{0}`, `&{0}`, `Relation<{0}>` \
             and `QuerySet<{0}>`, so a traversal composes whether it starts from \
             a loaded object or from another relation handle. Reverse-FK keeps \
             its separate `<child>_set()` accessor.",
            struct_name,
        );
        quote! { #[doc = #d] }
    };

    // The four impl blocks differ only in the receiver type and the expression
    // handed to the hop builder as its `RelationSource`:
    //   M           → `&self` is `&M`           → pass `self`
    //   &M          → `&self` is `&&M`          → pass `*self` (a `&M` source)
    //   Relation<M> → `&self` is `&Relation<M>` → pass `self`
    //   QuerySet<M> → `&self` is `&QuerySet<M>` → pass `self`
    // `From` is inferred from the source's unique `RelationSource<M>` impl;
    // `To` from the method's return type.
    //
    // `self_has_fields` gates the cache-aware short-circuit (heavy-relations
    // epic, Plan C Task 1 for to-one / Task 2b for to-many): only the `M` /
    // `&M` receivers actually HAVE `self.#name` (the model's own FK/O2O/M2M
    // field) to read a cache off of. `Relation<M>` / `QuerySet<M>` carry a
    // path (and, for `Relation<M>`, its OWN resolved value — not this
    // field's), never the model's fields, so those two impls keep calling
    // the hop builder unconditionally, exactly like the reverse-O2O
    // parent-side accessor (which has no local field at all).
    let make_relations_impl =
        |target_ty: TokenStream2, src: &TokenStream2, self_has_fields: bool| -> TokenStream2 {
            let methods: Vec<TokenStream2> = rel_accessors
                .iter()
                .map(|(name, ret, is_to_one, hop, cache_read)| {
                    let call = if *is_to_one {
                        quote!(::umbral::orm::relation::to_one_hop)
                    } else {
                        quote!(::umbral::orm::relation::to_many_hop)
                    };
                    match (self_has_fields, cache_read, *is_to_one) {
                        (true, Some(cache_read), true) => quote! {
                            fn #name(&self) -> #ret {
                                if let ::core::option::Option::Some(__c) = #cache_read {
                                    return ::umbral::orm::Relation::from_resolved(
                                        ::core::clone::Clone::clone(__c),
                                    );
                                }
                                #call(#src, #hop)
                            }
                        },
                        // Task 2b — to-many (M2M forward): attach the cached rows
                        // onto the freshly-built `QuerySet` via `__with_prefetched`
                        // rather than short-circuiting the hop builder entirely, so
                        // the returned QuerySet still carries the real predicate /
                        // `RelPath` for a later `.filter()` etc. to invalidate
                        // against (see `QuerySet::prefetched`'s doc comment).
                        (true, Some(cache_read), false) => quote! {
                            fn #name(&self) -> #ret {
                                if let ::core::option::Option::Some(__c) = #cache_read {
                                    let __rows: ::std::vec::Vec<_> = __c.to_vec();
                                    return #call(#src, #hop).__with_prefetched(__rows);
                                }
                                #call(#src, #hop)
                            }
                        },
                        _ => quote! {
                            fn #name(&self) -> #ret {
                                #call(#src, #hop)
                            }
                        },
                    }
                })
                .collect();
            quote! {
                impl #relations_trait_name for #target_ty {
                    #(#methods)*
                }
            }
        };
    let relations_impls = if rel_accessors.is_empty() {
        // No forward relations — still emit the (empty) trait + impls so the
        // surface is uniform across every model and Task 6's prelude glob is
        // exhaustive. An empty trait impl'd for four types is inert.
        quote! {
            #relations_trait_doc
            pub trait #relations_trait_name {}
            impl #relations_trait_name for #struct_name {}
            impl #relations_trait_name for &#struct_name {}
            impl #relations_trait_name for ::umbral::orm::Relation<#struct_name> {}
            impl #relations_trait_name for ::umbral::orm::QuerySet<#struct_name> {}
        }
    } else {
        let rel_trait_methods: Vec<TokenStream2> = rel_accessors
            .iter()
            .map(|(name, ret, _, _, _)| quote! { fn #name(&self) -> #ret; })
            .collect();
        let impl_owned = make_relations_impl(quote!(#struct_name), &quote!(self), true);
        let impl_ref = make_relations_impl(quote!(&#struct_name), &quote!(*self), true);
        let impl_relation = make_relations_impl(
            quote!(::umbral::orm::Relation<#struct_name>),
            &quote!(self),
            false,
        );
        let impl_queryset = make_relations_impl(
            quote!(::umbral::orm::QuerySet<#struct_name>),
            &quote!(self),
            false,
        );
        quote! {
            #relations_trait_doc
            pub trait #relations_trait_name {
                #(#rel_trait_methods)*
            }
            #impl_owned
            #impl_ref
            #impl_relation
            #impl_queryset
        }
    };

    // ------------------------------------------------------------------ //
    // Primary-key resolution + FIELDS composition (ModelBase support).     //
    // ------------------------------------------------------------------ //
    //
    // The PK can live on the model's own fields OR on a single embedded
    // base. Resolve which, and derive the three PK-dependent token
    // fragments (`type PrimaryKey`, `fn primary_key`, `pk_as_json`) plus
    // the `BASE_PK` name for `EmitMode::Base`.
    let (type_pk_tokens, primary_key_body, pk_as_json_body, base_pk_name_tokens): (
        TokenStream2,
        TokenStream2,
        TokenStream2,
        TokenStream2,
    ) = if let (Some(pk_name), Some(pk_ty)) = (pk_field_name, pk_ty_tokens) {
        // PK on an own field — the historical path.
        let pk_name_str = pk_name.to_string();
        (
            quote! { #pk_ty },
            quote! { self.#pk_name.clone() },
            quote! { ::umbral::_serde_json::to_value(&self.#pk_name).ok() },
            quote! { ::core::option::Option::Some(#pk_name_str) },
        )
    } else if mode == EmitMode::Model && flatten_bases.len() == 1 {
        // No own PK, but exactly one embedded base — take the PK from it.
        // `ModelBase::base_primary_key(&self.<field>)` reads the base's PK
        // value without the derive needing to know the base's field name.
        let (_, base_ty, base_ident) = &flatten_bases[0];
        (
            quote! { <#base_ty as ::umbral::orm::ModelBase>::BasePrimaryKey },
            quote! { ::umbral::orm::ModelBase::base_primary_key(&self.#base_ident) },
            quote! {
                ::umbral::_serde_json::to_value(
                    &::umbral::orm::ModelBase::base_primary_key(&self.#base_ident)
                ).ok()
            },
            // The BASE_PK name is unused for a Model impl; only Base mode
            // reads it, and Base mode always has an own PK path above.
            quote! { ::core::option::Option::None },
        )
    } else if mode == EmitMode::Base {
        // A base with no PK of its own. Legal: it contributes only shared
        // non-key columns. The dummy PK type is never read (BASE_PK=None).
        (
            quote! { i64 },
            quote! { ::core::default::Default::default() },
            quote! { ::core::option::Option::None },
            quote! { ::core::option::Option::None },
        )
    } else if flatten_bases.len() > 1 {
        return Err(syn::Error::new_spanned(
            struct_name,
            "umbral::Model: multiple embedded bases and no own primary key — \
             the PK is ambiguous. Give the model an `id` field (or a field \
             marked `#[umbral(primary_key)]`), or ensure exactly one base \
             carries the primary key.",
        ));
    } else {
        return Err(syn::Error::new_spanned(
            struct_name,
            "umbral::Model requires a primary-key field — either name a field \
             `id` (historical default), mark one with `#[umbral(primary_key)]`, \
             or embed a `#[derive(ModelBase)]` base (via `#[umbral(flatten)]`) \
             that provides one.",
        ));
    };

    // `FIELDS` is the model's own column specs with each embedded base's
    // `BASE_FIELDS` spliced in at its declaration position. With no bases
    // it's the plain literal (byte-identical to the pre-ModelBase output,
    // so existing models are unaffected). With bases, a `const` concat
    // (via `concat_field_specs`) stitches the static slices together.
    let fields_const_tokens: TokenStream2 = if flatten_bases.is_empty() {
        quote! { &[ #(#field_specs),* ] }
    } else {
        // Build the ordered part list: own-column runs (as inline static
        // slices) interleaved with each base's `BASE_FIELDS`, preserving
        // declaration order. `N` is the summed length — literal own-run
        // counts plus each base's `BASE_FIELDS.len()`.
        let mut parts: Vec<TokenStream2> = Vec::new();
        let mut len_terms: Vec<TokenStream2> = Vec::new();
        let mut prev = 0usize;
        for (at, base_ty, _) in &flatten_bases {
            if *at > prev {
                let run = &field_specs[prev..*at];
                parts.push(quote! { &[ #(#run),* ] });
                let n = at - prev;
                len_terms.push(quote! { #n });
            }
            parts.push(quote! { <#base_ty as ::umbral::orm::ModelBase>::BASE_FIELDS });
            len_terms.push(quote! { <#base_ty as ::umbral::orm::ModelBase>::BASE_FIELDS.len() });
            prev = *at;
        }
        if prev < field_specs.len() {
            let run = &field_specs[prev..];
            parts.push(quote! { &[ #(#run),* ] });
            let n = field_specs.len() - prev;
            len_terms.push(quote! { #n });
        }
        quote! {
            {
                const __UMBRAL_N: usize = #(#len_terms)+*;
                const __UMBRAL_FIELDS: [::umbral::orm::FieldSpec; __UMBRAL_N] =
                    ::umbral::orm::concat_field_specs::<__UMBRAL_N>(&[ #(#parts),* ]);
                &__UMBRAL_FIELDS
            }
        }
    };

    // EmitMode::Base — emit only the `ModelBase` impl and stop. All the
    // Model-specific machinery below (table name, relations, column
    // consts, `objects()`) is irrelevant to a base.
    if mode == EmitMode::Base {
        if !flatten_bases.is_empty() {
            return Err(syn::Error::new_spanned(
                struct_name,
                "umbral::ModelBase: a base cannot itself embed another base \
                 via `#[umbral(flatten)]` yet — inline the shared fields.",
            ));
        }
        // gaps5 #105: emit a companion `macro_rules!` that produces the base's
        // typed column consts (`CREATED_AT`, …) bound to a caller-supplied
        // model type `$model`. `mixin_cols!(Model: Base)` invokes it inside
        // `impl Model {}`, so a model embedding this base can opt into
        // `Model::CREATED_AT` for typed filter/order_by. `#[macro_export]`
        // hoists it to the crate root (usable unqualified same-crate;
        // `<crate>::__umbral_base_cols_<Base>!` cross-crate).
        let mut base_col_consts: Vec<TokenStream2> = Vec::new();
        for field in fields.iter() {
            let fname = field.ident.as_ref().unwrap();
            let fname_str = fname.to_string();
            let kind = classify_field_type(&field.ty);
            if let Some(col_ident) = col_type_ident(&kind) {
                let const_ident =
                    format_ident!("{}", to_screaming_snake_case(strip_raw_ident(&fname_str)));
                base_col_consts.push(quote! {
                    pub const #const_ident: ::umbral::orm::column::#col_ident<$model> =
                        ::umbral::orm::column::#col_ident::new(#fname_str);
                });
            }
        }
        let cols_macro_ident = format_ident!("__umbral_base_cols_{}", struct_name);

        // gaps4 #62/#64/#67 — the field-splice companion macro. Alongside the
        // column-const macro above, collect each field's RAW token form
        // (`quote!{ #field }` reproduces `#[attr] vis name: Ty` verbatim,
        // attributes included) and emit a second `#[macro_export]` macro that
        // pattern-matches `struct $name { $user_fields }` and re-emits the
        // struct with these base fields inlined AHEAD of the user's own.
        // `#[model(base = <Base>)]` (the proc-macro attribute) is the only
        // thing that invokes it; the developer never types the macro name.
        //
        // #67 falls out for FREE here: because the base's columns become the
        // model's OWN fields, the model's `#[derive(Model)]` auto-emits their
        // typed consts (`Country::CREATED_AT`) exactly like any own field — no
        // `mixin_cols!` needed (and auto-invoking one would double-define the
        // consts). That's why this macro emits ONLY the flat struct, unlike the
        // old `#[umbral(flatten)]` path where the base is a nested value and
        // `mixin_cols!` is the only way to surface the consts.
        //
        // gaps4 #89: this macro also carries continuation-passing `@compose`
        // arms (added below) so `#[model(base = A, B, …)]` can compose N bases —
        // a nested `__umbral_base_fields_B!{…}` inside A's argument is NOT
        // pre-expanded, so instead each base re-invokes the NEXT base's macro
        // (from a queue the attribute seeds) after prepending its own fields.
        let raw_field_tokens: Vec<TokenStream2> =
            fields.iter().map(|field| quote! { #field }).collect();
        let fields_macro_ident = format_ident!("__umbral_base_fields_{}", struct_name);
        // A literal `#` for the macro_rules matcher/body: quote! reserves `#`
        // for interpolation, so a standalone pound is interpolated in.
        let pound = proc_macro2::Punct::new('#', proc_macro2::Spacing::Alone);
        let fields_macro = quote! {
            #[macro_export]
            #[doc(hidden)]
            macro_rules! #fields_macro_ident {
                (
                    $( #pound [ $struct_attr:meta ] )*
                    $vis:vis struct $name:ident { $( $user_fields:tt )* }
                ) => {
                    $( #pound [ $struct_attr ] )*
                    $vis struct $name {
                        #( #raw_field_tokens , )*
                        $( $user_fields )*
                    }
                };
                // gaps4 #89 — continuation-passing arms for multi-base
                // composition. `#[model(base = A, B, …)]` seeds this: each arm
                // PREPENDS this base's fields to the struct-in-progress, then a
                // non-empty queue re-invokes the NEXT base's field macro (whose
                // `Name !` tokens are the head bracket group) while an empty
                // queue emits the final flat struct. Because the spliced base
                // columns become the model's OWN fields, no `mixin_cols!` is
                // needed (the derive emits their consts) — same as the arm above.
                (
                    @compose q[ [ $( $next:tt )* ] $( $rest:tt )* ]
                    $( #pound [ $ca:meta ] )*
                    $cvis:vis struct $cname:ident { $( $cbody:tt )* }
                ) => {
                    $( $next )* {
                        @compose q[ $( $rest )* ]
                        $( #pound [ $ca ] )*
                        $cvis struct $cname {
                            #( #raw_field_tokens , )*
                            $( $cbody )*
                        }
                    }
                };
                (
                    @compose q[ ]
                    $( #pound [ $ca:meta ] )*
                    $cvis:vis struct $cname:ident { $( $cbody:tt )* }
                ) => {
                    $( #pound [ $ca ] )*
                    $cvis struct $cname {
                        #( #raw_field_tokens , )*
                        $( $cbody )*
                    }
                };
            }
        };

        // gaps4 #63(b) — cheap win: auto-emit `impl Default` (plus a `new()`
        // alias) for the base, so a model's construction site collapses
        // from `base: TimeStamped { id: 0, created_at: <epoch>, updated_at:
        // <now> }` to `base: Default::default()`. This is safe because the
        // typed INSERT path (`write_helpers.rs::build_insert_one_for`)
        // already ALWAYS overwrites the PK sentinel and every
        // `auto_now_add`/`auto_now`/`auto_uuid`/`auto_user*` column
        // regardless of what the struct carries — so a field-wise
        // `Default::default()` value is already a functionally-correct row
        // at insert time (and, per gaps4 #68/#85, the typed UPDATE path
        // stamps `auto_now`/`auto_user` columns the same way). If a base
        // field's type doesn't implement `Default`, this fails loudly with
        // an ordinary trait-bound error at that field — not silently.
        //
        // NOTE: don't ALSO hand-write `#[derive(Default)]` or
        // `impl Default` on a `#[derive(ModelBase)]` struct — this
        // generated impl would collide with it (E0119, duplicate trait
        // impl).
        let field_default_inits: Vec<TokenStream2> = fields
            .iter()
            .map(|f| {
                let fname = f.ident.as_ref().unwrap();
                quote! { #fname: ::core::default::Default::default() }
            })
            .collect();

        return Ok(quote! {
            impl ::umbral::orm::ModelBase for #struct_name {
                const BASE_FIELDS: &'static [::umbral::orm::FieldSpec] = &[ #(#field_specs),* ];
                const BASE_PK: ::core::option::Option<&'static str> = #base_pk_name_tokens;
                type BasePrimaryKey = #type_pk_tokens;
                fn base_primary_key(&self) -> Self::BasePrimaryKey {
                    #primary_key_body
                }
            }

            #[macro_export]
            #[doc(hidden)]
            macro_rules! #cols_macro_ident {
                ($model:ty) => {
                    #(#base_col_consts)*
                };
            }

            #fields_macro

            // gaps4 #63(b): every auto-managed field (PK sentinel,
            // `auto_now_add`/`auto_now`/`auto_uuid`) is overwritten on
            // insert regardless of the struct's value, so `Default` is
            // already a functionally-correct row. `new()` is a discoverable
            // alias for call sites that read better as a constructor.
            impl ::core::default::Default for #struct_name {
                fn default() -> Self {
                    Self { #(#field_default_inits),* }
                }
            }

            impl #struct_name {
                /// Convenience alias for `Default::default()` (gaps4 #63b) —
                /// auto-managed fields (PK / `auto_now_add` / `auto_now` /
                /// `auto_uuid`) are overwritten on insert regardless of the
                /// value here, so this is already a functionally-correct
                /// row at insert time.
                pub fn new() -> Self {
                    ::core::default::Default::default()
                }
            }
        });
    }

    // PK lift: the PK-agnostic counterpart to `pk_i64`. Emitted for EVERY
    // model (not just i64-PK ones) so the relation-hydration paths can
    // bucket children by the parent's PK whatever its type — i64, String,
    // Uuid. `to_value(&self.<pk>)` works for any `Serialize` PK; `.ok()`
    // turns the (practically impossible) serialize failure into the same
    // skip-this-row posture the default `None` has.
    let pk_as_json_override: TokenStream2 = quote! {
        fn pk_as_json(&self) -> ::core::option::Option<::umbral::_serde_json::Value> {
            #pk_as_json_body
        }
    };

    // audit_2 core-app-config #10 + gaps9 #18: the field names (serde/JSON keys
    // == idents) marked `#[umbral(signal_skip)]`, `#[umbral(secret)]`, `Masked<T>`,
    // or hard-denied (`password_hash`), lowered to SIGNAL_SKIP_FIELDS so every
    // signal emit path strips them from payloads. A field whose attr fails to
    // parse is skipped here (its compile error is already emitted by the main
    // field loop).
    let signal_skip_fields: Vec<String> = fields
        .iter()
        .filter_map(|f| {
            let name = f.ident.as_ref()?.to_string();
            let is_attr_skip = parse_umbral_field_attr(&f.attrs)
                .ok()
                .is_some_and(|a| a.signal_skip || a.secret);
            let is_implicit_secret = is_masked_field(&f.ty) || name == "password_hash";
            (is_attr_skip || is_implicit_secret).then_some(name)
        })
        .collect();
    let signal_skip_tokens: TokenStream2 = if signal_skip_fields.is_empty() {
        quote!(&[])
    } else {
        let names = signal_skip_fields.iter();
        quote!(&[ #(#names),* ])
    };

    // gaps8 #18/#19: audit scope field + per-field skip/redact lists.
    let audit_scope_tokens: TokenStream2 = match &struct_attr.audit_scope_field {
        Some(col) => quote!(::core::option::Option::Some(#col)),
        None => quote!(::core::option::Option::None),
    };
    let mut audit_skip_fields: Vec<String> = Vec::new();
    let mut audit_redact_fields: Vec<String> = Vec::new();
    for f in fields {
        let Some(ident) = f.ident.as_ref() else {
            continue;
        };
        let name = strip_raw_ident(&ident.to_string()).to_string();
        if let Ok(a) = parse_umbral_field_attr(&f.attrs) {
            match a.audit.as_deref() {
                Some("skip") => audit_skip_fields.push(name),
                Some("redact") => audit_redact_fields.push(name),
                _ => {}
            }
        }
    }
    let audit_skip_tokens: TokenStream2 = if audit_skip_fields.is_empty() {
        quote!(&[])
    } else {
        let names = audit_skip_fields.iter();
        quote!(&[ #(#names),* ])
    };
    let audit_redact_tokens: TokenStream2 = if audit_redact_fields.is_empty() {
        quote!(&[])
    } else {
        let names = audit_redact_fields.iter();
        quote!(&[ #(#names),* ])
    };

    // gaps8 #27: collect `(col, TONES, ICONS)` for every `#[umbral(choices)]`
    // field so `umbral-admin` can render semantic badges automatically.
    let mut choice_badge_entries: Vec<TokenStream2> = Vec::new();
    for f in fields {
        let Some(ident) = f.ident.as_ref() else {
            continue;
        };
        let name = strip_raw_ident(&ident.to_string()).to_string();
        if let Ok(a) = parse_umbral_field_attr(&f.attrs)
            && a.choices_ty.is_some()
        {
            let inner_ty = option_inner_type(&f.ty).unwrap_or(&f.ty);
            choice_badge_entries.push(quote! {
                (
                    #name,
                    <#inner_ty as ::umbral::orm::ChoiceField>::TONES,
                    <#inner_ty as ::umbral::orm::ChoiceField>::ICONS,
                )
            });
        }
    }
    let choice_badges_tokens: TokenStream2 = if choice_badge_entries.is_empty() {
        quote!(&[])
    } else {
        quote!(&[ #(#choice_badge_entries),* ])
    };

    let output = quote! {
        // gaps3 #46: self-register into the link-time model slice, so
        // `AppBuilder::auto_models()` can find this model without the app naming
        // it. Costs nothing when auto_models() isn't used — the slice is just
        // never read.
        ::umbral::inventory::submit! {
            ::umbral::migrate::ModelRegistration {
                meta: || ::umbral::migrate::ModelMeta::for_::<#struct_name>(),
                // Expands at the DERIVE site, so it names the module (and
                // therefore the crate) that owns this model — the filter key
                // for `umbral::discovered_models!()` (gaps4 #40).
                module_path: ::core::module_path!(),
            }
        }

        impl ::umbral::orm::Model for #struct_name {
            type PrimaryKey = #type_pk_tokens;
            const NAME: &'static str = #struct_name_str;
            const TABLE: &'static str = #table_name;
            const APP_LABEL: &'static str = #app_label_lit;
            const FIELDS: &'static [::umbral::orm::FieldSpec] = #fields_const_tokens;
            const DISPLAY: &'static str = #display_lit;
            const STR_TEMPLATE: ::core::option::Option<&'static str> = #str_template_tokens;
            const ICON: &'static str = #icon_lit;
            const DATABASE: ::core::option::Option<&'static str> = #database_tokens;
            const SINGLETON: bool = #singleton_lit;
            const SOFT_DELETE: bool = #soft_delete_lit;
            const AUDITED: bool = #audited_lit;
            const INTERNAL: bool = #internal_lit;
            const ADMIN_CREATE: bool = #admin_create_lit;
            const AUDIT_SCOPE_FIELD: ::core::option::Option<&'static str> = #audit_scope_tokens;
            const AUDIT_SKIP_FIELDS: &'static [&'static str] = #audit_skip_tokens;
            const AUDIT_REDACT_FIELDS: &'static [&'static str] = #audit_redact_tokens;
            const CHOICE_BADGES: &'static [(&'static str, &'static [&'static str], &'static [&'static str])] = #choice_badges_tokens;
            const VIEW: ::core::option::Option<&'static str> = #view_tokens;
            const MATERIALIZED: bool = #materialized_lit;
            const UNIQUE_TOGETHER: &'static [&'static [&'static str]] = #unique_together_tokens;
            const INDEXES: &'static [&'static [&'static str]] = #indexes_tokens;
            const ORDERING: &'static [(&'static str, bool)] = #ordering_tokens;
            // gaps4 #95 — model-level presentation/query metadata, aggregated
            // from per-field `#[umbral(list_display|search|list_filter|
            // inline_edit|readonly)]` markers into column-name slices.
            const LIST_DISPLAY: &'static [&'static str] = #list_display_tokens;
            const SEARCH_FIELDS: &'static [&'static str] = #search_fields_tokens;
            const LIST_FILTER: &'static [&'static str] = #list_filter_tokens;
            const INLINE_EDIT_FIELDS: &'static [&'static str] = #inline_edit_tokens;
            const READONLY_FIELDS: &'static [&'static str] = #readonly_tokens;
            const SIGNAL_SKIP_FIELDS: &'static [&'static str] = #signal_skip_tokens;
            const M2M_RELATIONS: &'static [::umbral::orm::M2MRelationSpec] = &[
                #(#m2m_specs),*
            ];
            const REVERSE_FK_RELATIONS: &'static [::umbral::orm::ReverseFkRelationSpec] = &[
                #(#reverse_fk_specs),*
            ];
            const ONE_TO_ONE_RELATIONS: &'static [::umbral::orm::OneToOneRelationSpec] = &[
                #(#one_to_one_specs),*
            ];
            fn primary_key(&self) -> #type_pk_tokens {
                // `.clone()` works for every PK type the trait accepts
                // (the bound is `Clone`, not `Copy`). For `i32`, `i64`,
                // `Uuid`, etc. the optimiser folds the clone back into
                // a copy; for `String` the clone is the work the call
                // site would have done anyway. When the PK lives on an
                // embedded base, this reads it via `ModelBase`.
                #primary_key_body
            }
        }

        impl ::umbral::orm::HydrateRelated for #struct_name {
            fn fk_id_for(
                &self,
                field_name: &str,
            ) -> ::core::option::Option<::umbral::_serde_json::Value> {
                match field_name {
                    #(#fk_id_arms)*
                    _ => ::core::option::Option::None,
                }
            }
            fn hydrate_fk(&mut self, field_name: &str, row: &::umbral::_serde_json::Value) {
                match field_name {
                    #(#hydrate_arms)*
                    _ => {}
                }
            }
            fn prefetch_typed<'a>(
                rows: &'a mut [Self],
                field_name: &'a str,
                pool: &'a ::umbral::db::DbPool,
            ) -> ::std::pin::Pin<
                ::std::boxed::Box<
                    dyn ::core::future::Future<
                            Output = ::core::result::Result<bool, ::umbral::sqlx::Error>,
                        > + ::core::marker::Send
                        + 'a,
                >,
            > {
                ::std::boxed::Box::pin(async move {
                    match field_name {
                        #(#prefetch_arms)*
                        _ => ::core::result::Result::Ok(false),
                    }
                })
            }
            fn set_m2m_parent_ids(&mut self) {
                // Every M2M<Child, P> field carries an Option<P> parent_id
                // slot. Setting it from the parent's PK (via the typed
                // `set_parent_id`) is what lets `add`/`remove`/`clear`
                // write the right junction-table rows — for any PK type
                // (i64/String/Uuid). The block is empty when the model has
                // no M2M fields; the trait default would do the same, but
                // emitting the override explicitly keeps the output uniform.
                #set_m2m_body
            }
            #pk_as_json_override
            #take_pending_m2m_into_override
            #write_pending_m2m_override
            #fast_row_decode_impls
            fn set_m2m_resolved_json(
                &mut self,
                field_name: &str,
                rows: ::std::vec::Vec<::umbral::_serde_json::Value>,
            ) {
                // Gap 19: prefetch_related populates each parent
                // row's M2M slot via this hook. The macro emits one
                // arm per M2M field on this model; per-row
                // deserialisation errors silently drop a row rather
                // than fail the prefetch (same forgive-and-continue
                // posture as hydrate_fk).
                match field_name {
                    #(#m2m_resolved_arms)*
                    _ => {}
                }
            }
            fn set_reverse_fk_resolved_json(
                &mut self,
                field_name: &str,
                rows: ::std::vec::Vec<::umbral::_serde_json::Value>,
            ) {
                // Gap #44: prefetch_related's reverse-FK path calls
                // this hook with each parent's bucket of children.
                // The macro emits one arm per `ReverseSet<C>` field.
                match field_name {
                    #(#reverse_fk_resolved_arms)*
                    _ => {}
                }
            }
            fn set_one_to_one_resolved_json(
                &mut self,
                field_name: &str,
                row: ::core::option::Option<::umbral::_serde_json::Value>,
            ) {
                // OneToOne reverse path: prefetch_related feeds at
                // most one child JSON object (or None for "loaded
                // but no row"). The macro emits one arm per
                // `OneToOne<C>` field.
                match field_name {
                    #(#one_to_one_resolved_arms)*
                    _ => {}
                }
            }
        }

        impl #struct_name {
            pub fn objects() -> ::umbral::orm::Manager<Self> {
                ::umbral::orm::Manager::default()
            }

            #(#m2m_helper_methods)*
            #(#reverse_set_accessor_methods)*
        }

        // Reverse-FK accessors emitted on each FK target (gap #30).
        // One inherent-impl block per FK on this Child; multiple FKs
        // to the same parent are disambiguated with the field name.
        #(#reverse_fk_impls)*

        // Cross-crate reverse-OneToOne accessors emitted on each
        // UNIQUE FK target. Like the reverse-FK accessors above, but
        // for the UNIQUE FK case: returns a chainable `Relation<Child>`
        // (Phase 1 Task 5), not `Option<Child>` directly — awaiting it
        // resolves to `Result<Child>` (errors on an absent row), and
        // `.get_opt()` gives the `Result<Option<Child>>` shape. The
        // UNIQUE constraint still guarantees at most one row; it no
        // longer buys a bare `Option` return type.
        #(#reverse_o2o_impls)*

        // Task 5: chainable forward-relation accessors — the `<M>Relations`
        // trait + impls for `M` / `&M` / `Relation<M>` / `QuerySet<M>`.
        #relations_impls

        #[allow(clippy::module_inception)]
        #struct_vis mod #module_name {
            use super::#struct_name;

            #(#column_consts)*
        }

        // gaps2 #38: re-expose the column predicate constants as associated
        // consts on the struct, so `Model::COL.eq(..)` works alongside the
        // `module::COL` form — no column-module import at the filter site.
        // Each is an alias of the corresponding `module::COL`, so there's a
        // single source of truth for the column name/type. `allow(dead_code)`
        // restores parity with the `pub mod` form: unused generated consts on
        // a non-`pub` model shouldn't warn (the module consts never did).
        #[allow(dead_code)]
        impl #struct_name {
            #(#assoc_consts)*
        }
    };

    Ok(output)
}

/// The classification a field's Rust type lands in for M3 (extended at gap 14
/// with `ForeignKey`).
///
/// This is the single switchboard for the type → column-type mapping.
/// The new column type lands here, its SqlType picks up an arm in
/// `sql_type_tokens`, and the column const expansion picks up an arm in
/// `column_const_for`. The full M3 catalogue:
///
/// | Rust field type                          | FieldKind             | SqlType       | Column type                  |
/// |------------------------------------------|-----------------------|---------------|------------------------------|
/// | `i8` / `i16` / `u8`                      | `SmallInt`            | `SmallInt`    | `IntCol<Self>`               |
/// | `i32` / `u16`                            | `Integer`             | `Integer`     | `IntCol<Self>`               |
/// | `i64` / `u32`                            | `BigInt`              | `BigInt`      | `IntCol<Self>`               |
/// | `f32`                                    | `Real`                | `Real`        | `F64Col<Self>`               |
/// | `f64`                                    | `Double`              | `Double`      | `F64Col<Self>`               |
/// | `bool`                                   | `Bool`                | `Boolean`     | `BoolCol<Self>`              |
/// | `String`                                 | `Str`                 | `Text`        | `StrCol<Self>`               |
/// | `chrono::NaiveDate`                      | `Date`                | `Date`        | `DateCol<Self>`              |
/// | `chrono::NaiveTime`                      | `Time`                | `Time`        | `TimeCol<Self>`              |
/// | `chrono::DateTime<chrono::Utc>`          | `DateTime`            | `Timestamptz` | `DateTimeCol<Self>`          |
/// | `uuid::Uuid`                             | `Uuid`                | `Uuid`        | `UuidCol<Self>`              |
/// | `Option<i8>` / `i16` / `u8`              | `NullableSmallInt`    | `SmallInt`    | `NullableIntCol<Self>`       |
/// | `Option<i32>` / `u16`                    | `NullableInteger`     | `Integer`     | `NullableIntCol<Self>`       |
/// | `Option<i64>` / `u32`                    | `NullableBigInt`      | `BigInt`      | `NullableIntCol<Self>`       |
/// | `Option<f32>`                            | `NullableReal`        | `Real`        | `NullableF64Col<Self>`       |
/// | `Option<f64>`                            | `NullableDouble`      | `Double`      | `NullableF64Col<Self>`       |
/// | `Option<bool>`                           | `NullableBool`        | `Boolean`     | `NullableBoolCol<Self>`      |
/// | `Option<String>`                         | `NullableStr`         | `Text`        | `NullableStrCol<Self>`       |
/// | `Option<chrono::NaiveDate>`              | `NullableDate`        | `Date`        | `NullableDateCol<Self>`      |
/// | `Option<chrono::NaiveTime>`              | `NullableTime`        | `Time`        | `NullableTimeCol<Self>`      |
/// | `Option<chrono::DateTime<chrono::Utc>>`  | `NullableDateTime`    | `Timestamptz` | `NullableDateTimeCol<Self>`  |
/// | `Option<uuid::Uuid>`                     | `NullableUuid`        | `Uuid`        | `NullableUuidCol<Self>`      |
/// | `i128` / `u64` / `u128` / anything else  | `Unsupported(...)`    | (error)       | (error)                      |
enum FieldKind {
    SmallInt,
    Integer,
    BigInt,
    Real,
    Double,
    Bool,
    Str,
    Date,
    Time,
    DateTime,
    /// `chrono::NaiveDateTime` — a `TIMESTAMP` without time zone.
    NaiveDateTime,
    Uuid,
    NullableSmallInt,
    NullableInteger,
    NullableBigInt,
    NullableReal,
    NullableDouble,
    NullableBool,
    NullableStr,
    NullableDate,
    NullableTime,
    NullableDateTime,
    /// `Option<chrono::NaiveDateTime>` — a nullable `TIMESTAMP` without tz.
    NullableNaiveDateTime,
    NullableUuid,
    /// `serde_json::Value` — a JSON document. Backed by Postgres
    /// JSONB or SQLite TEXT depending on the active backend; the
    /// derive doesn't care which.
    Json,
    NullableJson,
    /// `Vec<T>` where `T` is one of the [`ArrayElementKind`] variants —
    /// a Postgres array column. The field.backend system check fires at
    /// boot when this lands on SQLite.
    Array(ArrayElementKind),
    NullableArray(ArrayElementKind),
    /// `umbral::orm::gis::Geometry` with `#[umbral(geometry|geography = "...")]`
    /// — a PostGIS spatial column. Carries the subtype + SRID + geometry-vs-
    /// geography flag. Postgres-only (gated at boot). gaps5 #22.
    Geometry(GeomSpec),
    NullableGeometry(GeomSpec),
    /// `ForeignKey<T>` — an i64 FK reference to model `T`'s primary key.
    /// The inner `Type` is the generic argument `T`, used to derive
    /// `T::TABLE` for the `FieldSpec.fk_target` slot.
    ForeignKey(Box<Type>),
    /// `Option<ForeignKey<T>>` — a nullable FK column.
    NullableForeignKey(Box<Type>),
    /// `MultiChoice<E>` — a CSV-encoded list of `ChoiceField` variants.
    /// Stored as TEXT; the inner `Type` is `E`, used to pull the
    /// `VALUES` / `LABELS` slices off the trait at derive time.
    MultiChoice(Box<Type>),
    /// `M2M<T>` — many-to-many relation. No column on the parent table;
    /// the migration engine auto-generates a junction table. The inner
    /// `Type` is the target model `T`. Closes BUG-16.
    Many2Many(Box<Type>),
    /// `ReverseSet<C>` — reverse-FK collection. No column on the
    /// parent table; the child has a FK column pointing back. The
    /// `#[umbral(reverse_fk = "<fk_col>")]` attribute names that
    /// column. The macro emits one `ReverseFkRelationSpec` entry +
    /// the hydration arms. Closes gap #44.
    ReverseSet(Box<Type>),
    /// `OneToOne<C>` — reverse OneToOne accessor. No column on the
    /// parent table; the child has a UNIQUE FK column pointing
    /// back. Unlike ReverseSet, no `#[umbral(...)]` attribute is
    /// needed — the macro resolves the back-pointing column at
    /// runtime by scanning the child's FIELDS for the UNIQUE FK.
    OneToOne(Box<Type>),
    /// `ipnetwork::IpNetwork` — Postgres INET column (Phase 4.4).
    Inet,
    NullableInet,
    /// `ipnetwork::IpNetwork` declared as a CIDR — same Rust type as
    /// Inet but with the constraint that host bits are zero. The
    /// derive picks Inet by default; the `#[umbral(cidr)]` field-level
    /// attribute switches to Cidr (deferred — for now users emit Cidr
    /// fields by writing the FieldSpec by hand or via an
    /// inspectdb-generated `models.rs`).
    Cidr,
    NullableCidr,
    /// `mac_address::MacAddress` — Postgres MACADDR column.
    MacAddr,
    NullableMacAddr,
    /// `String` declared as a Postgres `XML` column via `#[umbral(xml)]`.
    /// Text-backed (the Rust type stays `String`); only the SqlType /
    /// DDL changes. gaps2 #70.
    Xml,
    NullableXml,
    /// `String` declared as a Postgres `LTREE` column via
    /// `#[umbral(ltree)]`. Text-backed. gaps2 #70.
    Ltree,
    NullableLtree,
    /// `String` declared as a Postgres `BIT VARYING` column via
    /// `#[umbral(bit)]`. Text-backed. gaps2 #70.
    Bit,
    NullableBit,
    /// `umbral::orm::TsVector` — Postgres full-text-search tsvector
    /// column (Phase 4.3).
    FullText,
    NullableFullText,
    /// `Vec<u8>` — BLOB on SQLite, BYTEA on Postgres. Detected before
    /// the array-element catalogue so `Vec<u8>` doesn't fall through
    /// into `Array(SmallInt)`.
    Bytes,
    NullableBytes,
    /// `rust_decimal::Decimal` — NUMERIC(19, 4) fixed-point. Closes
    /// BUG-10.
    Decimal,
    /// `Option<rust_decimal::Decimal>` — nullable NUMERIC(19, 4). Closes
    /// the nullable half of gaps2 #70.
    NullableDecimal,
    /// `bigdecimal::BigDecimal` — arbitrary-precision `numeric`. The sibling
    /// of [`FieldKind::Decimal`] for values past rust_decimal's ~28-digit
    /// ceiling. Postgres-only.
    BigDecimal,
    /// `Option<bigdecimal::BigDecimal>` — nullable arbitrary-precision numeric.
    NullableBigDecimal,
    /// `rust_decimal::Decimal` with `#[umbral(precision = N, scale = M)]` —
    /// `numeric(N, M)` instead of the `(19, 4)` default. Carries `(precision,
    /// scale)`. Same rust_decimal codec as `Decimal`.
    DecimalN(u16, u16),
    NullableDecimalN(u16, u16),
    /// `umbral::orm::Slug` — TEXT with `[A-Za-z0-9_-]+` validation.
    /// Closes BUG-11. Storage is the inner String; the `text_format`
    /// marker on FieldSpec carries the validator selector.
    Slug,
    /// `umbral::orm::Email` — TEXT with structural email validation.
    /// Closes BUG-12.
    Email,
    /// `umbral::orm::Url` — TEXT with `http(s)://...` validation.
    /// Closes BUG-13.
    Url,
    /// `umbral::orm::FileField` — TEXT storing a storage key. Storage is
    /// plain TEXT (the key string); the default `widget = "file"` tells
    /// the admin to render a file input. Backed by a `String` newtype,
    /// so the column const + bind/decode behave exactly like `String`.
    FileField,
    /// `Option<FileField>` — a nullable file column.
    NullableFileField,
    /// `umbral::orm::ImageField` — a `FileField` with the default
    /// `widget = "image"` (image preview in the admin). Same TEXT
    /// storage + bind/decode as `FileField`.
    ImageField,
    /// `Option<ImageField>` — a nullable image column.
    NullableImageField,
    /// `umbral::orm::Masked<String>` — an encrypt-at-rest TEXT column.
    /// Stored as base64 ciphertext (the sqlx `Encode` impl seals on
    /// write); the default `widget = "masked"` tells the admin to render
    /// it redacted.
    Masked,
    /// `Option<Masked<String>>` — a nullable masked column.
    NullableMasked,
    /// Catch-all: not a recognised M3 catalogue type, or one of the
    /// explicitly-rejected wide / unsigned ints. Carries the exact
    /// diagnostic to emit at the field's span.
    Unsupported(UnsupportedReason),
}

/// Element kinds the derive recognises inside `Vec<T>`. Mirrors the
/// `umbral::orm::ArrayElement` enum the framework re-exports — the
/// macro can't reach into `umbral-core` at expand time so the catalogue
/// is duplicated, with the `sql_type_tokens` body emitting the right
/// The parsed `#[umbral(geometry|geography = "...", srid = N)]` attributes for
/// a PostGIS spatial field. `modifier` is the GeometryKind variant *name*
/// (`Point`, `MultiPolygon`, …, or `Geometry` for unconstrained); `srid`
/// defaults to 4326; `geography` selects the geography variant over geometry.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GeomSpec {
    modifier: String,
    srid: i32,
    geography: bool,
}

/// `ArrayElement::Foo` for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArrayElementKind {
    SmallInt,
    Integer,
    BigInt,
    Real,
    Double,
    Boolean,
    Text,
    Uuid,
}

/// Why a field was rejected. Splits the catch-all so the diagnostic
/// can point the user at the right answer (use `i64` instead of `u64`,
/// or look at the catalogue table for an exotic type).
enum UnsupportedReason {
    /// `i128`, `u64`, `u128`, including their `Option<...>` wrappers.
    /// Worth a specific message because the issue is "no SQL backend
    /// handles this natively," not "type unrecognised."
    WideOrUnsignedInt,
    /// Everything else off the catalogue. Generic message pointing at
    /// spec 04.
    NotInCatalogue,
    /// Same as `NotInCatalogue` but the user wrote `Option<T>` of a
    /// recognised base type, so we can be slightly more specific. Kept
    /// as a separate variant so the error wording can be tuned without
    /// reshuffling the main switch.
    NullableOfWide,
}

impl FieldKind {
    /// The `(SqlType expression, nullable bool literal)` to splice into
    /// a `FieldSpec` for this kind, or `None` for `Unsupported`.
    fn sql_type_tokens(&self) -> Option<(TokenStream2, TokenStream2)> {
        let sql = match self {
            FieldKind::SmallInt | FieldKind::NullableSmallInt => {
                quote!(::umbral::orm::SqlType::SmallInt)
            }
            FieldKind::Integer | FieldKind::NullableInteger => {
                quote!(::umbral::orm::SqlType::Integer)
            }
            FieldKind::BigInt | FieldKind::NullableBigInt => quote!(::umbral::orm::SqlType::BigInt),
            FieldKind::Real | FieldKind::NullableReal => quote!(::umbral::orm::SqlType::Real),
            FieldKind::Double | FieldKind::NullableDouble => quote!(::umbral::orm::SqlType::Double),
            FieldKind::Bool | FieldKind::NullableBool => quote!(::umbral::orm::SqlType::Boolean),
            FieldKind::Str | FieldKind::NullableStr => quote!(::umbral::orm::SqlType::Text),
            // BUG-11/12/13: validator wrappers store as TEXT. The
            // FieldSpec.text_format marker (emitted in the field
            // loop below) tells downstream consumers which
            // validator runs / which OpenAPI format to emit.
            FieldKind::Slug | FieldKind::Email | FieldKind::Url => {
                quote!(::umbral::orm::SqlType::Text)
            }
            // FileField / ImageField are TEXT columns storing a storage
            // key. The discrimination (file vs image) is carried by the
            // default `widget`, not the SqlType — both are plain TEXT.
            FieldKind::FileField
            | FieldKind::NullableFileField
            | FieldKind::ImageField
            | FieldKind::NullableImageField
            | FieldKind::Masked
            | FieldKind::NullableMasked => {
                quote!(::umbral::orm::SqlType::Text)
            }
            FieldKind::Date | FieldKind::NullableDate => quote!(::umbral::orm::SqlType::Date),
            FieldKind::Time | FieldKind::NullableTime => quote!(::umbral::orm::SqlType::Time),
            FieldKind::DateTime | FieldKind::NullableDateTime => {
                quote!(::umbral::orm::SqlType::Timestamptz)
            }
            FieldKind::NaiveDateTime | FieldKind::NullableNaiveDateTime => {
                quote!(::umbral::orm::SqlType::Timestamp)
            }
            FieldKind::Uuid | FieldKind::NullableUuid => quote!(::umbral::orm::SqlType::Uuid),
            FieldKind::Json | FieldKind::NullableJson => quote!(::umbral::orm::SqlType::Json),
            FieldKind::Array(elem) | FieldKind::NullableArray(elem) => {
                let elem_tokens = array_element_tokens(*elem);
                quote!(::umbral::orm::SqlType::Array(#elem_tokens))
            }
            FieldKind::Inet | FieldKind::NullableInet => quote!(::umbral::orm::SqlType::Inet),
            FieldKind::Cidr | FieldKind::NullableCidr => quote!(::umbral::orm::SqlType::Cidr),
            FieldKind::MacAddr | FieldKind::NullableMacAddr => {
                quote!(::umbral::orm::SqlType::MacAddr)
            }
            FieldKind::Xml | FieldKind::NullableXml => quote!(::umbral::orm::SqlType::Xml),
            FieldKind::Ltree | FieldKind::NullableLtree => quote!(::umbral::orm::SqlType::Ltree),
            FieldKind::Bit | FieldKind::NullableBit => quote!(::umbral::orm::SqlType::Bit),
            FieldKind::FullText | FieldKind::NullableFullText => {
                quote!(::umbral::orm::SqlType::FullText)
            }
            FieldKind::ForeignKey(_) | FieldKind::NullableForeignKey(_) => {
                quote!(::umbral::orm::SqlType::ForeignKey)
            }
            FieldKind::MultiChoice(_) => quote!(::umbral::orm::SqlType::Text),
            FieldKind::Bytes | FieldKind::NullableBytes => quote!(::umbral::orm::SqlType::Bytes),
            FieldKind::Decimal | FieldKind::NullableDecimal => {
                quote!(::umbral::orm::SqlType::Decimal)
            }
            FieldKind::BigDecimal | FieldKind::NullableBigDecimal => {
                quote!(::umbral::orm::SqlType::BigDecimal)
            }
            FieldKind::DecimalN(precision, scale)
            | FieldKind::NullableDecimalN(precision, scale) => {
                quote!(::umbral::orm::SqlType::DecimalN(::umbral::orm::DecimalSpec {
                    precision: #precision,
                    scale: #scale,
                }))
            }
            FieldKind::Geometry(g) | FieldKind::NullableGeometry(g) => {
                let kind_ident = format_ident!("{}", g.modifier);
                let srid = g.srid;
                let variant = if g.geography {
                    format_ident!("Geography")
                } else {
                    format_ident!("Geometry")
                };
                quote!(::umbral::orm::SqlType::#variant(::umbral::orm::GeometrySpec {
                    kind: ::umbral::orm::GeometryKind::#kind_ident,
                    srid: #srid,
                }))
            }
            // BUG-16: M2M fields have no column on the parent table. They
            // are skipped before reaching this point; the arm exists only
            // to keep the match exhaustive.
            FieldKind::Many2Many(_) => return None,
            FieldKind::ReverseSet(_) => return None,
            FieldKind::OneToOne(_) => return None,
            FieldKind::Unsupported(_) => return None,
        };
        let nullable = if self.is_nullable() {
            quote!(true)
        } else {
            quote!(false)
        };
        Some((sql, nullable))
    }

    fn is_nullable(&self) -> bool {
        matches!(
            self,
            FieldKind::NullableSmallInt
                | FieldKind::NullableInteger
                | FieldKind::NullableBigInt
                | FieldKind::NullableReal
                | FieldKind::NullableDouble
                | FieldKind::NullableBool
                | FieldKind::NullableStr
                | FieldKind::NullableDate
                | FieldKind::NullableTime
                | FieldKind::NullableDateTime
                | FieldKind::NullableNaiveDateTime
                | FieldKind::NullableUuid
                | FieldKind::NullableJson
                | FieldKind::NullableArray(_)
                | FieldKind::NullableInet
                | FieldKind::NullableCidr
                | FieldKind::NullableMacAddr
                | FieldKind::NullableXml
                | FieldKind::NullableLtree
                | FieldKind::NullableBit
                | FieldKind::NullableFullText
                | FieldKind::NullableForeignKey(_)
                | FieldKind::NullableBytes
                | FieldKind::NullableFileField
                | FieldKind::NullableImageField
                | FieldKind::NullableMasked
                | FieldKind::NullableDecimal
                | FieldKind::NullableBigDecimal
                | FieldKind::NullableDecimalN(..)
                | FieldKind::NullableGeometry(_)
        )
    }

    /// The diagnostic to emit when this kind is `Unsupported`. Returns
    /// a fixed `&'static str`; non-`Unsupported` kinds shouldn't reach
    /// here, so they get a placeholder.
    fn error_message(&self) -> &'static str {
        match self {
            FieldKind::Unsupported(UnsupportedReason::WideOrUnsignedInt) => {
                "umbral M3 doesn't support 128-bit ints or u64 (no SQL backend handles \
                 them natively); use i64 or u32"
            }
            FieldKind::Unsupported(UnsupportedReason::NullableOfWide) => {
                "umbral M3 doesn't support 128-bit ints or u64 (no SQL backend handles \
                 them natively); use Option<i64> or Option<u32>"
            }
            FieldKind::Unsupported(UnsupportedReason::NotInCatalogue) => {
                "umbral M3 doesn't yet support this field type; see \
                 docs/specs/04-orm-model-and-fields.md for the M3 type catalogue"
            }
            _ => "unreachable: error_message called on a supported FieldKind",
        }
    }
}

/// Inspect a `syn::Type` and pick its `FieldKind`.
///
/// Type detection here is name-based: a path's *last* segment ident is
/// what matters. That means the derive sees through `chrono::DateTime`,
/// `DateTime`, and `::chrono::DateTime` identically — the user can write
/// any of them and the derive does the right thing. Same trick for
/// `uuid::Uuid`, `chrono::NaiveDate`, and `chrono::NaiveTime`.
fn classify_field_type(ty: &Type) -> FieldKind {
    // Plain primitives first. The catalogue spells out which Rust int
    // widths land in which SqlType slot; smaller unsigned ints fold up
    // into the next larger signed slot (u8 -> SmallInt, u16 -> Integer,
    // u32 -> BigInt).
    if type_is_ident(ty, "i8") || type_is_ident(ty, "i16") || type_is_ident(ty, "u8") {
        return FieldKind::SmallInt;
    }
    if type_is_ident(ty, "i32") || type_is_ident(ty, "u16") {
        return FieldKind::Integer;
    }
    if type_is_ident(ty, "i64") || type_is_ident(ty, "u32") {
        return FieldKind::BigInt;
    }
    if type_is_ident(ty, "f32") {
        return FieldKind::Real;
    }
    if type_is_ident(ty, "f64") {
        return FieldKind::Double;
    }
    if type_is_ident(ty, "bool") {
        return FieldKind::Bool;
    }
    if type_is_ident(ty, "String") {
        return FieldKind::Str;
    }
    // BUG-11/12/13: the validator wrappers. All three lower to
    // `SqlType::Text` (the storage shape is plain TEXT); the
    // `text_format` marker carries the discrimination through to
    // OpenAPI / REST / the admin form.
    if type_is_ident(ty, "Slug") {
        return FieldKind::Slug;
    }
    if type_is_ident(ty, "Email") {
        return FieldKind::Email;
    }
    if type_is_ident(ty, "Url") {
        return FieldKind::Url;
    }
    // FileField / ImageField — TEXT storing a storage key. Matched by
    // leaf ident so both `FileField` (after `use umbral::orm::FileField`)
    // and `orm::FileField` resolve. The default widget is assigned in
    // the field loop from the FieldKind, so a bare `FileField` field
    // gets `widget = Some("file")` and `ImageField` gets
    // `Some("image")` unless `#[umbral(widget = "...")]` overrides.
    if type_is_ident(ty, "FileField") {
        return FieldKind::FileField;
    }
    if type_is_ident(ty, "ImageField") {
        return FieldKind::ImageField;
    }
    // `Masked<String>` — matched by leaf ident (it carries a generic arg,
    // so `type_is_ident`'s no-args check would reject it).
    if type_leaf_is(ty, "Masked") {
        return FieldKind::Masked;
    }
    if type_is_ident(ty, "NaiveDate") {
        return FieldKind::Date;
    }
    if type_is_ident(ty, "NaiveTime") {
        return FieldKind::Time;
    }
    // `NaiveDateTime` — a `TIMESTAMP` without time zone, distinct from
    // `DateTime<Utc>` below (checked first because `is_datetime_utc` keys on the
    // `DateTime` ident, which `NaiveDateTime` does not carry).
    if type_is_ident(ty, "NaiveDateTime") {
        return FieldKind::NaiveDateTime;
    }
    if is_datetime_utc(ty) {
        return FieldKind::DateTime;
    }
    if type_is_ident(ty, "Uuid") {
        return FieldKind::Uuid;
    }
    // `serde_json::Value` (the catalogue type for the Json variant).
    // Match by leaf ident so both bare `Value` (the local re-export) and
    // qualified `serde_json::Value` lower to `FieldKind::Json`.
    if is_serde_json_value(ty) {
        return FieldKind::Json;
    }
    // `Vec<u8>` is BLOB / BYTEA, not an array of small ints. Check
    // before the array catalogue so the `u8` element doesn't fall into
    // `Array(SmallInt)`.
    if is_vec_u8(ty) {
        return FieldKind::Bytes;
    }
    // `Vec<T>` for the Phase 4.1 Array catalogue. Postgres-only at
    // runtime; the field.backend system check fires at boot when
    // a model with an Array field is registered against SQLite.
    if let Some(kind) = vec_element_kind(ty) {
        return FieldKind::Array(kind);
    }
    // Phase 4.4 network-address types. `ipnetwork::IpNetwork` is the
    // Rust binding for both INET and CIDR; the default classification
    // is `Inet` (the more general type — host addresses with optional
    // netmask). Users who need the CIDR constraint switch via the
    // future `#[umbral(cidr)]` attribute or by writing the FieldSpec
    // by hand. `mac_address::MacAddress` covers MACADDR.
    if is_ipnetwork(ty) {
        return FieldKind::Inet;
    }
    if is_mac_address(ty) {
        return FieldKind::MacAddr;
    }
    // Phase 4.3 — `umbral::orm::TsVector`. The qualifier is `orm`
    // (matching the umbral facade re-export). Bare `TsVector` won't
    // pick up, same as the other qualified-leaf checks.
    if is_tsvector(ty) {
        return FieldKind::FullText;
    }
    if is_geometry_type(ty) {
        // Base kind; the `#[umbral(geometry|geography = ...)]` attribute refines
        // the subtype/SRID afterwards in the field-processing loop.
        return FieldKind::Geometry(default_geom_spec());
    }
    if is_bigdecimal(ty) {
        return FieldKind::BigDecimal;
    }
    if is_decimal(ty) {
        return FieldKind::Decimal;
    }
    // Gap 14 — `ForeignKey<T>`. Detected by the leaf ident `ForeignKey`
    // with exactly one generic type argument `T`. The qualifier check
    // accepts either `orm::ForeignKey` or bare `ForeignKey` to let user
    // code write `ForeignKey<User>` after `use umbral::orm::ForeignKey`.
    if let Some(inner) = foreign_key_inner(ty) {
        return FieldKind::ForeignKey(Box::new(inner.clone()));
    }
    // Gap 52 — `MultiChoice<E>`. Same leaf-ident matching as
    // `ForeignKey<T>`: bare `MultiChoice<E>` or `orm::MultiChoice<E>`
    // both work. The inner type must itself be `ChoiceField` at use
    // site; the macro only checks the path shape — the trait bound is
    // enforced when the emitted `<E as ChoiceField>::VALUES` reference
    // is type-checked.
    if let Some(inner) = multichoice_inner(ty) {
        return FieldKind::MultiChoice(Box::new(inner.clone()));
    }
    // BUG-16 — `M2M<T>`. Same leaf-ident matching as `ForeignKey<T>`.
    // Bare `M2M<T>` or `orm::M2M<T>` both work. No column on the
    // parent table; the migration engine auto-generates a junction table.
    if let Some(inner) = m2m_inner(ty) {
        return FieldKind::Many2Many(Box::new(inner.clone()));
    }
    // Gap #44 — `ReverseSet<C>` is a reverse-FK collection on the
    // parent. Same "no column on the parent table" shape as M2M.
    if let Some(inner) = reverse_set_inner(ty) {
        return FieldKind::ReverseSet(Box::new(inner.clone()));
    }
    if let Some(inner) = one_to_one_inner(ty) {
        return FieldKind::OneToOne(Box::new(inner.clone()));
    }
    if is_wide_or_unsigned_int(ty) {
        return FieldKind::Unsupported(UnsupportedReason::WideOrUnsignedInt);
    }

    if let Some(inner) = option_inner(ty) {
        // Gap 85 — `Option<M2M<T>>`. M2M is a relation, not a column;
        // there's no nullable variant because the junction-table model
        // already represents "no relation" as the absence of a row.
        // We treat `Option<M2M<T>>` exactly like `M2M<T>` so authors
        // who reflexively wrap relations in `Option` (as you would
        // for a nullable FK) don't hit an "unsupported type" error.
        if let Some(m2m_target) = m2m_inner(inner) {
            return FieldKind::Many2Many(Box::new(m2m_target.clone()));
        }
        if type_is_ident(inner, "i8") || type_is_ident(inner, "i16") || type_is_ident(inner, "u8") {
            return FieldKind::NullableSmallInt;
        }
        if type_is_ident(inner, "i32") || type_is_ident(inner, "u16") {
            return FieldKind::NullableInteger;
        }
        if type_is_ident(inner, "i64") || type_is_ident(inner, "u32") {
            return FieldKind::NullableBigInt;
        }
        if type_is_ident(inner, "f32") {
            return FieldKind::NullableReal;
        }
        if type_is_ident(inner, "f64") {
            return FieldKind::NullableDouble;
        }
        if type_is_ident(inner, "bool") {
            return FieldKind::NullableBool;
        }
        if type_is_ident(inner, "String") {
            return FieldKind::NullableStr;
        }
        if type_is_ident(inner, "FileField") {
            return FieldKind::NullableFileField;
        }
        if type_is_ident(inner, "ImageField") {
            return FieldKind::NullableImageField;
        }
        if type_leaf_is(inner, "Masked") {
            return FieldKind::NullableMasked;
        }
        if type_is_ident(inner, "NaiveDate") {
            return FieldKind::NullableDate;
        }
        if type_is_ident(inner, "NaiveTime") {
            return FieldKind::NullableTime;
        }
        if type_is_ident(inner, "NaiveDateTime") {
            return FieldKind::NullableNaiveDateTime;
        }
        if is_datetime_utc(inner) {
            return FieldKind::NullableDateTime;
        }
        if type_is_ident(inner, "Uuid") {
            return FieldKind::NullableUuid;
        }
        if is_serde_json_value(inner) {
            return FieldKind::NullableJson;
        }
        if is_vec_u8(inner) {
            return FieldKind::NullableBytes;
        }
        if let Some(kind) = vec_element_kind(inner) {
            return FieldKind::NullableArray(kind);
        }
        if is_ipnetwork(inner) {
            return FieldKind::NullableInet;
        }
        if is_mac_address(inner) {
            return FieldKind::NullableMacAddr;
        }
        if is_tsvector(inner) {
            return FieldKind::NullableFullText;
        }
        if is_geometry_type(inner) {
            return FieldKind::NullableGeometry(default_geom_spec());
        }
        if is_bigdecimal(inner) {
            return FieldKind::NullableBigDecimal;
        }
        if is_decimal(inner) {
            return FieldKind::NullableDecimal;
        }
        if let Some(fk_inner) = foreign_key_inner(inner) {
            return FieldKind::NullableForeignKey(Box::new(fk_inner.clone()));
        }
        if is_wide_or_unsigned_int(inner) {
            return FieldKind::Unsupported(UnsupportedReason::NullableOfWide);
        }
        return FieldKind::Unsupported(UnsupportedReason::NotInCatalogue);
    }

    FieldKind::Unsupported(UnsupportedReason::NotInCatalogue)
}

/// If `ty` is `ForeignKey<T>` (with or without the `orm::` qualifier),
/// return the inner type `T`. Returns `None` for any other type.
///
/// Matches the leaf segment ident `ForeignKey` with exactly one generic
/// type argument. We don't require the `orm::` qualifier so user code
/// that writes `use umbral::orm::ForeignKey; field: ForeignKey<User>` works.
fn foreign_key_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    if last.ident != "ForeignKey" {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return None;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let inner = type_args.next()?;
    if type_args.next().is_some() {
        return None; // more than one type arg — not our ForeignKey
    }
    Some(inner)
}

/// If `ty` is `MultiChoice<E>` (with or without the `orm::` qualifier),
/// return the inner enum type `E`. Returns `None` otherwise. The shape
/// check mirrors [`foreign_key_inner`] — leaf ident match plus a single
/// type argument.
fn multichoice_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    if last.ident != "MultiChoice" {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return None;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let inner = type_args.next()?;
    if type_args.next().is_some() {
        return None;
    }
    Some(inner)
}

/// If `ty` is `OneToOne<C>`, return the inner child model type
/// `C`. Returns `None` otherwise. Mirrors [`m2m_inner`] /
/// [`reverse_set_inner`].
fn one_to_one_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    if last.ident != "OneToOne" {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return None;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let inner = type_args.next()?;
    if type_args.next().is_some() {
        return None;
    }
    Some(inner)
}

/// If `ty` is `ReverseSet<C>` (gap #44), return the inner child
/// model type `C`. Returns `None` otherwise. Mirrors
/// [`m2m_inner`] — leaf ident `ReverseSet` plus one generic arg.
fn reverse_set_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    if last.ident != "ReverseSet" {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return None;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let inner = type_args.next()?;
    if type_args.next().is_some() {
        return None;
    }
    Some(inner)
}

/// If `ty` is `M2M<T>` or `M2M<T, P>` (with or without the `orm::`
/// qualifier), return the inner model type `T`. Returns `None`
/// otherwise. Mirrors [`foreign_key_inner`] on the leaf ident `M2M`.
///
/// The optional second type arg `P` is the parent model's PK type (PK
/// lift — `M2M<Tag, String>` for a String-PK parent). The macro doesn't
/// need to extract it: the field's own declared type carries it, and the
/// emitted code calls the field's `P`-generic methods. We only reject a
/// spurious third type arg.
fn m2m_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    if last.ident != "M2M" {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return None;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let inner = type_args.next()?;
    let _optional_parent_pk = type_args.next(); // M2M<T, P> — P ignored here
    if type_args.next().is_some() {
        return None; // M2M<T, P, ?> is not a thing
    }
    Some(inner)
}

/// True when this field is a reverse relation the Form derive must
/// skip silently (no `#[umbral(noform)]` required): a `ReverseSet<C>`
/// or a reverse `OneToOne<T>` (the `#[sqlx(skip)]` back-pointer
/// variant). A forward `OneToOne<T>` (no `#[sqlx(skip)]`) is a unique
/// FK and is NOT skipped — it becomes a ModelChoice (Task 4).
/// Shared skip decision for `#[derive(Form)]` so `expand_form` and its
/// generated `fields()` method never drift (gaps7 #65 / MACROS-2).
fn should_skip_for_form(
    field: &syn::Field,
    field_name: &str,
    model_attr: &UmbralFieldAttr,
) -> bool {
    let is_implicit_pk = field_name == "id";
    model_attr.noform
        || model_attr.primary_key
        || model_attr.auto_now
        || model_attr.auto_now_add
        || model_attr.auto_uuid
        || is_implicit_pk
        // `#[umbral(privileged)]` is the default-deny mass-assignment guard
        // (is_superuser / is_staff / ownership FKs).
        || model_attr.privileged
        // Masked (encrypted secret) fields are server-set, never user-submittable.
        || form_field_is_masked(&field.ty)
        || form_is_reverse_relation(field)
}

fn form_is_reverse_relation(field: &syn::Field) -> bool {
    if reverse_set_inner(&field.ty).is_some() {
        return true;
    }
    if one_to_one_inner(&field.ty).is_some() && has_sqlx_skip(&field.attrs) {
        return true;
    }
    false
}

/// If `ty` is `Vec<T>` and `T` is one of the [`ArrayElementKind`]
/// Return `true` when `ty` is `Vec<u8>` specifically. Used to route
/// byte payloads to `SqlType::Bytes` before the array catalogue
/// classifies `u8` as a small int.
fn is_vec_u8(ty: &Type) -> bool {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return false;
    };
    let Some(last) = path.segments.last() else {
        return false;
    };
    if last.ident != "Vec" {
        return false;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return false;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let Some(inner) = type_args.next() else {
        return false;
    };
    if type_args.next().is_some() {
        return false;
    }
    type_is_ident(inner, "u8")
}

/// catalogue types, return that kind. Returns `None` otherwise
/// (including for `Vec<i128>`, `Vec<Vec<T>>`, `Vec<Option<T>>`,
/// `Vec<NaiveDate>` — all currently off the catalogue).
fn vec_element_kind(ty: &Type) -> Option<ArrayElementKind> {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    if last.ident != "Vec" {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return None;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let inner = type_args.next()?;
    if type_args.next().is_some() {
        return None;
    }
    // Inner type catalogue. Keep these in lockstep with the
    // ArrayElementKind enum and the `umbral::orm::ArrayElement`
    // variants. Date/Time/Timestamptz/Json deliberately not yet
    // recognised — their cross-backend binding semantics need a
    // deliberate pass.
    //
    // `u8` is excluded here: `Vec<u8>` is BLOB / BYTEA (handled by
    // `is_vec_u8` and `FieldKind::Bytes`), not an array of small ints.
    if type_is_ident(inner, "i8") || type_is_ident(inner, "i16") {
        return Some(ArrayElementKind::SmallInt);
    }
    if type_is_ident(inner, "i32") || type_is_ident(inner, "u16") {
        return Some(ArrayElementKind::Integer);
    }
    if type_is_ident(inner, "i64") || type_is_ident(inner, "u32") {
        return Some(ArrayElementKind::BigInt);
    }
    if type_is_ident(inner, "f32") {
        return Some(ArrayElementKind::Real);
    }
    if type_is_ident(inner, "f64") {
        return Some(ArrayElementKind::Double);
    }
    if type_is_ident(inner, "bool") {
        return Some(ArrayElementKind::Boolean);
    }
    if type_is_ident(inner, "String") {
        return Some(ArrayElementKind::Text);
    }
    if type_is_ident(inner, "Uuid") {
        return Some(ArrayElementKind::Uuid);
    }
    None
}

/// The `ArrayElement::Foo` tokens for one `ArrayElementKind`. Used by
/// `sql_type_tokens` to splice the right variant under
/// `SqlType::Array(...)`.
fn array_element_tokens(kind: ArrayElementKind) -> TokenStream2 {
    match kind {
        ArrayElementKind::SmallInt => quote!(::umbral::orm::ArrayElement::SmallInt),
        ArrayElementKind::Integer => quote!(::umbral::orm::ArrayElement::Integer),
        ArrayElementKind::BigInt => quote!(::umbral::orm::ArrayElement::BigInt),
        ArrayElementKind::Real => quote!(::umbral::orm::ArrayElement::Real),
        ArrayElementKind::Double => quote!(::umbral::orm::ArrayElement::Double),
        ArrayElementKind::Boolean => quote!(::umbral::orm::ArrayElement::Boolean),
        ArrayElementKind::Text => quote!(::umbral::orm::ArrayElement::Text),
        ArrayElementKind::Uuid => quote!(::umbral::orm::ArrayElement::Uuid),
    }
}

/// True when `ty` is `ipnetwork::IpNetwork`. Phase 4.4 INET / CIDR
/// catalogue type. Matches the leaf ident `IpNetwork` with the
/// qualifier `ipnetwork` to avoid colliding with other crates that
/// might also define a leaf type called `IpNetwork`.
fn is_ipnetwork(ty: &Type) -> bool {
    is_qualified_leaf(ty, "ipnetwork", "IpNetwork")
}

/// True when `ty` is `mac_address::MacAddress`. Phase 4.4 MACADDR
/// catalogue type.
fn is_mac_address(ty: &Type) -> bool {
    is_qualified_leaf(ty, "mac_address", "MacAddress")
}

/// True when `ty` is `umbral::orm::TsVector` (or `orm::TsVector` with
/// the facade re-export). Phase 4.3 FullText catalogue type. The
/// qualifier check accepts either `orm` (when user writes
/// `umbral::orm::TsVector`) — i.e. the leaf parent matches `orm`.
fn is_tsvector(ty: &Type) -> bool {
    is_qualified_leaf(ty, "orm", "TsVector")
}

/// True when `ty` is `rust_decimal::Decimal`. Closes BUG-10 from
/// `bugs/tests/testBugs.md`. The qualifier `rust_decimal` is part
/// of the match so a bare `Decimal` (which could be another
/// crate's type) doesn't get auto-classified.
fn is_decimal(ty: &Type) -> bool {
    is_qualified_leaf(ty, "rust_decimal", "Decimal")
}

/// True when `ty` is `bigdecimal::BigDecimal` — the arbitrary-precision
/// numeric sibling of [`is_decimal`]. The `bigdecimal` qualifier is part of
/// the match so a bare `BigDecimal` from another crate isn't auto-classified.
/// Checked before `is_decimal` in the classifier so the more-specific
/// arbitrary-precision type wins.
fn is_bigdecimal(ty: &Type) -> bool {
    is_qualified_leaf(ty, "bigdecimal", "BigDecimal")
}

/// True when `ty` is the PostGIS `umbral::orm::gis::Geometry` newtype — the
/// segment before the leaf is `gis`. Its subtype + SRID come from the
/// `#[umbral(geometry|geography = ...)]` attribute, refined after this base
/// classification.
fn is_geometry_type(ty: &Type) -> bool {
    is_qualified_leaf(ty, "gis", "Geometry")
}

/// The default spatial spec (unconstrained geometry, WGS84) used before the
/// field attribute refines it.
fn default_geom_spec() -> GeomSpec {
    GeomSpec {
        modifier: "Geometry".to_string(),
        srid: 4326,
        geography: false,
    }
}

/// Map a `#[umbral(geometry = "point")]` attribute value to the `GeometryKind`
/// variant *name* used both in the emitted `SqlType` tokens and the DDL.
/// Returns `None` for an unknown spelling.
fn geom_kind_variant_name(modifier: &str) -> Option<&'static str> {
    Some(match modifier.to_ascii_lowercase().as_str() {
        "geometry" | "" => "Geometry",
        "point" => "Point",
        "linestring" => "LineString",
        "polygon" => "Polygon",
        "multipoint" => "MultiPoint",
        "multilinestring" => "MultiLineString",
        "multipolygon" => "MultiPolygon",
        "geometrycollection" => "GeometryCollection",
        _ => return None,
    })
}

/// True when `ty` is a path ending in `qualifier::leaf` with no
/// generic arguments on the leaf. The qualifier check is positional
/// — the segment immediately before the leaf has to match. Used by
/// `is_serde_json_value`, `is_ipnetwork`, `is_mac_address` so they
/// all share one definition of "qualified-leaf match."
fn is_qualified_leaf(ty: &Type, qualifier: &str, leaf: &str) -> bool {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return false;
    };
    let segments: Vec<&syn::PathSegment> = path.segments.iter().collect();
    let Some(last) = segments.last() else {
        return false;
    };
    if last.ident != leaf || !matches!(last.arguments, PathArguments::None) {
        return false;
    }
    // The qualifier is required so a bare `IpNetwork` (which could
    // be from any crate) isn't silently misclassified. Users opt in
    // by writing `ipnetwork::IpNetwork` explicitly.
    if segments.len() < 2 {
        return false;
    }
    let prev = segments[segments.len() - 2];
    prev.ident == qualifier
}

/// True when `ty` is `serde_json::Value` (regardless of the path
/// True when `ty` is `serde_json::Value` (with an optional leading
/// crate/path prefix). Bare `Value` is too ambiguous to pick up
/// automatically, so the path must have at least two segments ending
/// with `serde_json::Value`. Conservatively false on a bare `Value`
/// ident; users opt in by writing `serde_json::Value` in the struct.
fn is_serde_json_value(ty: &Type) -> bool {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return false;
    };
    let segments: Vec<&syn::PathSegment> = path.segments.iter().collect();
    let Some(last) = segments.last() else {
        return false;
    };
    if last.ident != "Value" || !matches!(last.arguments, PathArguments::None) {
        return false;
    }
    // Require a path qualifier so the user wrote `serde_json::Value`
    // or `::serde_json::Value`. A bare `Value` is ambiguous (it could
    // be `bytes::Value`, `prost::Value`, etc.) and we don't want to
    // silently misclassify those.
    if segments.len() < 2 {
        return false;
    }
    let prev = segments[segments.len() - 2];
    prev.ident == "serde_json"
}

/// True for the int widths explicitly off the M3 catalogue: `i128`,
/// `u64`, `u128`. Used to pick the targeted diagnostic.
fn is_wide_or_unsigned_int(ty: &Type) -> bool {
    type_is_ident(ty, "i128") || type_is_ident(ty, "u64") || type_is_ident(ty, "u128")
}

/// True when `ty` is a path whose last segment ident equals `name` and
/// carries no generic arguments. Used for plain types like `i64`,
/// `String`, `Uuid`, `NaiveDate`.
fn type_is_ident(ty: &Type, name: &str) -> bool {
    if let Type::Path(TypePath { qself: None, path }) = ty
        && let Some(last) = path.segments.last()
    {
        return last.ident == name && matches!(last.arguments, PathArguments::None);
    }
    false
}

/// True when `ty` is a path whose last segment ident equals `name`,
/// *regardless* of generic arguments. Used for framework wrapper types
/// whose inner is fixed, like `Masked<String>` — `type_is_ident` rejects
/// those because they carry a `PathArguments::AngleBracketed`.
/// Is this field a `Masked<T>` — including `Option<Masked<T>>`?
///
/// Encryption at rest exists so the plaintext is not lying around. Handing it to a client
/// over an API would defeat the entire point, so a masked field is `secret` by construction
/// rather than by annotation: opt-in secrecy fails the first time someone forgets, and the
/// person adding a `Masked` field is exactly the person with the most to lose.
fn is_masked_field(ty: &Type) -> bool {
    if type_leaf_is(ty, "Masked") {
        return true;
    }
    option_inner(ty).is_some_and(|inner| type_leaf_is(inner, "Masked"))
}

fn type_leaf_is(ty: &Type, name: &str) -> bool {
    if let Type::Path(TypePath { qself: None, path }) = ty
        && let Some(last) = path.segments.last()
    {
        return last.ident == name;
    }
    false
}

/// Which file/image newtype a Form field is, and whether it's nullable.
/// The Form derive constructs the value from the submitted storage-key
/// string (`FileField::from(key)` / `ImageField::from(key)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileFormKind {
    File,
    Image,
}

/// Classify a Form field's type as a `FileField` / `ImageField` (or
/// `Option<…>` of either), matched by leaf ident so both `FileField`
/// (after `use umbral::orm::FileField`) and `orm::FileField` resolve.
/// Returns `(kind, is_option)`; `None` for any other type so the
/// generic `classify_form_field_type` path handles it.
fn classify_file_form_field(ty: &Type) -> Option<(FileFormKind, bool)> {
    let leaf = option_inner_type(ty).unwrap_or(ty);
    let is_option = option_inner_type(ty).is_some();
    if type_is_ident(leaf, "FileField") {
        Some((FileFormKind::File, is_option))
    } else if type_is_ident(leaf, "ImageField") {
        Some((FileFormKind::Image, is_option))
    } else {
        None
    }
}

/// True when `ty` is `DateTime<Utc>` (regardless of the path prefix).
///
/// The derive only commits to recognising the `chrono::DateTime<chrono::Utc>`
/// shape — `DateTime<Local>` and `NaiveDateTime` aren't in the M3
/// catalogue. We check the outer last segment is `DateTime` with one
/// generic argument whose last segment is `Utc`.
fn is_datetime_utc(ty: &Type) -> bool {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return false;
    };
    let Some(last) = path.segments.last() else {
        return false;
    };
    if last.ident != "DateTime" {
        return false;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return false;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let first = match type_args.next() {
        Some(t) => t,
        None => return false,
    };
    if type_args.next().is_some() {
        return false;
    }
    let Type::Path(TypePath { path: inner, .. }) = first else {
        return false;
    };
    inner
        .segments
        .last()
        .is_some_and(|s| s.ident == "Utc" && matches!(s.arguments, PathArguments::None))
}

/// If `ty` is `Option<T>` for some `T`, return a reference to that `T`.
///
/// Name-based the same way `is_datetime_utc` is: the last path segment
/// has to be `Option` with exactly one type argument. Aliased options
/// (e.g. `MyOpt<i64>`) don't match — that's the right call because the
/// derive doesn't know which aliases mean "nullable."
/// True when `ty` is syntactically `Option<...>`. Used to reject
/// `#[umbral(choices)] field: Option<T>` at derive time (v1 limitation).
fn is_option_type(ty: &Type) -> bool {
    option_inner(ty).is_some()
}

fn option_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    if last.ident != "Option" {
        return None;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return None;
    };
    let mut type_args = args.args.iter().filter_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    });
    let inner = type_args.next()?;
    if type_args.next().is_some() {
        return None;
    }
    Some(inner)
}

/// Build the `pub const FOO: ::umbral::orm::column::FooCol<Self> =
/// FooCol::new("foo");` declaration for one field.
///
/// The const name is `SCREAMING_SNAKE_CASE(field_name)`. The column type
/// is chosen by `FieldKind`. Column type idents are produced via
/// `format_ident!` and spliced into a fully-qualified `::umbral::orm::column::...`
/// path so the emitted module needs no `use` imports — every plugin or
/// user crate that derives `Model` gets the same path resolution.
/// Map a field's `FieldKind` to the query-column type ident
/// (`IntCol`, `DateTimeCol`, `NullableStrCol`, …) under
/// `::umbral::orm::column`. Returns `None` for kinds that own no scalar
/// column const (M2M / reverse relations / unsupported), which the
/// callers translate into "emit nothing". Shared by `column_const_for`
/// (a model's own fields) and the `ModelBase` derive's base-cols macro
/// (gaps5 #105).
fn col_type_ident(kind: &FieldKind) -> Option<syn::Ident> {
    let ident = match kind {
        FieldKind::SmallInt | FieldKind::Integer | FieldKind::BigInt => format_ident!("IntCol"),
        FieldKind::Real | FieldKind::Double => format_ident!("F64Col"),
        FieldKind::Bool => format_ident!("BoolCol"),
        FieldKind::Str => format_ident!("StrCol"),
        FieldKind::Slug | FieldKind::Email | FieldKind::Url => format_ident!("StrCol"),
        FieldKind::Date => format_ident!("DateCol"),
        FieldKind::Time => format_ident!("TimeCol"),
        FieldKind::DateTime => format_ident!("DateTimeCol"),
        FieldKind::NaiveDateTime => format_ident!("NaiveDateTimeCol"),
        FieldKind::Uuid => format_ident!("UuidCol"),
        FieldKind::NullableSmallInt | FieldKind::NullableInteger | FieldKind::NullableBigInt => {
            format_ident!("NullableIntCol")
        }
        FieldKind::NullableReal | FieldKind::NullableDouble => format_ident!("NullableF64Col"),
        FieldKind::NullableBool => format_ident!("NullableBoolCol"),
        FieldKind::NullableStr => format_ident!("NullableStrCol"),
        FieldKind::NullableDate => format_ident!("NullableDateCol"),
        FieldKind::NullableTime => format_ident!("NullableTimeCol"),
        FieldKind::NullableDateTime => format_ident!("NullableDateTimeCol"),
        FieldKind::NullableNaiveDateTime => format_ident!("NullableNaiveDateTimeCol"),
        FieldKind::NullableUuid => format_ident!("NullableUuidCol"),
        FieldKind::Json => format_ident!("JsonCol"),
        FieldKind::NullableJson => format_ident!("NullableJsonCol"),
        FieldKind::Array(_) => format_ident!("ArrayCol"),
        FieldKind::NullableArray(_) => format_ident!("NullableArrayCol"),
        FieldKind::Inet => format_ident!("InetCol"),
        FieldKind::NullableInet => format_ident!("NullableInetCol"),
        FieldKind::Cidr => format_ident!("CidrCol"),
        FieldKind::NullableCidr => format_ident!("NullableCidrCol"),
        FieldKind::MacAddr => format_ident!("MacAddrCol"),
        FieldKind::NullableMacAddr => format_ident!("NullableMacAddrCol"),
        FieldKind::Xml => format_ident!("XmlCol"),
        FieldKind::NullableXml => format_ident!("NullableXmlCol"),
        FieldKind::Ltree => format_ident!("LtreeCol"),
        FieldKind::NullableLtree => format_ident!("NullableLtreeCol"),
        FieldKind::Bit => format_ident!("BitCol"),
        FieldKind::NullableBit => format_ident!("NullableBitCol"),
        FieldKind::FullText => format_ident!("FullTextCol"),
        FieldKind::NullableFullText => format_ident!("NullableFullTextCol"),
        FieldKind::ForeignKey(_) => format_ident!("ForeignKeyCol"),
        FieldKind::NullableForeignKey(_) => format_ident!("NullableForeignKeyCol"),
        FieldKind::Bytes => format_ident!("BytesCol"),
        FieldKind::NullableBytes => format_ident!("NullableBytesCol"),
        FieldKind::FileField | FieldKind::ImageField => format_ident!("StrCol"),
        FieldKind::NullableFileField | FieldKind::NullableImageField => {
            format_ident!("NullableStrCol")
        }
        // Masked is a TEXT column storing ciphertext — referenceable as a
        // string column, though filtering by plaintext is meaningless.
        FieldKind::Masked => format_ident!("StrCol"),
        FieldKind::NullableMasked => format_ident!("NullableStrCol"),
        FieldKind::Decimal => format_ident!("DecimalCol"),
        FieldKind::NullableDecimal => format_ident!("NullableDecimalCol"),
        FieldKind::BigDecimal => format_ident!("BigDecimalCol"),
        FieldKind::Geometry(_) | FieldKind::NullableGeometry(_) => format_ident!("GeometryCol"),
        FieldKind::NullableBigDecimal => format_ident!("NullableBigDecimalCol"),
        FieldKind::DecimalN(..) => format_ident!("DecimalCol"),
        FieldKind::NullableDecimalN(..) => format_ident!("NullableDecimalCol"),
        // Relations / unsupported own no scalar column const.
        FieldKind::MultiChoice(_)
        | FieldKind::Many2Many(_)
        | FieldKind::ReverseSet(_)
        | FieldKind::OneToOne(_)
        | FieldKind::Unsupported(_) => return None,
    };
    Some(ident)
}

fn column_const_for(
    struct_name: &syn::Ident,
    module_name: &syn::Ident,
    field_name: &str,
    column_name: &str,
    field: &Field,
    kind: &FieldKind,
) -> (TokenStream2, TokenStream2) {
    // The const is NAMED after the Rust field (`post::AUTHOR`) but wraps the DB
    // COLUMN name (`author_id` under `#[sqlx(rename)]`), so a filter on the
    // const targets the real column.
    let const_ident = format_ident!("{}", to_screaming_snake_case(field_name));
    let span = field.ty.span();
    let Some(col_ident) = col_type_ident(kind) else {
        return (TokenStream2::new(), TokenStream2::new());
    };
    // The module-level const (`module::COL`), and its associated-const
    // alias on the struct (`Model::COL`) — gaps2 #38. The alias just points
    // at the module const, so there's one source of truth for the value.
    let module_const = quote_spanned! { span =>
        pub const #const_ident: ::umbral::orm::column::#col_ident<super::#struct_name> =
            ::umbral::orm::column::#col_ident::new(#column_name);
    };
    let assoc_const = quote_spanned! { span =>
        pub const #const_ident: ::umbral::orm::column::#col_ident<Self> =
            #module_name::#const_ident;
    };
    (module_const, assoc_const)
}

// `to_snake_case` is imported from `umbral_casing` at the top of this file.
// The local copy was removed in the gaps2 #77 consolidation refactor.

/// Convert `snake_case` (or anything mixed) to `SCREAMING_SNAKE_CASE`.
///
/// Routes through `to_snake_case` first so a struct field accidentally
/// named in camelCase (`publishedAt`) still produces `PUBLISHED_AT`. All
/// ASCII; non-ASCII characters pass through, uppercased where possible.
fn to_screaming_snake_case(name: &str) -> String {
    to_snake_case(name).to_ascii_uppercase()
}

/// Convert `snake_case` (or anything mixed) to `PascalCase`.
///
/// Routes through `to_snake_case` so a struct field already written in
/// PascalCase or camelCase round-trips cleanly. Used to build trait
/// names like `<Child><Field>Reverse` for gap 105's reverse-FK
/// emission. Non-ASCII pass through unchanged.
fn to_pascal_case(name: &str) -> String {
    let snake = to_snake_case(name);
    let mut out = String::with_capacity(snake.len());
    let mut capitalise_next = true;
    for c in snake.chars() {
        if c == '_' {
            capitalise_next = true;
            continue;
        }
        if capitalise_next {
            for u in c.to_uppercase() {
                out.push(u);
            }
            capitalise_next = false;
        } else {
            out.push(c);
        }
    }
    out
}

// =========================================================================
// `#[derive(Form)]` (FEATURES.md follow-on). Lowers a struct + per-field
// `#[form(...)]` attrs into an `impl umbral::forms::Form`. The validate /
// render bodies call into the Field primitives from umbral-core::forms;
// the macro only does compile-time wiring.
// =========================================================================

/// Derive `umbral::forms::Form` on a struct of named fields.
///
/// Field-type dispatch:
///
/// - `String` -> `Field::text(name)` (or `email`/`password` per attr)
/// - `i32` / `i64` / `u32` / `u64` -> `Field::integer(name)`
/// - `f32` / `f64` -> `Field::integer(name)` (numeric, accepts decimals)
/// - `bool` -> `Field::boolean(name)`
/// - `Option<T>` -> the inner type, marked `.optional()`
///
/// Per-field attribute keys (all under `#[form(...)]`):
///
/// - `min_length = N` / `max_length = N` -> add MinLength/MaxLength
/// - `email` -> use `Field::email`, adds the EmailFormat check
/// - `password` -> use `Field::password` (renders as `type="password"`)
/// - `optional` -> skip Required (forced on for `Option<T>`)
#[proc_macro_derive(Form, attributes(form))]
pub fn derive_form(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_form(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Per-field options parsed from `#[form(...)]`.
#[derive(Default)]
struct FormFieldAttr {
    email: bool,
    password: bool,
    optional: bool,
    min_length: Option<usize>,
    max_length: Option<usize>,
    /// gaps2 #19 follow-up — `#[form(phone)]` swaps the field
    /// ctor to `Field::phone` (E.164 regex + `<input type="tel">`).
    phone: bool,
    /// `#[form(url)]` — same shape as `phone` but for http(s) URLs.
    url: bool,
    /// `#[form(regex = "...")]` — arbitrary user-supplied pattern.
    /// Optionally paired with `#[form(message = "...")]` to
    /// customise the error string; defaults to a generic "doesn't
    /// match required format" otherwise. Composes with any of the
    /// preset format checks above: a `#[form(phone, regex = "...")]`
    /// declaration runs BOTH validators and reports BOTH errors
    /// when both fail.
    regex: Option<String>,
    regex_message: Option<String>,
    /// `#[form(label_field = "name")]` — overrides the column a
    /// `ModelChoice` / `ModelMultiChoice` `<select>` uses for option
    /// labels. Default is the target's first non-PK text column.
    label_field: Option<String>,
}

fn parse_form_attrs(attrs: &[syn::Attribute]) -> syn::Result<FormFieldAttr> {
    let mut out = FormFieldAttr::default();
    for attr in attrs {
        if !attr.path().is_ident("form") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("email") {
                out.email = true;
                Ok(())
            } else if meta.path.is_ident("phone") {
                out.phone = true;
                Ok(())
            } else if meta.path.is_ident("url") {
                out.url = true;
                Ok(())
            } else if meta.path.is_ident("regex") {
                let lit: syn::LitStr = meta.value()?.parse()?;
                out.regex = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("message") {
                let lit: syn::LitStr = meta.value()?.parse()?;
                out.regex_message = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("password") {
                out.password = true;
                Ok(())
            } else if meta.path.is_ident("optional") {
                out.optional = true;
                Ok(())
            } else if meta.path.is_ident("required") {
                // gaps2 #19: `required` is the explicit form of the
                // default behaviour. No-op (the derive already
                // emits Required unless `optional` is set), but
                // accepting it lets users spell the positive
                // declaration shape (`#[form(required, length(...))]`).
                Ok(())
            } else if meta.path.is_ident("min_length") {
                let lit: syn::LitInt = meta.value()?.parse()?;
                out.min_length = Some(lit.base10_parse()?);
                Ok(())
            } else if meta.path.is_ident("max_length") {
                let lit: syn::LitInt = meta.value()?.parse()?;
                out.max_length = Some(lit.base10_parse()?);
                Ok(())
            } else if meta.path.is_ident("length") {
                // gaps2 #19: combined `length(min = N, max = M)`
                // syntax (validator-crate style). Either bound is
                // optional — `length(min = 1)` and `length(max = 200)`
                // both work. Lowers to the same MinLength /
                // MaxLength validators the legacy `min_length` /
                // `max_length` keys produce.
                meta.parse_nested_meta(|inner| {
                    if inner.path.is_ident("min") {
                        let lit: syn::LitInt = inner.value()?.parse()?;
                        out.min_length = Some(lit.base10_parse()?);
                        Ok(())
                    } else if inner.path.is_ident("max") {
                        let lit: syn::LitInt = inner.value()?.parse()?;
                        out.max_length = Some(lit.base10_parse()?);
                        Ok(())
                    } else {
                        Err(inner.error("`length(...)` accepts `min = N` and `max = N`"))
                    }
                })?;
                Ok(())
            } else if meta.path.is_ident("label_field") {
                // `#[form(label_field = "name")]` — option-label column
                // override for a ModelChoice / ModelMultiChoice select.
                let lit: syn::LitStr = meta.value()?.parse()?;
                out.label_field = Some(lit.value());
                Ok(())
            } else {
                Err(meta.error(
                    "umbral::Form derive accepts `required`, `optional`, \
                     `email`, `password`, `phone`, `url`, `regex = \"...\"`, \
                     `min_length = N`, `max_length = N`, \
                     `length(min = N, max = M)`, `message = \"...\"`, \
                     `label_field = \"name\"`",
                ))
            }
        })?;
    }
    Ok(out)
}

/// Container-level `#[form(...)]` parsed off the struct attrs
/// (gaps2 #19). Currently carries one flag.
#[derive(Default)]
struct FormStructAttr {
    /// `#[form(normalize_strings)]` — auto-trim every `String` field
    /// before validation runs. Eliminates the per-field
    /// `form.name = form.name.trim().to_string()` boilerplate that
    /// every contact-form / signup-form handler ended up writing.
    /// Does NOT lowercase (some fields like usernames are case-
    /// sensitive); for email-style lowercasing, do it explicitly
    /// in a hand-written validator.
    normalize_strings: bool,
}

fn parse_form_struct_attrs(attrs: &[syn::Attribute]) -> syn::Result<FormStructAttr> {
    let mut out = FormStructAttr::default();
    for attr in attrs {
        if !attr.path().is_ident("form") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("normalize_strings") {
                out.normalize_strings = true;
                Ok(())
            } else {
                Err(meta.error("umbral::Form container-level attrs accept `normalize_strings`"))
            }
        })?;
    }
    Ok(out)
}

/// What kind of value the Rust field holds. Drives both the validator
/// builder selection AND the value-parsing code path.
#[derive(Clone, Copy)]
enum FormFieldKind {
    String,
    Integer,
    Float,
    Bool,
}

fn classify_form_field_type(ty: &syn::Type) -> Option<(FormFieldKind, bool)> {
    // Returns (kind, is_option). Option<T> peels one layer; the inner
    // type is what we classify against.
    if let Some(inner) = option_inner_type(ty) {
        let (kind, _) = classify_form_field_type(inner)?;
        return Some((kind, true));
    }
    if type_is_ident(ty, "String") {
        return Some((FormFieldKind::String, false));
    }
    if type_is_ident(ty, "i32")
        || type_is_ident(ty, "i64")
        || type_is_ident(ty, "u32")
        || type_is_ident(ty, "u64")
        || type_is_ident(ty, "i16")
        || type_is_ident(ty, "u16")
        || type_is_ident(ty, "i8")
        || type_is_ident(ty, "u8")
        || type_is_ident(ty, "isize")
        || type_is_ident(ty, "usize")
    {
        return Some((FormFieldKind::Integer, false));
    }
    if type_is_ident(ty, "f32") || type_is_ident(ty, "f64") {
        return Some((FormFieldKind::Float, false));
    }
    if type_is_ident(ty, "bool") {
        return Some((FormFieldKind::Bool, false));
    }
    None
}

/// True when `ty` is `Masked<…>` or `Option<Masked<…>>`. A `Masked`
/// column holds an encrypted secret; it is excluded from auto-generated
/// forms by default (treated as `#[umbral(noform)]`) because the generic
/// form pipeline can't safely round-trip a secret on *edit* — it can't
/// pre-fill the existing value, and a blank resubmit is ambiguous between
/// "no change" and "clear". Set masked fields in your handler with
/// `Masked::new(value)` instead.
fn form_field_is_masked(ty: &syn::Type) -> bool {
    let target = option_inner_type(ty).unwrap_or(ty);
    type_leaf_is(target, "Masked")
}

fn option_inner_type(ty: &syn::Type) -> Option<&syn::Type> {
    let syn::Type::Path(tp) = ty else {
        return None;
    };
    let seg = tp.path.segments.last()?;
    if seg.ident != "Option" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    for arg in &args.args {
        if let syn::GenericArgument::Type(inner) = arg {
            return Some(inner);
        }
    }
    None
}

// =========================================================================
// `#[task]` attribute macro.
//
// Turns an `async fn name(payload: PayloadType) -> Result<(), String>`
// into:
//   1. The original `async fn name(...)` unchanged.
//   2. A companion `pub fn register_name()` that calls
//      `::umbral_tasks::register_handler("name", wrapper)` where `wrapper`
//      is a generated `async fn(payload_json: &str) -> Result<(), String>`
//      that JSON-deserialises the payload via `serde_json::from_str` and
//      forwards to `name`.
//
// Optional: `#[task(name = "dotted.name")]` overrides the handler name
// used for registration (default: the function's Rust identifier).
//
// Constraints:
//   - Must be `async fn`.
//   - Must take exactly one parameter (the typed payload).
//   - Must return `Result<(), String>`.
//   Violations emit `compile_error!` with a targeted message.
// =========================================================================

/// Mark an `async fn` as an umbral background task.
///
/// The macro emits the original function unchanged and a companion
/// `register_<fn_name>()` function that registers the task handler with
/// `umbral_tasks::register_handler`. Call the companion at boot time from
/// `Plugin::on_ready` or your `main` function.
///
/// ```ignore
/// use serde::Deserialize;
///
/// #[derive(Deserialize)]
/// struct WelcomeEmailPayload {
///     user_id: i64,
///     locale: String,
/// }
///
/// #[umbral::task]
/// async fn send_welcome(payload: WelcomeEmailPayload) -> Result<(), String> {
///     // ... real work
///     Ok(())
/// }
///
/// // At boot:
/// register_send_welcome();
/// ```
///
/// Override the task name (the key stored in the handler registry) with:
///
/// ```ignore
/// #[umbral::task(name = "blog.send_welcome")]
/// async fn send_welcome(p: WelcomeEmailPayload) -> Result<(), String> { ... }
/// ```
#[proc_macro_attribute]
pub fn task(args: TokenStream, input: TokenStream) -> TokenStream {
    expand_task(args.into(), input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Parse optional `name = "..."` from the attribute args.
struct TaskArgs {
    name_override: Option<String>,
}

fn parse_task_args(args: TokenStream2) -> syn::Result<TaskArgs> {
    let mut out = TaskArgs {
        name_override: None,
    };
    // Empty args are fine — default task name is the fn identifier.
    if args.is_empty() {
        return Ok(out);
    }
    // Parse as a single `name = "literal"` meta item.
    let meta: syn::MetaNameValue = syn::parse2(args.clone()).map_err(|_| {
        syn::Error::new_spanned(
            &args,
            "#[task] attribute accepts `name = \"...\"` or nothing",
        )
    })?;
    if !meta.path.is_ident("name") {
        return Err(syn::Error::new_spanned(
            &meta.path,
            "#[task] only supports `name = \"...\"` as an argument",
        ));
    }
    let syn::Expr::Lit(syn::ExprLit {
        lit: syn::Lit::Str(lit_str),
        ..
    }) = &meta.value
    else {
        return Err(syn::Error::new_spanned(
            &meta.value,
            "#[task(name = ...)] requires a string literal",
        ));
    };
    out.name_override = Some(lit_str.value());
    Ok(out)
}

fn expand_task(args: TokenStream2, input: TokenStream2) -> syn::Result<TokenStream2> {
    let task_args = parse_task_args(args)?;

    // Parse the input as a function item.
    let func: ItemFn = syn::parse2(input.clone())
        .map_err(|e| syn::Error::new(e.span(), "#[task] can only be applied to functions"))?;

    // --- Constraint 1: must be async ---
    if func.sig.asyncness.is_none() {
        return Err(syn::Error::new_spanned(
            func.sig.fn_token,
            "#[task] requires an `async fn`; the handler runs asynchronously in the worker",
        ));
    }

    // --- Constraint 2: exactly one parameter ---
    let params: Vec<&syn::FnArg> = func.sig.inputs.iter().collect();
    if params.len() != 1 {
        return Err(syn::Error::new_spanned(
            &func.sig.inputs,
            format!(
                "#[task] requires exactly one parameter (the typed payload); \
                 found {} parameter(s)",
                params.len()
            ),
        ));
    }

    // Extract the parameter type so we can generate the wrapper.
    let payload_ty = match params[0] {
        syn::FnArg::Typed(pat_ty) => &*pat_ty.ty,
        syn::FnArg::Receiver(_) => {
            return Err(syn::Error::new_spanned(
                params[0],
                "#[task] cannot be applied to a method (self parameter is not allowed)",
            ));
        }
    };

    // --- Constraint 3: must return Result<(), String> ---
    let is_correct_return = match &func.sig.output {
        ReturnType::Default => false,
        ReturnType::Type(_, ty) => is_result_unit_string(ty),
    };
    if !is_correct_return {
        return Err(syn::Error::new_spanned(
            &func.sig.output,
            "#[task] requires `-> Result<(), String>` as the return type (matches \
             the umbral-tasks handler contract)",
        ));
    }

    let fn_name = &func.sig.ident;
    let fn_name_str = fn_name.to_string();
    let task_name = task_args.name_override.as_deref().unwrap_or(&fn_name_str);

    // Generated companion: `pub fn register_<fn_name>()`
    let register_fn_name = format_ident!("register_{}", fn_name);

    // The wrapper closes over nothing — it just deserialises and calls
    // the original function. The handler registry stores `&'static str`
    // keys, so both the default (fn ident) and `#[task(name = "...")]`
    // override paths emit a `&'static str` string literal directly.
    let task_name_tokens: TokenStream2 = {
        let s = task_name;
        quote! { #s }
    };

    // gaps3 #48: a typed handle for this task, named after the function
    // (`send_welcome` -> `SendWelcome`). It carries the task's registered name
    // and its payload type, so `SendWelcome::enqueue(payload)` replaces
    // `enqueue("send_welcome", payload, ..)` — and a typo or a rename becomes a
    // compile error instead of a runtime `HandlerNotFound` that quietly marks the
    // row `failed` in production.
    //
    // A marker TYPE rather than a trait impl on the payload: implementing a
    // foreign trait on a foreign payload (`String`, `i64`, a type from another
    // crate) would trip the orphan rule, and two tasks sharing a payload type
    // would collide. A generated marker has neither problem.
    let handle_ident = format_ident!("{}", to_pascal_case(&fn_name.to_string()));
    let handle_vis = &func.vis;
    let handle_doc = format!(
        "Typed handle for the `{fn_name}` task. `{}::enqueue(payload)` enqueues it \
         without naming it by string.",
        handle_ident
    );

    let output = quote! {
        // 1. Original function unchanged.
        #func

        // 2. Typed handle (gaps3 #48). Inherits the task fn's visibility — a
        // private handler taking a private payload must not generate a `pub`
        // handle whose signature leaks that payload type.
        #[doc = #handle_doc]
        #[derive(Debug, Clone, Copy)]
        #handle_vis struct #handle_ident;

        impl ::umbral_tasks::Task for #handle_ident {
            type Payload = #payload_ty;
            const NAME: &'static str = #task_name_tokens;
        }

        impl #handle_ident {
            /// Enqueue with the default options (3 attempts, run immediately).
            #handle_vis async fn enqueue(
                payload: #payload_ty,
            ) -> ::core::result::Result<i64, ::umbral_tasks::TaskError> {
                ::umbral_tasks::enqueue(
                    #task_name_tokens,
                    payload,
                    ::core::default::Default::default(),
                )
                .await
            }

            /// Enqueue with explicit options — `eta` / `delay` / `max_attempts` /
            /// `priority`.
            #handle_vis async fn enqueue_with(
                payload: #payload_ty,
                opts: ::umbral_tasks::EnqueueOptions,
            ) -> ::core::result::Result<i64, ::umbral_tasks::TaskError> {
                ::umbral_tasks::enqueue(#task_name_tokens, payload, opts).await
            }
        }

        // 3. Companion registration function.
        pub fn #register_fn_name() {
            ::umbral_tasks::register_handler(
                #task_name_tokens,
                |payload_json: &str| {
                    // Copy the payload string so the future can own it
                    // (register_handler requires 'static futures).
                    let owned = payload_json.to_owned();
                    async move {
                        let payload: #payload_ty =
                            ::umbral_tasks::_serde_json::from_str(&owned)
                                .map_err(|e| format!("payload deserialise error: {e}"))?;
                        #fn_name(payload).await
                    }
                },
            );
        }

        // 4. gaps4 #40: self-register into the link-time task slice, so the
        // worker/beat/on_ready discovery path finds this handler without the
        // app calling the companion by hand (a forgotten call was a runtime
        // HandlerNotFound in production). Costs nothing extra: the companion
        // above is the registration; this only records its address.
        ::umbral_tasks::inventory::submit! {
            ::umbral_tasks::TaskRegistration {
                name: #task_name_tokens,
                register: #register_fn_name,
            }
        }
    };

    Ok(output)
}

/// True when `ty` is `Result<(), String>` (any qualifier depth).
///
/// Checks: outer path last segment == `Result`, two generic args, first
/// is the unit type `()`, second is a path whose last segment is `String`.
fn is_result_unit_string(ty: &Type) -> bool {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return false;
    };
    let Some(last) = path.segments.last() else {
        return false;
    };
    if last.ident != "Result" {
        return false;
    }
    let PathArguments::AngleBracketed(ref args) = last.arguments else {
        return false;
    };
    let type_args: Vec<&GenericArgument> = args.args.iter().collect();
    if type_args.len() != 2 {
        return false;
    }
    // First arg must be the unit type `()`.
    let GenericArgument::Type(ok_ty) = type_args[0] else {
        return false;
    };
    if !matches!(ok_ty, Type::Tuple(t) if t.elems.is_empty()) {
        return false;
    }
    // Second arg must be a path ending in `String`.
    let GenericArgument::Type(err_ty) = type_args[1] else {
        return false;
    };
    type_is_ident(err_ty, "String")
}

fn expand_form(input: DeriveInput) -> syn::Result<TokenStream2> {
    let struct_name = &input.ident;
    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => &named.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    struct_name,
                    "umbral::Form can only be derived on structs with named fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                struct_name,
                "umbral::Form can only be derived on structs with named fields",
            ));
        }
    };

    // gaps2 #19: container-level `#[form(normalize_strings)]` toggle.
    // Emitted per-String-field as `raw.trim().to_string()` before
    // validation runs.
    let container = parse_form_struct_attrs(&input.attrs)?;

    let mut field_builders: Vec<TokenStream2> = Vec::new();
    let mut validate_body: Vec<TokenStream2> = Vec::new();
    let mut struct_inits: Vec<TokenStream2> = Vec::new();
    // gaps2 #19 follow-up: when a field is skipped from the form
    // (server-managed via Model attrs), we fill it via
    // `Default::default()` in the struct constructor — which forces
    // `..Default::default()` at the tail of the `Self { ... }`
    // literal. `any_skipped` records whether we need that tail.
    let mut any_skipped = false;

    for field in fields.iter() {
        let field_ident = field.ident.as_ref().unwrap();
        let field_name = field_ident.to_string();
        let attrs = parse_form_attrs(&field.attrs)?;

        // gaps2 #19 follow-up: read the Model-level `#[umbral(...)]`
        // attrs so a single struct can serve as BOTH the persisted
        // Model AND the user-submittable Form. Fields the framework
        // owns end-to-end (PK, auto_now, auto_now_add, noform) get
        // excluded from the form's validation surface and filled
        // via `Default::default()` when the macro constructs the
        // value. This is what the gap meant by "reuse the Model
        // struct": no parallel ContactForm, no copy-paste.
        let model_attr = parse_umbral_field_attr(&field.attrs).unwrap_or_default();
        if should_skip_for_form(field, &field_name, &model_attr) {
            any_skipped = true;
            // Leave the field out of struct_inits entirely; the
            // `..Default::default()` tail fills it. Don't try to
            // classify the type either — server-managed fields are
            // often DateTime / choice enums / custom wrappers that
            // the form macro doesn't otherwise understand, and
            // requiring classification just to throw the result
            // away would be silly.
            continue;
        }

        // #[umbral(choices)] enum field → a Select. Options are the
        // enum's compile-time VALUES/LABELS; membership checked in
        // validate (no DB). Nullable (Option<T>) drops Required and
        // prepends an empty option.
        if model_attr.choices_ty.is_some() {
            let is_nullable = option_inner_type(&field.ty).is_some();
            let choice_ty: syn::Type = if let Some(inner) = option_inner_type(&field.ty) {
                inner.clone()
            } else {
                field.ty.clone()
            };
            let field_var = format_ident!("_{}_field", field_ident);
            let nullable_lit = if is_nullable {
                quote!(true)
            } else {
                quote!(false)
            };
            field_builders.push(quote! {
                let #field_var: ::umbral::forms::Field = ::umbral::forms::Field::select(
                    #field_name,
                    ::umbral::orm::forms_runtime::choice_options(
                        <#choice_ty as ::umbral::orm::ChoiceField>::VALUES,
                        <#choice_ty as ::umbral::orm::ChoiceField>::LABELS,
                    ),
                    #nullable_lit,
                );
            });
            let raw_var = format_ident!("_{}_raw", field_ident);
            let parsed_var = format_ident!("_{}_parsed", field_ident);
            validate_body.push(quote! {
                let #raw_var: ::std::string::String =
                    data.get(#field_name).cloned().unwrap_or_default();
                ::umbral::orm::forms_runtime::validate_choice_member(
                    #field_name,
                    &#raw_var,
                    <#choice_ty as ::umbral::orm::ChoiceField>::VALUES,
                    #nullable_lit,
                    &mut errs,
                );
            });
            // Parse the validated string back into the enum (or
            // Option<enum>). from_str_ok returns None only when the
            // value isn't a member — already flagged above, so the
            // default fills the slot and the error short-circuits the
            // Ok(Self {...}) construction.
            let parse_expr = if is_nullable {
                quote! {
                    if #raw_var.is_empty() {
                        ::core::option::Option::None
                    } else {
                        <#choice_ty as ::umbral::orm::ChoiceField>::from_str_ok(&#raw_var)
                    }
                }
            } else {
                quote! {
                    <#choice_ty as ::umbral::orm::ChoiceField>::from_str_ok(&#raw_var)
                        .unwrap_or_default()
                }
            };
            validate_body.push(quote! {
                let #parsed_var = { #parse_expr };
            });
            struct_inits.push(quote! { #field_ident: #parsed_var });
            continue;
        }

        // FK / forward O2O / Option<FK> → ModelChoice. Forward
        // OneToOne<T> (no #[sqlx(skip)]) is a unique FK; the reverse
        // variant was already skipped in Task 2.
        let fk_target: Option<syn::Type> = foreign_key_inner(&field.ty)
            .cloned()
            .or_else(|| option_inner_type(&field.ty).and_then(|i| foreign_key_inner(i).cloned()))
            .or_else(|| {
                one_to_one_inner(&field.ty)
                    .filter(|_| !has_sqlx_skip(&field.attrs))
                    .cloned()
            });
        if let Some(target_ty) = fk_target {
            let is_nullable = option_inner_type(&field.ty).is_some() || attrs.optional;
            let label_field_tokens = match &attrs.label_field {
                Some(lf) => quote!(::core::option::Option::Some(#lf)),
                None => quote!(::core::option::Option::None),
            };
            let nullable_lit = if is_nullable {
                quote!(true)
            } else {
                quote!(false)
            };
            let field_var = format_ident!("_{}_field", field_ident);
            field_builders.push(quote! {
                let #field_var: ::umbral::forms::Field = ::umbral::forms::Field::model_choice(
                    #field_name,
                    <#target_ty as ::umbral::orm::Model>::TABLE,
                    #label_field_tokens,
                    ::umbral::orm::forms_runtime::pk_kind_for_table(
                        <#target_ty as ::umbral::orm::Model>::TABLE,
                    ),
                    #nullable_lit,
                );
            });
            let raw_var = format_ident!("_{}_raw", field_ident);
            let parsed_var = format_ident!("_{}_parsed", field_ident);
            // Verify the submitted id points at a live parent row through
            // the ORM (existence probe, never raw SQL). A miss is a
            // field-keyed error; the parse step below still runs so the
            // ForeignKey is constructed, but errs.into_result()?
            // short-circuits before the Self {..} literal. The .await is
            // legal because validate() is async (Task 1).
            validate_body.push(quote! {
                let #raw_var: ::std::string::String =
                    data.get(#field_name).cloned().unwrap_or_default();
                ::umbral::orm::forms_runtime::validate_fk_exists(
                    #field_name,
                    &#raw_var,
                    <#target_ty as ::umbral::orm::Model>::TABLE,
                    #nullable_lit,
                    &mut errs,
                ).await;
            });
            // Parse the submitted id into the TARGET model's declared PK
            // type — not a hardcoded i64. `<T as Model>::PrimaryKey`
            // resolves to the concrete key type (i64 / String / Uuid),
            // each of which implements `FromStr`, so `parse` works for
            // every supported PK shape. The error fallback uses
            // `ForeignKey::<T>::default()` (a type-correct placeholder)
            // rather than `new(0)`, which would fail to compile for a
            // String / Uuid keyed target.
            let target_pk_ty = quote! { <#target_ty as ::umbral::orm::Model>::PrimaryKey };
            let parse_expr = if is_nullable {
                quote! {
                    if #raw_var.is_empty() {
                        ::core::option::Option::None
                    } else {
                        match #raw_var.parse::<#target_pk_ty>() {
                            ::core::result::Result::Ok(v) =>
                                ::core::option::Option::Some(::umbral::orm::ForeignKey::new(v)),
                            ::core::result::Result::Err(_) => {
                                errs.add(#field_name, format!("{} must be a valid id", #field_name));
                                ::core::option::Option::None
                            }
                        }
                    }
                }
            } else {
                quote! {
                    match #raw_var.parse::<#target_pk_ty>() {
                        ::core::result::Result::Ok(v) => ::umbral::orm::ForeignKey::new(v),
                        ::core::result::Result::Err(_) => {
                            errs.add(#field_name, format!("{} must be a valid id", #field_name));
                            ::umbral::orm::ForeignKey::<#target_ty>::default()
                        }
                    }
                }
            };
            validate_body.push(quote! {
                let #parsed_var = { #parse_expr };
            });
            struct_inits.push(quote! { #field_ident: #parsed_var });
            continue;
        }

        // M2M<T> → ModelMultiChoice. No parent column; ids parsed and
        // staged on the M2M field's pending slot for the post-insert
        // junction write. Restricted to the bare `M2M<T>` shape — a
        // form-submittable M2M is always `M2M<T>`; `Option<M2M<T>>` on a
        // Model is a Model-side ergonomic, not a form field (and its
        // `Default` is `None`, which has no `set_pending_ids`).
        if let Some(target_ty) = m2m_inner(&field.ty).cloned() {
            let target_field_ty = &field.ty;
            let label_field_tokens = match &attrs.label_field {
                Some(lf) => quote!(::core::option::Option::Some(#lf)),
                None => quote!(::core::option::Option::None),
            };
            let field_var = format_ident!("_{}_field", field_ident);
            field_builders.push(quote! {
                let #field_var: ::umbral::forms::Field = ::umbral::forms::Field::model_multi_choice(
                    #field_name,
                    <#target_ty as ::umbral::orm::Model>::TABLE,
                    #label_field_tokens,
                    ::umbral::orm::forms_runtime::pk_kind_for_table(
                        <#target_ty as ::umbral::orm::Model>::TABLE,
                    ),
                );
            });
            let raw_var = format_ident!("_{}_raw", field_ident);
            let ids_var = format_ident!("_{}_ids", field_ident);
            let pending_var = format_ident!("_{}_pending", field_ident);
            let parsed_var = format_ident!("_{}_parsed", field_ident);
            validate_body.push(quote! {
                let #raw_var: ::std::string::String =
                    data.get(#field_name).cloned().unwrap_or_default();
                let #ids_var = ::umbral::orm::forms_runtime::parse_multi_ids(&#raw_var);
                let #pending_var = ::umbral::orm::forms_runtime::validate_multi_fk_exists(
                    #field_name,
                    &#ids_var,
                    <#target_ty as ::umbral::orm::Model>::TABLE,
                    &mut errs,
                ).await;
                // Build the M2M field with its pending ids staged.
                let mut #parsed_var: #target_field_ty = ::core::default::Default::default();
                #parsed_var.set_pending_ids(#pending_var);
            });
            struct_inits.push(quote! { #field_ident: #parsed_var });
            continue;
        }

        // FileField / ImageField (and Option<…> of either) → file
        // input. The submitted value is the opaque storage key the
        // admin's multipart handler already put in the form data; we
        // construct the typed newtype straight from it. Mirrors the FK
        // branch shape (raw string from `data.get`, nullable vs
        // required, typed construction). Placed BEFORE the generic
        // classifier so these don't fall through to the "unsupported
        // type" error that forced users onto `#[umbral(noform)]`.
        if let Some((file_kind, is_option)) = classify_file_form_field(&field.ty) {
            let is_optional = is_option || attrs.optional;
            let newtype = match file_kind {
                FileFormKind::File => quote!(::umbral::orm::FileField),
                FileFormKind::Image => quote!(::umbral::orm::ImageField),
            };
            let field_var = format_ident!("_{}_field", field_ident);
            let mut chain = quote! {
                ::umbral::forms::Field::file(#field_name)
            };
            if is_optional {
                chain = quote! { #chain.optional() };
            }
            field_builders.push(quote! {
                let #field_var: ::umbral::forms::Field = #chain;
            });

            let raw_var = format_ident!("_{}_raw", field_ident);
            let parsed_var = format_ident!("_{}_parsed", field_ident);
            let parse_expr = if is_optional {
                quote! {
                    if #raw_var.is_empty() {
                        ::core::option::Option::None
                    } else {
                        ::core::option::Option::Some(<#newtype>::from(#raw_var.clone()))
                    }
                }
            } else {
                // Non-nullable: an empty / missing key is a required
                // error (mirrors how the non-nullable FK branch reports
                // a missing value). Still construct the value so the
                // Self {..} literal type-checks; errs short-circuits the
                // build before it's returned.
                quote! {
                    {
                        if #raw_var.is_empty() {
                            errs.add(#field_name, format!("{} is required", #field_name));
                        }
                        <#newtype>::from(#raw_var.clone())
                    }
                }
            };
            validate_body.push(quote! {
                let #raw_var: ::std::string::String =
                    data.get(#field_name).cloned().unwrap_or_default();
                let #parsed_var = { #parse_expr };
            });
            struct_inits.push(quote! { #field_ident: #parsed_var });
            continue;
        }

        let Some((kind, is_option)) = classify_form_field_type(&field.ty) else {
            return Err(syn::Error::new_spanned(
                &field.ty,
                "umbral::Form derive: unsupported field type for a user-\
                 submittable field. v1 accepts String, i8..i64 / u8..u64 \
                 / isize / usize, f32 / f64, bool, and Option<T> of any of \
                 those. For framework-managed fields (PKs, timestamps, \
                 choice enums set server-side), mark with one of \
                 `#[umbral(primary_key)]`, `#[umbral(auto_now_add)]`, `#[umbral(auto_uuid)]`, \
                 `#[umbral(auto_now)]`, or `#[umbral(noform)]` to skip \
                 the form-validation pass.",
            ));
        };
        let is_optional = is_option || attrs.optional;

        // Build the Field constructor chain. For each field the macro
        // emits a `let <ident>_field = ::umbral::forms::Field::<ctor>(name)
        //     [.min_length(N)] [.max_length(N)] [.regex(...)]
        //     [.optional()];`.
        //
        // gaps2 #19 follow-up: ctor dispatch widened to cover
        // `#[form(phone)]` / `#[form(url)]`. Order matters when
        // multiple flags fire (rare but possible — e.g.
        // `#[form(email, phone)]`): `email` wins because it's the
        // more semantically narrow shape. `regex` is additive —
        // pushed onto whichever ctor's validator stack.
        let ctor = match (kind, attrs.email, attrs.phone, attrs.url, attrs.password) {
            (FormFieldKind::String, true, _, _, _) => quote!(email),
            (FormFieldKind::String, _, true, _, _) => quote!(phone),
            (FormFieldKind::String, _, _, true, _) => quote!(url),
            (FormFieldKind::String, _, _, _, true) => quote!(password),
            (FormFieldKind::String, _, _, _, _) => quote!(text),
            (FormFieldKind::Integer, _, _, _, _) => quote!(integer),
            (FormFieldKind::Float, _, _, _, _) => quote!(float),
            (FormFieldKind::Bool, _, _, _, _) => quote!(boolean),
        };
        let mut chain = quote! {
            ::umbral::forms::Field::#ctor(#field_name)
        };
        if let Some(n) = attrs.min_length {
            chain = quote! { #chain.min_length(#n) };
        }
        if let Some(n) = attrs.max_length {
            chain = quote! { #chain.max_length(#n) };
        }
        if let Some(pattern) = &attrs.regex {
            let message = attrs
                .regex_message
                .clone()
                .unwrap_or_else(|| "{field} doesn't match the required format".to_string());
            chain = quote! { #chain.regex(#pattern, #message) };
        }
        if is_optional {
            chain = quote! { #chain.optional() };
        }
        let field_var = format_ident!("_{}_field", field_ident);
        field_builders.push(quote! {
            let #field_var: ::umbral::forms::Field = #chain;
        });

        // Validation step.
        let raw_var = format_ident!("_{}_raw", field_ident);
        let parsed_var = format_ident!("_{}_parsed", field_ident);
        // gaps2 #19: when the struct opts into `normalize_strings`,
        // trim every String-typed field's raw value before validation
        // so a stray leading/trailing space doesn't trip a length
        // rule or end up persisted as part of the user's data.
        // Numbers / bools / Option<non-String> keep their raw value
        // — trim isn't meaningful there.
        let normalize = matches!(kind, FormFieldKind::String) && container.normalize_strings;
        let normalize_stmt = if normalize {
            quote! { let #raw_var: String = #raw_var.trim().to_string(); }
        } else {
            quote! {}
        };
        validate_body.push(quote! {
            let #raw_var: String = data
                .get(#field_name)
                .cloned()
                .unwrap_or_default();
            #normalize_stmt
            #field_var.validate(&#raw_var, &mut errs);
        });

        // Parsing step. Even on validation failure, we still try to
        // parse so the parse error is collected too. Macro emits one
        // of:
        //   - Option<String>: empty -> None, else Some(raw)
        //   - String: raw
        //   - Option<Int>: empty -> None, else Some(parse::<T>())
        //   - Int: parse::<T>() or 0 on failure (errs already pushed)
        //   - bool: matches!(raw.as_str(), "true" | "on" | "1")
        let parse_expr = match (kind, is_option) {
            (FormFieldKind::String, true) => quote! {
                if #raw_var.is_empty() { None } else { Some(#raw_var.clone()) }
            },
            (FormFieldKind::String, false) => quote! { #raw_var.clone() },
            (FormFieldKind::Integer, true) => quote! {
                if #raw_var.is_empty() {
                    None
                } else {
                    match #raw_var.parse() {
                        Ok(v) => Some(v),
                        Err(_) => {
                            errs.add(#field_name, format!("{} must be a whole number", #field_name));
                            None
                        }
                    }
                }
            },
            (FormFieldKind::Integer, false) => quote! {
                match #raw_var.parse() {
                    Ok(v) => v,
                    Err(_) => Default::default(),
                }
            },
            (FormFieldKind::Float, true) => quote! {
                if #raw_var.is_empty() {
                    None
                } else {
                    match #raw_var.parse() {
                        Ok(v) => Some(v),
                        Err(_) => {
                            errs.add(#field_name, format!("{} must be a number", #field_name));
                            None
                        }
                    }
                }
            },
            (FormFieldKind::Float, false) => quote! {
                match #raw_var.parse() {
                    Ok(v) => v,
                    Err(_) => Default::default(),
                }
            },
            (FormFieldKind::Bool, true) => quote! {
                if #raw_var.is_empty() {
                    None
                } else {
                    Some(matches!(#raw_var.as_str(), "true" | "on" | "1"))
                }
            },
            (FormFieldKind::Bool, false) => quote! {
                matches!(#raw_var.as_str(), "true" | "on" | "1")
            },
        };
        validate_body.push(quote! {
            let #parsed_var = { #parse_expr };
        });

        struct_inits.push(quote! { #field_ident: #parsed_var });
    }

    let field_builders_iter = field_builders.iter();
    let field_builders_iter2 = field_builders.iter();
    // `fields()` returns only the user-submittable Field descriptors
    // — same set the validator walks. Server-managed fields are
    // intentionally absent; a `render_html` caller that wanted to
    // render them would be looking at a Model + admin path, not a
    // public form.
    let field_var_idents: Vec<syn::Ident> = fields
        .iter()
        .filter_map(|f| {
            let attr = parse_umbral_field_attr(&f.attrs).unwrap_or_default();
            let ident = f.ident.as_ref()?;
            let name = ident.to_string();
            if should_skip_for_form(f, &name, &attr) {
                None
            } else {
                Some(format_ident!("_{}_field", ident))
            }
        })
        .collect();

    // gaps2 #19 follow-up: when ANY field was skipped (server-
    // managed), the struct constructor needs `..Default::default()`
    // to fill the gaps. Forms that explicitly enumerate every
    // field (no Model attrs) avoid the `Default` requirement.
    let default_tail = if any_skipped {
        quote! { , ..::std::default::Default::default() }
    } else {
        quote! {}
    };

    let output = quote! {
        #[::umbral::forms::async_trait]
        impl ::umbral::forms::FormValidate for #struct_name {
            async fn validate(
                data: &::std::collections::HashMap<::std::string::String, ::std::string::String>,
            ) -> ::std::result::Result<Self, ::umbral::forms::ValidationErrors> {
                let mut errs = ::umbral::forms::ValidationErrors::new();
                #(#field_builders_iter)*
                #(#validate_body)*
                errs.into_result()?;
                Ok(Self { #(#struct_inits),* #default_tail })
            }

            fn fields() -> ::std::vec::Vec<::umbral::forms::Field> {
                #(#field_builders_iter2)*
                vec![ #(#field_var_idents),* ]
            }
        }
    };
    Ok(output)
}

// =========================================================================
// `#[umbral::main]` — short async `main`, gaps4 #60.
// =========================================================================

/// Turn `async fn main` into a real, runnable `main` without spelling out
/// the tokio bootstrap or the boxed-error return type by hand.
///
/// Today, an umbral binary writes:
///
/// ```ignore
/// #[tokio::main]
/// async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
///     // ...
///     Ok(())
/// }
/// ```
///
/// `#[umbral::main]` replaces both pieces:
///
/// ```ignore
/// #[umbral::main]
/// async fn main() -> umbral::Result {
///     // ...
///     Ok(())
/// }
/// ```
///
/// [`umbral::Result`](../umbral/type.Result.html) is
/// `Result<T = (), Box<dyn std::error::Error + Send + Sync>>` — the same
/// error type the hand-written signature used, just named instead of
/// spelled out.
///
/// # Shapes accepted
///
/// The macro doesn't hardcode a single return type. It rewrites
/// `async fn main() -> T { body }` into a plain synchronous
/// `fn main() -> T { /* block on the async body */ }`, so **any** `T`
/// that `main` is normally allowed to return works, including:
///
/// - `umbral::Result` (recommended — matches the pre-existing hand-written
///   main's error type).
/// - No return type at all: `#[umbral::main] async fn main() { ... }`.
/// - Any other `std::process::Termination` type your own code returns
///   (`std::process::ExitCode`, `anyhow::Result<()>`, a custom error, …).
///
/// Whatever `T` is, the outer `main` returns it as-is. A `Result<(), E>`
/// therefore gets std's normal `Termination` treatment on `Err` — the
/// `Debug` form is printed to stderr and the process exits non-zero —
/// which is exactly what `#[tokio::main]` gives you today; nothing about
/// that behavior changes.
///
/// # How it wraps tokio
///
/// The generated code does not literally expand to `#[tokio::main]`.
/// Instead it calls [`umbral_core::rt::block_on_main`] (re-exported
/// `#[doc(hidden)]` as `umbral::__rt::block_on_main`), which builds a
/// multi-thread `tokio::runtime::Runtime` with `enable_all()` — the same
/// defaults `#[tokio::main]` uses — and blocks on the async body. Because
/// that call goes through the `umbral` facade rather than a bare
/// `tokio::...` path, **the binary crate does not need its own `tokio`
/// dependency** for `#[umbral::main]` to work (umbral-core already
/// depends on tokio with the features this needs).
///
/// Runtime-flavor arguments (`flavor = "current_thread"`,
/// `worker_threads = N`, the way `#[tokio::main]` accepts them) are not
/// supported yet — `#[umbral::main]` always builds the multi-thread
/// flavor. Reach for `#[tokio::main]` directly (with a direct `tokio`
/// dep) if you need `current_thread`.
///
/// # Constraints
///
/// - Must be `async fn`. A non-async `fn` has no body to block on and
///   would go straight through unmodified, so the macro rejects it with
///   a targeted error rather than silently doing nothing.
/// - No attribute arguments — `#[umbral::main]` takes none today.
#[proc_macro_attribute]
pub fn main(args: TokenStream, input: TokenStream) -> TokenStream {
    expand_main(args.into(), input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_main(args: TokenStream2, input: TokenStream2) -> syn::Result<TokenStream2> {
    if !args.is_empty() {
        return Err(syn::Error::new_spanned(
            &args,
            "#[umbral::main] does not accept arguments yet (no `flavor`/`worker_threads`); \
             use `#[tokio::main(...)]` directly if you need runtime-flavor control",
        ));
    }

    let func: ItemFn = syn::parse2(input.clone())
        .map_err(|e| syn::Error::new(e.span(), "#[umbral::main] can only be applied to a fn"))?;

    if func.sig.asyncness.is_none() {
        return Err(syn::Error::new_spanned(
            func.sig.fn_token,
            "#[umbral::main] requires an `async fn` — it wraps the body in a tokio \
             runtime, so a non-async fn has nothing to block on",
        ));
    }

    let ItemFn {
        attrs,
        vis,
        mut sig,
        block,
    } = func;

    // Strip `async` from the signature: the emitted fn is a plain
    // synchronous entry point that blocks on the async body itself.
    sig.asyncness = None;

    let output = quote! {
        #(#attrs)*
        #vis #sig {
            ::umbral::__rt::block_on_main(async move #block)
        }
    };
    Ok(output)
}

// =========================================================================
// `#[derive(Choices)]` — closed-set enums as model field types.
// =========================================================================

/// Derive the `ChoiceField` trait, `sqlx::Type` (+ Encode/Decode for
/// Postgres and SQLite), `Display`, and `FromStr` for a unit-variant
/// enum, so it can be used directly as a model field via
/// `#[umbral(choices)]`.
///
/// Accepted struct-level modifiers:
///
/// - `#[choices(rename_all = "lowercase")]` — case style for the
///   DB-stored variant names. Variants: `lowercase`, `UPPERCASE`,
///   `snake_case`, `SCREAMING_SNAKE_CASE`, `kebab-case`. Default:
///   `lowercase`.
///
/// Variant-level: each variant gets one DB value (derived from the
/// variant name + `rename_all`) and one human label (the variant name
/// verbatim). `#[choices(value = "...")]` and `#[choices(label = "...")]`
/// on a single variant override its DB value and label respectively.
#[proc_macro_derive(Choices, attributes(choices, umbral))]
pub fn derive_choices(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_choices(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[derive(Clone, Copy)]
enum RenameAll {
    Lowercase,
    Uppercase,
    SnakeCase,
    ScreamingSnakeCase,
    KebabCase,
    None,
}

fn apply_rename(s: &str, rule: RenameAll) -> String {
    match rule {
        RenameAll::None => s.to_string(),
        RenameAll::Lowercase => s.to_ascii_lowercase(),
        RenameAll::Uppercase => s.to_ascii_uppercase(),
        RenameAll::SnakeCase => to_snake_case(s),
        RenameAll::ScreamingSnakeCase => to_screaming_snake_case(s),
        RenameAll::KebabCase => to_snake_case(s).replace('_', "-"),
    }
}

fn expand_choices(input: DeriveInput) -> syn::Result<TokenStream2> {
    let enum_name = &input.ident;

    let variants = match &input.data {
        Data::Enum(e) => &e.variants,
        _ => {
            return Err(syn::Error::new_spanned(
                enum_name,
                "umbral::Choices can only be derived on enums",
            ));
        }
    };

    // Parse the struct-level rename rule. Default: lowercase (the
    // sensible default for human-readable enum-as-string columns).
    let mut rename = RenameAll::Lowercase;
    for attr in &input.attrs {
        if !attr.path().is_ident("choices") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename_all") {
                let value = meta.value()?;
                let lit: syn::LitStr = value.parse()?;
                rename = match lit.value().as_str() {
                    "lowercase" => RenameAll::Lowercase,
                    "UPPERCASE" => RenameAll::Uppercase,
                    "snake_case" => RenameAll::SnakeCase,
                    "SCREAMING_SNAKE_CASE" => RenameAll::ScreamingSnakeCase,
                    "kebab-case" => RenameAll::KebabCase,
                    "none" => RenameAll::None,
                    other => {
                        return Err(meta.error(format!(
                            "umbral::Choices: unknown `rename_all = \"{other}\"`. Known: \
                             lowercase, UPPERCASE, snake_case, SCREAMING_SNAKE_CASE, \
                             kebab-case, none"
                        )));
                    }
                };
                Ok(())
            } else {
                Err(meta.error(
                    "umbral::Choices accepts only struct-level `rename_all = \"...\"` today",
                ))
            }
        })?;
    }

    // Walk variants. Each must be unit (no fields). Per-variant
    // `#[choices(value = "...", label = "...", tone = "...", icon = "...")]`
    // (or `#[umbral(...)]` alias, gaps8 #27) overrides apply.
    let mut variant_idents: Vec<&syn::Ident> = Vec::new();
    let mut values: Vec<String> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    let mut tones: Vec<String> = Vec::new();
    let mut icons: Vec<String> = Vec::new();
    for v in variants {
        if !matches!(v.fields, Fields::Unit) {
            return Err(syn::Error::new_spanned(
                &v.ident,
                "umbral::Choices variants must be unit (no fields)",
            ));
        }
        let mut value: Option<String> = None;
        let mut label: Option<String> = None;
        let mut tone: Option<String> = None;
        let mut icon: Option<String> = None;
        for attr in &v.attrs {
            if !attr.path().is_ident("choices") && !attr.path().is_ident("umbral") {
                continue;
            }
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("value") {
                    let lit: syn::LitStr = meta.value()?.parse()?;
                    value = Some(lit.value());
                    Ok(())
                } else if meta.path.is_ident("label") {
                    let lit: syn::LitStr = meta.value()?.parse()?;
                    label = Some(lit.value());
                    Ok(())
                } else if meta.path.is_ident("tone") {
                    let lit: syn::LitStr = meta.value()?.parse()?;
                    let raw_tone = lit.value().to_ascii_lowercase();
                    const VALID_TONES: &[&str] = &[
                        "primary",
                        "success",
                        "warning",
                        "info",
                        "destructive",
                        "accent",
                        "muted",
                    ];
                    if !VALID_TONES.contains(&raw_tone.as_str()) {
                        return Err(syn::Error::new_spanned(
                            &lit,
                            format!(
                                "umbral::Choices: unknown tone `{raw_tone}`. Known tones: \
                                 primary, success, warning, info, destructive, accent, muted"
                            ),
                        ));
                    }
                    tone = Some(raw_tone);
                    Ok(())
                } else if meta.path.is_ident("icon") {
                    let lit: syn::LitStr = meta.value()?.parse()?;
                    icon = Some(lit.value());
                    Ok(())
                } else {
                    Err(meta.error(
                        "umbral::Choices variant attr accepts `value = \"...\"`, \
                         `label = \"...\"`, `tone = \"...\"`, or `icon = \"...\"`",
                    ))
                }
            })?;
        }
        let raw = v.ident.to_string();
        let v_value = value.unwrap_or_else(|| apply_rename(&raw, rename));
        let v_label = label.unwrap_or_else(|| raw.clone());
        variant_idents.push(&v.ident);
        values.push(v_value);
        labels.push(v_label);
        tones.push(tone.unwrap_or_default());
        icons.push(icon.unwrap_or_default());
    }

    // Check for duplicates in the DB value list — silent duplicates
    // would round-trip to whichever variant FromStr matches first.
    for i in 0..values.len() {
        for j in (i + 1)..values.len() {
            if values[i] == values[j] {
                return Err(syn::Error::new_spanned(
                    variant_idents[j],
                    format!(
                        "umbral::Choices: duplicate DB value `{}` (also used by `{}`). \
                         Use `#[choices(value = \"...\")]` to disambiguate.",
                        values[i], variant_idents[i],
                    ),
                ));
            }
        }
    }

    let values_lits: Vec<_> = values.iter().map(|s| quote!(#s)).collect();
    let labels_lits: Vec<_> = labels.iter().map(|s| quote!(#s)).collect();
    let has_any_tone = tones.iter().any(|t| !t.is_empty());
    let has_any_icon = icons.iter().any(|i| !i.is_empty());
    let tones_lits: Vec<_> = tones.iter().map(|s| quote!(#s)).collect();
    let icons_lits: Vec<_> = icons.iter().map(|s| quote!(#s)).collect();
    let tones_tokens = if has_any_tone {
        quote!(&[ #(#tones_lits),* ])
    } else {
        quote!(&[])
    };
    let icons_tokens = if has_any_icon {
        quote!(&[ #(#icons_lits),* ])
    } else {
        quote!(&[])
    };
    let from_arms: Vec<_> = values
        .iter()
        .zip(variant_idents.iter())
        .map(|(v, ident)| quote! { #v => ::core::option::Option::Some(#enum_name::#ident) })
        .collect();
    let as_str_arms: Vec<_> = variant_idents
        .iter()
        .zip(values.iter())
        .map(|(ident, v)| quote! { #enum_name::#ident => #v })
        .collect();

    let enum_name_str = enum_name.to_string();
    let invalid_msg = format!("invalid value for {}", enum_name_str);

    Ok(quote! {
        impl ::umbral::orm::ChoiceField for #enum_name {
            const VALUES: &'static [&'static str] = &[ #(#values_lits),* ];
            const LABELS: &'static [&'static str] = &[ #(#labels_lits),* ];
            const TONES: &'static [&'static str] = #tones_tokens;
            const ICONS: &'static [&'static str] = #icons_tokens;

            fn as_str(&self) -> &'static str {
                match self {
                    #(#as_str_arms),*
                }
            }

            fn from_str_ok(s: &str) -> ::core::option::Option<Self> {
                match s {
                    #(#from_arms),* ,
                    _ => ::core::option::Option::None,
                }
            }
        }

        impl ::core::fmt::Display for #enum_name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                <Self as ::umbral::orm::ChoiceField>::as_str(self).fmt(f)
            }
        }

        impl ::core::str::FromStr for #enum_name {
            type Err = ::std::string::String;
            fn from_str(s: &str) -> ::core::result::Result<Self, Self::Err> {
                <Self as ::umbral::orm::ChoiceField>::from_str_ok(s)
                    .ok_or_else(|| ::std::format!("{}: `{}`", #invalid_msg, s))
            }
        }

        // gaps4 #39 — let a typed choices column accept the variant in filters:
        // `status::STATUS.eq(TaskStatus::InProgress)` resolves because
        // `StrCol::eq<S: Into<String>>` now sees `TaskStatus: Into<String>`,
        // serialized through the SAME `ChoiceField::as_str` mapping the write
        // path uses (so `#[choices(rename_all = ...)]` stays single-sourced).
        // Non-breaking: `.eq("in_progress")` still works.
        impl ::core::convert::From<#enum_name> for ::std::string::String {
            fn from(v: #enum_name) -> ::std::string::String {
                ::std::string::String::from(
                    <#enum_name as ::umbral::orm::ChoiceField>::as_str(&v),
                )
            }
        }

        // Gap #71 — serde (de)serialize through the SAME `ChoiceField`
        // vocabulary the DB value / CHECK constraint / validator use, so a
        // Choices field round-trips the typed write path (which serializes the
        // model with serde: `serde_json::to_value(instance)`) with ONLY
        // `#[choices(rename_all = …)]` present. Without these, serde's stock
        // derive emits the PascalCase variant name (`"Other"`), the validator
        // only accepts the renamed value (`"other"`), and the insert is
        // rejected. The Choices derive OWNS the serde impls now — do NOT also
        // `#[derive(Serialize, Deserialize)]` on a Choices enum, or you get a
        // conflicting-implementation error (same as the sqlx impls above).
        impl ::umbral::_serde::Serialize for #enum_name {
            fn serialize<__S>(
                &self,
                serializer: __S,
            ) -> ::core::result::Result<__S::Ok, __S::Error>
            where
                __S: ::umbral::_serde::Serializer,
            {
                serializer.serialize_str(
                    <Self as ::umbral::orm::ChoiceField>::as_str(self),
                )
            }
        }
        impl<'de> ::umbral::_serde::Deserialize<'de> for #enum_name {
            fn deserialize<__D>(
                deserializer: __D,
            ) -> ::core::result::Result<Self, __D::Error>
            where
                __D: ::umbral::_serde::Deserializer<'de>,
            {
                let s = <::std::string::String as ::umbral::_serde::Deserialize>::deserialize(
                    deserializer,
                )?;
                <Self as ::umbral::orm::ChoiceField>::from_str_ok(&s).ok_or_else(|| {
                    <__D::Error as ::umbral::_serde::de::Error>::custom(
                        ::std::format!("{}: `{}`", #invalid_msg, s),
                    )
                })
            }
        }

        // sqlx Type impls — round-trip as TEXT on both backends. `compatible` is
        // delegated to `String` so the column may be any string type: a Choices
        // migration emits `VARCHAR(n)`, and on Postgres sqlx rejects a bare
        // `TEXT`-typed decoder against a `VARCHAR` column unless `compatible`
        // accepts the whole text family (TEXT/VARCHAR/BPCHAR/NAME). Without this,
        // every typed `objects().fetch()` over a row with a Choices column 500s on
        // Postgres while passing on SQLite (VARCHAR ≡ TEXT affinity). gaps3 #31.
        impl ::umbral::_sqlx::Type<::umbral::_sqlx::Sqlite> for #enum_name {
            fn type_info() -> <::umbral::_sqlx::Sqlite as ::umbral::_sqlx::Database>::TypeInfo {
                <::std::string::String as ::umbral::_sqlx::Type<::umbral::_sqlx::Sqlite>>::type_info()
            }
            fn compatible(ty: &<::umbral::_sqlx::Sqlite as ::umbral::_sqlx::Database>::TypeInfo) -> bool {
                <::std::string::String as ::umbral::_sqlx::Type<::umbral::_sqlx::Sqlite>>::compatible(ty)
            }
        }
        impl ::umbral::_sqlx::Type<::umbral::_sqlx::Postgres> for #enum_name {
            fn type_info() -> <::umbral::_sqlx::Postgres as ::umbral::_sqlx::Database>::TypeInfo {
                <::std::string::String as ::umbral::_sqlx::Type<::umbral::_sqlx::Postgres>>::type_info()
            }
            fn compatible(ty: &<::umbral::_sqlx::Postgres as ::umbral::_sqlx::Database>::TypeInfo) -> bool {
                <::std::string::String as ::umbral::_sqlx::Type<::umbral::_sqlx::Postgres>>::compatible(ty)
            }
        }
        impl<'q> ::umbral::_sqlx::Encode<'q, ::umbral::_sqlx::Sqlite> for #enum_name {
            fn encode_by_ref(
                &self,
                buf: &mut <::umbral::_sqlx::Sqlite as ::umbral::_sqlx::Database>::ArgumentBuffer,
            ) -> ::core::result::Result<
                ::umbral::_sqlx::encode::IsNull,
                ::std::boxed::Box<dyn ::std::error::Error + ::core::marker::Send + ::core::marker::Sync>,
            > {
                <&str as ::umbral::_sqlx::Encode<'q, ::umbral::_sqlx::Sqlite>>::encode_by_ref(
                    &<Self as ::umbral::orm::ChoiceField>::as_str(self),
                    buf,
                )
            }
        }
        impl<'q> ::umbral::_sqlx::Encode<'q, ::umbral::_sqlx::Postgres> for #enum_name {
            fn encode_by_ref(
                &self,
                buf: &mut <::umbral::_sqlx::Postgres as ::umbral::_sqlx::Database>::ArgumentBuffer,
            ) -> ::core::result::Result<
                ::umbral::_sqlx::encode::IsNull,
                ::std::boxed::Box<dyn ::std::error::Error + ::core::marker::Send + ::core::marker::Sync>,
            > {
                <&str as ::umbral::_sqlx::Encode<'q, ::umbral::_sqlx::Postgres>>::encode_by_ref(
                    &<Self as ::umbral::orm::ChoiceField>::as_str(self),
                    buf,
                )
            }
        }
        impl<'r> ::umbral::_sqlx::Decode<'r, ::umbral::_sqlx::Sqlite> for #enum_name {
            fn decode(
                value: <::umbral::_sqlx::Sqlite as ::umbral::_sqlx::Database>::ValueRef<'r>,
            ) -> ::core::result::Result<
                Self,
                ::std::boxed::Box<dyn ::std::error::Error + ::core::marker::Send + ::core::marker::Sync>,
            > {
                let s = <&str as ::umbral::_sqlx::Decode<'r, ::umbral::_sqlx::Sqlite>>::decode(value)?;
                <Self as ::umbral::orm::ChoiceField>::from_str_ok(s)
                    .ok_or_else(|| ::std::format!("{}: `{}`", #invalid_msg, s).into())
            }
        }
        impl<'r> ::umbral::_sqlx::Decode<'r, ::umbral::_sqlx::Postgres> for #enum_name {
            fn decode(
                value: <::umbral::_sqlx::Postgres as ::umbral::_sqlx::Database>::ValueRef<'r>,
            ) -> ::core::result::Result<
                Self,
                ::std::boxed::Box<dyn ::std::error::Error + ::core::marker::Send + ::core::marker::Sync>,
            > {
                let s = <&str as ::umbral::_sqlx::Decode<'r, ::umbral::_sqlx::Postgres>>::decode(value)?;
                <Self as ::umbral::orm::ChoiceField>::from_str_ok(s)
                    .ok_or_else(|| ::std::format!("{}: `{}`", #invalid_msg, s).into())
            }
        }
    })
}

// =========================================================================
// #[derive(Validate)] — request-body DTO validation (gaps3 #29 item 4).
//
// The attribute vocabulary is deliberately kept in step with `#[derive(Model)]`'s
// — same spelling for the shared markers (`trim`, `lowercase`, `max_length`,
// `email`, `url`, `slug`, `choices`, `min`, `max`) — so a DTO and the model it
// feeds don't drift apart until the API accepts a value its own database rejects.
//
// The two are NOT a strict superset/subset. The one asymmetry today:
// `min_length` is Validate-only — it is a hard length check on a request-body
// DTO, whereas on a Model `max_length` is admin-display truncation metadata and
// there is no `min_length` counterpart (a DB column has no minimum length). So
// `#[umbral(min_length = 1)]` is meaningful on a Validate field and rejected on
// a Model field. Keep any newly-shared marker spelled the same on both sides.
// =========================================================================

/// Field rules for a `#[derive(Validate)]` DTO.
#[derive(Default)]
struct ValidateFieldAttrs {
    trim: bool,
    lowercase: bool,
    min_length: Option<usize>,
    max_length: Option<usize>,
    text_format: Option<String>,
    choices: Vec<String>,
    min: Option<f64>,
    max: Option<f64>,
}

impl ValidateFieldAttrs {
    /// True when nothing on this field needs checking — the derive then emits no code
    /// for it at all, rather than a no-op block.
    fn is_empty(&self) -> bool {
        !self.trim
            && !self.lowercase
            && self.min_length.is_none()
            && self.max_length.is_none()
            && self.text_format.is_none()
            && self.choices.is_empty()
            && self.min.is_none()
            && self.max.is_none()
    }

    /// True when the rules operate on a string (so the generated code derefs to `&str`).
    fn is_string_rule(&self) -> bool {
        self.trim
            || self.lowercase
            || self.min_length.is_some()
            || self.max_length.is_some()
            || self.text_format.is_some()
            || !self.choices.is_empty()
    }
}

fn parse_validate_field_attrs(attrs: &[syn::Attribute]) -> syn::Result<ValidateFieldAttrs> {
    let mut parsed = ValidateFieldAttrs::default();
    for attr in attrs {
        if !attr.path().is_ident("umbral") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("trim") {
                parsed.trim = true;
            } else if meta.path.is_ident("lowercase") {
                parsed.lowercase = true;
            } else if meta.path.is_ident("min_length") {
                let lit: syn::LitInt = meta.value()?.parse()?;
                parsed.min_length = Some(lit.base10_parse()?);
            } else if meta.path.is_ident("max_length") {
                let lit: syn::LitInt = meta.value()?.parse()?;
                parsed.max_length = Some(lit.base10_parse()?);
            } else if meta.path.is_ident("email") {
                parsed.text_format = Some("email".to_string());
            } else if meta.path.is_ident("url") {
                parsed.text_format = Some("url".to_string());
            } else if meta.path.is_ident("slug") {
                parsed.text_format = Some("slug".to_string());
            } else if meta.path.is_ident("choices") {
                let arr: syn::ExprArray = meta.value()?.parse()?;
                for elem in arr.elems {
                    match elem {
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(s),
                            ..
                        }) => parsed.choices.push(s.value()),
                        other => {
                            return Err(syn::Error::new_spanned(
                                other,
                                "umbral(choices = [...]) takes string literals",
                            ));
                        }
                    }
                }
            } else if meta.path.is_ident("min") {
                parsed.min = Some(parse_numeric_lit(meta.value()?.parse()?)?);
            } else if meta.path.is_ident("max") {
                parsed.max = Some(parse_numeric_lit(meta.value()?.parse()?)?);
            } else {
                return Err(meta.error(
                    "umbral::Validate accepts: trim, lowercase, min_length = N, \
                     max_length = N, email, url, slug, choices = [\"a\", \"b\"], \
                     min = N, max = N",
                ));
            }
            Ok(())
        })?;
    }
    Ok(parsed)
}

/// `min`/`max` accept an int or a float, so the DTO can bound a price as easily as an age.
fn parse_numeric_lit(lit: syn::Lit) -> syn::Result<f64> {
    match lit {
        syn::Lit::Int(i) => i.base10_parse::<f64>(),
        syn::Lit::Float(f) => f.base10_parse::<f64>(),
        other => Err(syn::Error::new_spanned(
            other,
            "umbral(min/max) takes a numeric literal",
        )),
    }
}

fn expand_validate(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let syn::Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input,
            "#[derive(Validate)] only works on structs with named fields",
        ));
    };
    let syn::Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new_spanned(
            &input,
            "#[derive(Validate)] only works on structs with named fields",
        ));
    };

    let mut checks = Vec::new();
    for field in &fields.named {
        let rules = parse_validate_field_attrs(&field.attrs)?;
        if rules.is_empty() {
            continue;
        }
        let ident = field.ident.as_ref().expect("named field");
        let fname = ident.to_string();
        let optional = is_option_type(&field.ty);

        // Normalisers run FIRST and rewrite in place, so the checks below see the
        // value as it will actually be stored. A `min_length = 1` on an untrimmed
        // "   " would otherwise pass — a blank the framework promised to catch.
        let mut body = Vec::new();
        if rules.trim {
            body.push(quote! { *__v = __v.trim().to_string(); });
        }
        if rules.lowercase {
            body.push(quote! { *__v = __v.to_lowercase(); });
        }
        if let Some(n) = rules.min_length {
            body.push(quote! {
                ::umbral::validate::check_min_length(&mut __errs, #fname, __v, #n);
            });
        }
        if let Some(n) = rules.max_length {
            body.push(quote! {
                ::umbral::validate::check_max_length(&mut __errs, #fname, __v, #n);
            });
        }
        if let Some(fmt) = &rules.text_format {
            body.push(quote! {
                ::umbral::validate::check_text_format(&mut __errs, #fname, __v, #fmt);
            });
        }
        if !rules.choices.is_empty() {
            let allowed = &rules.choices;
            body.push(quote! {
                ::umbral::validate::check_choices(
                    &mut __errs, #fname, __v, &[#(#allowed),*],
                );
            });
        }

        if rules.is_string_rule() {
            // `__v: &mut String`. An `#[umbral(trim)]` on a non-string field fails to
            // compile here, which is the right outcome and a readable message.
            checks.push(if optional {
                quote! {
                    if let ::core::option::Option::Some(__v) = self.#ident.as_mut() {
                        #(#body)*
                    }
                }
            } else {
                quote! {
                    {
                        let __v = &mut self.#ident;
                        #(#body)*
                    }
                }
            });
        }

        // Numeric bounds read the value by copy; nothing to rewrite.
        let mut num = Vec::new();
        if let Some(n) = rules.min {
            num.push(quote! {
                ::umbral::validate::check_min(&mut __errs, #fname, __n as f64, #n);
            });
        }
        if let Some(n) = rules.max {
            num.push(quote! {
                ::umbral::validate::check_max(&mut __errs, #fname, __n as f64, #n);
            });
        }
        if !num.is_empty() {
            checks.push(if optional {
                quote! {
                    if let ::core::option::Option::Some(__n) = self.#ident {
                        #(#num)*
                    }
                }
            } else {
                quote! {
                    {
                        let __n = self.#ident;
                        #(#num)*
                    }
                }
            });
        }
    }

    Ok(quote! {
        impl ::umbral::validate::Validate for #name {
            fn validate(
                &mut self,
            ) -> ::core::result::Result<(), ::umbral::validate::ValidationErrors> {
                let mut __errs = ::umbral::validate::ValidationErrors::new();
                #(#checks)*
                if __errs.is_empty() {
                    ::core::result::Result::Ok(())
                } else {
                    // Every broken rule, not just the first. Making a user fix one
                    // mistake per round-trip is its own kind of bug.
                    ::core::result::Result::Err(__errs)
                }
            }
        }
    })
}

/// Derive [`Validate`] for a request-body DTO.
///
/// Shares its field-attribute vocabulary with `#[derive(Model)]` — `trim`,
/// `lowercase`, `max_length`, `email`, `url`, `slug`, `choices`, `min`, `max` — so
/// there is no second vocabulary to learn and no second definition of "a valid email".
/// The one Validate-only marker is `min_length` (a hard length check; a Model
/// column has no minimum-length concept), so `#[umbral(min_length = 1)]` is valid
/// here but rejected on a Model field.
///
/// ```ignore
/// #[derive(serde::Deserialize, Validate)]
/// struct CreateGoal {
///     #[umbral(trim, min_length = 1, max_length = 80)]
///     scorer: String,
///     #[umbral(choices = ["home", "away"])]
///     side: String,
///     #[umbral(min = 0, max = 120)]
///     minute: i64,
/// }
/// ```
#[proc_macro_derive(Validate, attributes(umbral))]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_validate(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

// =========================================================================
// #[derive(Dto)] — put a hand-shaped response struct into the generated
// TypeScript client (gaps3 #29 item 5).
// =========================================================================

/// Map a Rust type to TypeScript, at expansion time.
///
/// Returns `(ts_type, optional)`. An unrecognised path type maps to its own
/// identifier — which is exactly the interface name `#[derive(Dto)]` emits, so a
/// nested DTO resolves for free without a registry lookup.
fn dto_ts_type(ty: &syn::Type) -> (String, bool) {
    if let Some(inner) = option_inner(ty) {
        let (t, _) = dto_ts_type(inner);
        return (t, true);
    }
    (dto_ts_inner(ty), false)
}

fn dto_ts_inner(ty: &syn::Type) -> String {
    let syn::Type::Path(syn::TypePath { path, .. }) = ty else {
        // A reference, tuple, slice... nothing sane maps here.
        return "unknown".to_string();
    };
    let Some(last) = path.segments.last() else {
        return "unknown".to_string();
    };
    let ident = last.ident.to_string();

    // Generic containers first — their element type recurses.
    if let syn::PathArguments::AngleBracketed(args) = &last.arguments {
        let type_args: Vec<&syn::Type> = args
            .args
            .iter()
            .filter_map(|a| match a {
                syn::GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect();
        match ident.as_str() {
            "Vec" | "VecDeque" | "HashSet" | "BTreeSet" => {
                if let Some(el) = type_args.first() {
                    let (t, opt) = dto_ts_type(el);
                    // `Vec<Option<T>>` is `(T | null)[]`, not `T[] | null`.
                    return if opt {
                        format!("({t} | null)[]")
                    } else {
                        format!("{t}[]")
                    };
                }
                return "unknown[]".to_string();
            }
            // JSON object keys are always strings on the wire, whatever the Rust key type.
            "HashMap" | "BTreeMap" => {
                if let Some(v) = type_args.get(1) {
                    let (t, opt) = dto_ts_type(v);
                    let t = if opt { format!("{t} | null") } else { t };
                    return format!("Record<string, {t}>");
                }
                return "Record<string, unknown>".to_string();
            }
            _ => {}
        }
    }

    match ident.as_str() {
        "String" | "str" | "char" | "Uuid" | "Decimal" => "string".to_string(),
        // Dates and times cross the wire as RFC 3339 / ISO 8601 strings — the same
        // choice `ts_type` makes for the model side, so a DTO and a model agree.
        "DateTime" | "NaiveDate" | "NaiveDateTime" | "NaiveTime" | "Date" | "Time" => {
            "string".to_string()
        }
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" | "f32" | "f64" => "number".to_string(),
        "bool" => "boolean".to_string(),
        // `unknown`, not `any`: the consumer must narrow it, which is the entire point
        // of generating types.
        "Value" | "JsonValue" => "unknown".to_string(),
        // Anything else is assumed to be another `#[derive(Dto)]` struct (or an enum
        // the user types themselves) and is referenced by name.
        other => other.to_string(),
    }
}

/// Read the doc-comment lines off a set of attributes.
fn dto_docs(attrs: &[syn::Attribute]) -> Vec<String> {
    let mut lines = Vec::new();
    for attr in attrs {
        if !attr.path().is_ident("doc") {
            continue;
        }
        if let syn::Meta::NameValue(nv) = &attr.meta
            && let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) = &nv.value
        {
            lines.push(s.value().trim().to_string());
        }
    }
    lines
}

/// `#[serde(rename_all = "...")]` on the struct.
///
/// Honoured, or REJECTED — never ignored. A DTO declaring `rename_all = "camelCase"`
/// serialises `member_id` as `memberId`; a generated client that emitted `member_id`
/// would compile, type-check, and be wrong at runtime against the server that produced
/// it. Silence is the one option that is not available.
fn dto_rename_all(attrs: &[syn::Attribute]) -> syn::Result<Option<String>> {
    let mut found = None;
    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename_all") {
                if let Ok(v) = meta.value()
                    && let Ok(lit) = v.parse::<syn::LitStr>()
                {
                    found = Some((lit.value(), attr.span()));
                }
            } else if let Ok(v) = meta.value() {
                let _ = v.parse::<syn::Lit>();
            }
            Ok(())
        });
    }
    match found {
        None => Ok(None),
        Some((style, span)) => match style.as_str() {
            "camelCase"
            | "snake_case"
            | "SCREAMING_SNAKE_CASE"
            | "kebab-case"
            | "SCREAMING-KEBAB-CASE"
            | "lowercase"
            | "UPPERCASE"
            | "PascalCase" => Ok(Some(style)),
            other => Err(syn::Error::new(
                span,
                format!(
                    "#[derive(Dto)] cannot yet translate `#[serde(rename_all = \"{other}\")]` \
                     into TypeScript field names. Emitting the Rust names anyway would produce \
                     a generated client that compiles and is WRONG against the server that \
                     produced it, so this is an error rather than a silent guess. Use a \
                     supported style (camelCase, snake_case, kebab-case, SCREAMING-KEBAB-CASE, \
                     PascalCase, lowercase, UPPERCASE, SCREAMING_SNAKE_CASE), or rename fields \
                     individually with #[serde(rename = \"...\")]."
                ),
            )),
        },
    }
}

/// Field-level `#[serde(rename = "...")]`, and `#[serde(skip)]`.
/// Errors loudly on `#[serde(flatten)]` because `#[derive(Dto)]` cannot
/// yet inline flattened fields into TypeScript (gaps7 #16 / MACROS-1).
fn dto_field_serde(attrs: &[syn::Attribute]) -> Result<(Option<String>, bool), syn::Error> {
    let mut rename = None;
    let mut skip = false;
    let mut flatten_err: Option<syn::Error> = None;
    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("flatten") {
                flatten_err = Some(syn::Error::new_spanned(
                    &meta.path,
                    "#[derive(Dto)] cannot yet inline a #[serde(flatten)] field into TypeScript",
                ));
            } else if meta.path.is_ident("rename") {
                if let Ok(v) = meta.value()
                    && let Ok(lit) = v.parse::<syn::LitStr>()
                {
                    rename = Some(lit.value());
                }
            } else if meta.path.is_ident("skip") || meta.path.is_ident("skip_serializing") {
                skip = true;
            } else if let Ok(v) = meta.value() {
                let _ = v.parse::<syn::Lit>();
            }
            Ok(())
        });
        if let Some(err) = flatten_err {
            return Err(err);
        }
    }
    Ok((rename, skip))
}

/// Apply serde's `#[serde(rename_all = "...")]` transform to a (snake_case)
/// Rust field name, matching serde's actual per-style behaviour so the
/// generated TypeScript-client key equals the JSON wire key.
///
/// The kebab / screaming-kebab / snake / screaming-snake styles are a straight
/// per-character transform of the field name, NOT a split-and-rejoin: serde
/// derives kebab as `snake.replace('_', "-")`, so a field like `type_` becomes
/// `type-` on the wire. A split-on-`_`-and-`join("-")` would filter the empty
/// segment a trailing/leading/double underscore produces and emit `type`,
/// mismatching the wire key. camelCase / PascalCase route through
/// `to_pascal_case`; for the snake_case identifiers this sees they match
/// serde's state machine (an embedded-uppercase Rust field name — which serde
/// treats char-by-char — is out of scope, Rust fields are snake_case).
fn apply_rename_all(name: &str, style: &str) -> String {
    match style {
        // camelCase / PascalCase route through the canonical `to_pascal_case`
        // (the same state-machine capitalisation the task-handle builder and
        // the reverse-accessor trait names use) so there is one definition of
        // "PascalCase" in the crate.
        "camelCase" => {
            let pascal = to_pascal_case(name);
            let mut chars = pascal.chars();
            match chars.next() {
                Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
        "PascalCase" => to_pascal_case(name),
        // Straight `_` -> `-` replace, exactly as serde derives kebab from
        // snake. Preserves leading/trailing/double underscores as dashes.
        "kebab-case" => name.replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => name.to_uppercase().replace('_', "-"),
        "SCREAMING_SNAKE_CASE" => name.to_uppercase(),
        "UPPERCASE" => name.to_uppercase(),
        "lowercase" => name.to_lowercase(),
        // snake_case: the Rust field name already is one.
        _ => name.to_string(),
    }
}

fn expand_dto(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let name_str = name.to_string();
    let syn::Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input,
            "#[derive(Dto)] only works on structs with named fields",
        ));
    };
    let syn::Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new_spanned(
            &input,
            "#[derive(Dto)] only works on structs with named fields",
        ));
    };

    let rename_all = dto_rename_all(&input.attrs)?;
    let struct_docs = dto_docs(&input.attrs);

    let mut field_tokens = Vec::new();
    for field in &fields.named {
        let (rename, skip) = dto_field_serde(&field.attrs)?;
        if skip {
            // Not serialised → not in the JSON → not in the TypeScript.
            continue;
        }
        let raw = field.ident.as_ref().expect("named field").to_string();
        let json_name = rename.unwrap_or_else(|| match &rename_all {
            Some(style) => apply_rename_all(&raw, style),
            None => raw.clone(),
        });
        let (ts, optional) = dto_ts_type(&field.ty);
        let docs = dto_docs(&field.attrs);
        field_tokens.push(quote! {
            ::umbral::typegen::DtoField {
                name: #json_name,
                ts_type: #ts,
                optional: #optional,
                docs: &[#(#docs),*],
            }
        });
    }

    Ok(quote! {
        ::umbral::inventory::submit! {
            ::umbral::typegen::DtoMeta {
                name: #name_str,
                fields: &[#(#field_tokens),*],
                docs: &[#(#struct_docs),*],
            }
        }
    })
}

/// Put a hand-shaped response struct into the generated TypeScript client.
///
/// `typegen` / `gen-client` emit types from your models — which covers everything
/// except the shape you actually wrote, the moment one handler returns
/// `Json<MemberCard>`. That is the cliff: the generated client is missing precisely the
/// types you needed it for, so you hand-write the lot and stop generating.
///
/// ```ignore
/// #[derive(Serialize, Dto)]
/// struct MemberCard {
///     name: String,
///     matches_played: i64,
///     last_seen: Option<DateTime<Utc>>,
/// }
/// ```
///
/// ```ts
/// export interface MemberCard {
///   name: string;
///   matches_played: number;
///   last_seen?: string | null;
/// }
/// ```
///
/// Registration is at link time (the same `inventory` mechanism `#[derive(Model)]`
/// uses), so a DTO is in the client by virtue of existing — there is no registry to
/// remember to add it to.
#[proc_macro_derive(Dto, attributes(serde))]
pub fn derive_dto(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_dto(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[cfg(test)]
mod rename_tests {
    use super::{apply_rename_all, to_pascal_case};

    #[test]
    fn pascal_and_task_handle_shape_unchanged() {
        // The task-handle builder and DTO PascalCase renames share this.
        assert_eq!(to_pascal_case("send_welcome"), "SendWelcome");
        assert_eq!(to_pascal_case("created_at"), "CreatedAt");
        assert_eq!(to_pascal_case("email"), "Email");
        // Routes through to_snake_case, so acronyms normalise.
        assert_eq!(to_pascal_case("XMLReport"), "XmlReport");
    }

    #[test]
    fn rename_all_normal_snake_case_inputs() {
        assert_eq!(apply_rename_all("created_at", "camelCase"), "createdAt");
        assert_eq!(apply_rename_all("created_at", "PascalCase"), "CreatedAt");
        assert_eq!(apply_rename_all("created_at", "kebab-case"), "created-at");
        assert_eq!(apply_rename_all("created_at", "snake_case"), "created_at");
        assert_eq!(
            apply_rename_all("created_at", "SCREAMING_SNAKE_CASE"),
            "CREATED_AT"
        );
    }

    #[test]
    fn kebab_matches_serde_on_trailing_and_double_underscores() {
        // serde derives kebab as `snake.replace('_', "-")`, so the trailing
        // underscore on a keyword-avoiding field name survives as a dash.
        // The old split-and-join collapsed it to `type`, mismatching the wire.
        assert_eq!(apply_rename_all("type_", "kebab-case"), "type-");
        // A double underscore keeps both dashes (serde does a straight replace).
        assert_eq!(apply_rename_all("foo__bar", "kebab-case"), "foo--bar");
        // Leading underscore is preserved too.
        assert_eq!(apply_rename_all("_leading", "kebab-case"), "-leading");
        // snake_case leaves the raw name (including the trailing `_`) intact.
        assert_eq!(apply_rename_all("type_", "snake_case"), "type_");
        // SCREAMING-KEBAB-CASE is likewise a straight replace after uppercasing.
        assert_eq!(
            apply_rename_all("foo__bar", "SCREAMING-KEBAB-CASE"),
            "FOO--BAR"
        );
    }
}
