//! `F`-expressions and `Q`-objects — composable predicates and column references.
//!
//! # F-expressions
//!
//! [`F`] wraps a column name as a first-class value so it can appear on the
//! right-hand side of a comparison (column-vs-column WHERE) or inside an
//! atomic update expression.
//!
//! ## Column-vs-column WHERE
//!
//! ```rust,ignore
//! use umbral::orm::F;
//!
//! // WHERE author = editor
//! Post::objects()
//!     .filter(post::AUTHOR.eq_f(F::col("editor")))
//!     .fetch()
//!     .await?;
//! ```
//!
//! ## Atomic update arithmetic
//!
//! ```rust,ignore
//! use umbral::orm::{F, FExpr};
//!
//! // SET views = views + 1
//! Post::objects()
//!     .filter(post::ID.eq(42))
//!     .update_expr("views", F::col("views").add(1))
//!     .await?;
//! ```
//!
//! # Q-objects
//!
//! [`Q`] composes predicates with explicit AND, OR, and NOT so complex
//! boolean trees can be built before being handed to `.filter()`. The
//! existing `&` / `|` operators on `Predicate<T>` continue to work; `Q` adds
//! named constructors and `Q::not` for single-predicate negation.
//!
//! ```rust,ignore
//! use umbral::orm::Q;
//!
//! Post::objects()
//!     .filter(Q::or(post::PUBLISHED.eq(true), post::AUTHOR.eq(user_id)))
//!     .filter(Q::not(post::AUTHOR.eq(spam_user_id)))
//!     .fetch()
//!     .await?;
//! ```

use sea_query::{
    Alias, ColumnName, ColumnRef, Expr as SqExpr, ExprTrait, Func, IntoIden, SimpleExpr, TableName,
};

use super::{Predicate, Subquery};

// ===========================================================================
// F-expressions
// ===========================================================================

/// A reference to a column on the current model's table.
///
/// Use this wherever you need to compare two columns on the same row or
/// reference a column on the right-hand side of an UPDATE `SET` clause.
///
/// # Construction
///
/// ```rust,ignore
/// use umbral::orm::F;
///
/// let col_ref = F::col("views");
/// ```
///
/// # Arithmetic
///
/// [`F::col`] returns an [`FExpr`] that supports `.add(n)`, `.sub(n)`,
/// `.mul(n)`, and `.div(n)` so you can express `SET views = views + 1`
/// without string formatting.
/// `F` is a namespace for the `col` factory method; it has no instance state.
pub struct F;

impl F {
    /// Create an F-expression referencing the column with the given name.
    ///
    /// The name must be a column that exists on the current model's table;
    /// unknown names produce a database-level error at runtime, not a
    /// compile-time one.
    pub fn col(name: impl Into<String>) -> FExpr {
        FExpr {
            inner: FExprInner::Column(name.into()),
        }
    }

    /// Reference a table-qualified column (`"table"."col"`). Use this when
    /// referencing a joined table (via [`QuerySet::join_model`]) or an outer
    /// query table from inside a correlated [`Subquery`] (gaps6 #28).
    pub fn qualified(table: impl Into<String>, col: impl Into<String>) -> FExpr {
        FExpr {
            inner: FExprInner::Qualified(table.into(), col.into()),
        }
    }

    /// Reference an outer or joined table's column using `"table.col"` dot
    /// notation (gaps6 #28).
    ///
    /// ```rust,ignore
    /// // Inside a joined query or correlated subquery:
    /// message::ID.gt_f(F::outer("read_cursor.last_read_message").coalesce(0i64))
    /// ```
    ///
    /// If `table_dot_col` has no `.`, falls back to an unqualified column
    /// reference [`F::col`].
    pub fn outer(table_dot_col: impl Into<String>) -> FExpr {
        let raw = table_dot_col.into();
        if let Some((table, col)) = raw.split_once('.') {
            FExpr {
                inner: FExprInner::Qualified(table.to_string(), col.to_string()),
            }
        } else {
            FExpr {
                inner: FExprInner::Column(raw),
            }
        }
    }

    /// Wrap a scalar [`Subquery`] (`(SELECT ...)`) as an [`FExpr`] so it can
    /// serve as a per-row / per-group threshold in comparisons (gaps6 #28),
    /// optionally chained with [`.coalesce(...)`](FExpr::coalesce).
    pub fn subquery(sub: Subquery) -> FExpr {
        FExpr {
            inner: FExprInner::Subquery(Box::new(sub.into_statement())),
        }
    }
}

/// The internal representation of an F-expression tree.
#[derive(Clone, Debug)]
enum FExprInner {
    /// A bare column reference: `col_name`.
    Column(String),
    /// A table-qualified column reference: `table.col_name`.
    Qualified(String, String),
    /// A scalar subquery `(SELECT ...)`.
    Subquery(Box<sea_query::SelectStatement>),
    /// `COALESCE(expr, fallback)`.
    Coalesce(Box<FExpr>, sea_query::Value),
    /// `lhs + rhs`.
    Add(Box<FExpr>, Box<FExpr>),
    /// `lhs - rhs`.
    Sub(Box<FExpr>, Box<FExpr>),
    /// `lhs * rhs`.
    Mul(Box<FExpr>, Box<FExpr>),
    /// `lhs / rhs`.
    Div(Box<FExpr>, Box<FExpr>),
    /// A literal integer constant.
    LitI64(i64),
}

/// An expression that can appear in a `SET col = <expr>` clause or the RHS of
/// a column comparison ([`FColExt`]).
///
/// Built via [`F::col`], [`F::outer`], [`F::qualified`], or [`F::subquery`]
/// and the combinators on this type.
#[derive(Clone, Debug)]
pub struct FExpr {
    inner: FExprInner,
}

impl FExpr {
    /// Render this expression as a `sea_query::SimpleExpr` for use in an
    /// UPDATE's SET clause or a WHERE condition.
    pub(crate) fn to_simple_expr(&self) -> SimpleExpr {
        match &self.inner {
            FExprInner::Column(name) => SqExpr::col(Alias::new(name.as_str())),
            FExprInner::Qualified(table, col) => {
                SqExpr::col((Alias::new(table.as_str()), Alias::new(col.as_str())))
            }
            FExprInner::Subquery(stmt) => SimpleExpr::SubQuery(
                None,
                Box::new(sea_query::SubQueryStatement::SelectStatement(
                    (**stmt).clone(),
                )),
            ),
            FExprInner::Coalesce(inner, fallback) => {
                Func::coalesce([inner.to_simple_expr(), SimpleExpr::Value(fallback.clone())]).into()
            }
            FExprInner::Add(lhs, rhs) => {
                let l = lhs.to_simple_expr();
                let r = rhs.to_simple_expr();
                l.add(r)
            }
            FExprInner::Sub(lhs, rhs) => {
                let l = lhs.to_simple_expr();
                let r = rhs.to_simple_expr();
                l.sub(r)
            }
            FExprInner::Mul(lhs, rhs) => {
                let l = lhs.to_simple_expr();
                let r = rhs.to_simple_expr();
                l.mul(r)
            }
            FExprInner::Div(lhs, rhs) => {
                let l = lhs.to_simple_expr();
                let r = rhs.to_simple_expr();
                l.div(r)
            }
            FExprInner::LitI64(n) => SimpleExpr::Value(sea_query::Value::BigInt(Some(*n))),
        }
    }

    /// `COALESCE(self, fallback)` — substitutes `fallback` when `self`
    /// evaluates to `NULL` (e.g. a `LEFT JOIN` cursor row or empty scalar
    /// subquery).
    pub fn coalesce(self, fallback: impl Into<sea_query::Value>) -> FExpr {
        FExpr {
            inner: FExprInner::Coalesce(Box::new(self), fallback.into()),
        }
    }

    /// `self + n` — produces `col + n` in the generated SQL.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, n: i64) -> FExpr {
        FExpr {
            inner: FExprInner::Add(Box::new(self), Box::new(FExpr::lit_i64(n))),
        }
    }

    /// `self - n` — produces `col - n` in the generated SQL.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, n: i64) -> FExpr {
        FExpr {
            inner: FExprInner::Sub(Box::new(self), Box::new(FExpr::lit_i64(n))),
        }
    }

    /// `self * n` — produces `col * n` in the generated SQL.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, n: i64) -> FExpr {
        FExpr {
            inner: FExprInner::Mul(Box::new(self), Box::new(FExpr::lit_i64(n))),
        }
    }

    /// `self / n` — produces `col / n` in the generated SQL.
    #[allow(clippy::should_implement_trait)]
    pub fn div(self, n: i64) -> FExpr {
        FExpr {
            inner: FExprInner::Div(Box::new(self), Box::new(FExpr::lit_i64(n))),
        }
    }

    fn lit_i64(n: i64) -> FExpr {
        FExpr {
            inner: FExprInner::LitI64(n),
        }
    }
}

// ===========================================================================
// F-expression predicates on column types.
//
// `IntCol` and `ForeignKeyCol` gain `.eq_f(FExpr)` / `.ne_f(FExpr)` so a
// column-vs-column WHERE is spelled naturally. The `_f` suffix avoids
// collision with the existing `.eq(i64)` methods. The impl lives here in
// expr.rs rather than in column.rs so the column module doesn't need to
// depend on FExpr and the dependency graph stays clean.
// ===========================================================================

/// Qualify bare `ColumnRef::Column(col)` references in `expr` with `table`,
/// leaving already-qualified column references and inner `SubQuery`
/// statements untouched. Used when a `QuerySet` carries an explicit
/// `join_model` so base-table filters like `id > COALESCE(cursor.last, 0)`
/// never collide with identically-named columns on the joined table.
pub(crate) fn qualify_unqualified_columns(expr: SimpleExpr, table: &str) -> SimpleExpr {
    match expr {
        // sea-query 1.0 folded `TableColumn` into `ColumnName(Option<TableName>, column)`:
        // a column with no table in front of it is the bare one to qualify.
        SimpleExpr::Column(ColumnRef::Column(ColumnName(None, col))) => {
            SimpleExpr::Column(ColumnRef::Column(ColumnName(
                Some(TableName(None, Alias::new(table).into_iden())),
                col,
            )))
        }
        SimpleExpr::Unary(op, inner) => {
            SimpleExpr::Unary(op, Box::new(qualify_unqualified_columns(*inner, table)))
        }
        SimpleExpr::Binary(lhs, op, rhs) => SimpleExpr::Binary(
            Box::new(qualify_unqualified_columns(*lhs, table)),
            op,
            Box::new(qualify_unqualified_columns(*rhs, table)),
        ),
        SimpleExpr::Tuple(items) => SimpleExpr::Tuple(
            items
                .into_iter()
                .map(|e| qualify_unqualified_columns(e, table))
                .collect(),
        ),
        SimpleExpr::AsEnum(ty, inner) => {
            SimpleExpr::AsEnum(ty, Box::new(qualify_unqualified_columns(*inner, table)))
        }
        other => other,
    }
}

/// Extension trait that adds `eq_f` / `ne_f` / `gt_f` / `gte_f` / `lt_f` /
/// `lte_f` to column handles so a column can be compared against an
/// [`FExpr`] (another column, a joined/outer column, a scalar subquery, or
/// arithmetic).
pub trait FColExt<T> {
    /// `WHERE <col> = <expr>`.
    fn eq_f(&self, expr: FExpr) -> Predicate<T>;
    /// `WHERE <col> <> <expr>`.
    fn ne_f(&self, expr: FExpr) -> Predicate<T>;
    /// `WHERE <col> > <expr>`.
    fn gt_f(&self, expr: FExpr) -> Predicate<T>;
    /// `WHERE <col> >= <expr>`.
    fn gte_f(&self, expr: FExpr) -> Predicate<T>;
    /// `WHERE <col> < <expr>`.
    fn lt_f(&self, expr: FExpr) -> Predicate<T>;
    /// `WHERE <col> <= <expr>`.
    fn lte_f(&self, expr: FExpr) -> Predicate<T>;
}

macro_rules! impl_f_col_ext {
    ($($ty:path),+ $(,)?) => {
        $(
            impl<T> FColExt<T> for $ty {
                fn eq_f(&self, expr: FExpr) -> Predicate<T> {
                    Predicate::new(SqExpr::col(Alias::new(self.name)).eq(expr.to_simple_expr()))
                }
                fn ne_f(&self, expr: FExpr) -> Predicate<T> {
                    Predicate::new(SqExpr::col(Alias::new(self.name)).ne(expr.to_simple_expr()))
                }
                fn gt_f(&self, expr: FExpr) -> Predicate<T> {
                    Predicate::new(SqExpr::col(Alias::new(self.name)).gt(expr.to_simple_expr()))
                }
                fn gte_f(&self, expr: FExpr) -> Predicate<T> {
                    Predicate::new(SqExpr::col(Alias::new(self.name)).gte(expr.to_simple_expr()))
                }
                fn lt_f(&self, expr: FExpr) -> Predicate<T> {
                    Predicate::new(SqExpr::col(Alias::new(self.name)).lt(expr.to_simple_expr()))
                }
                fn lte_f(&self, expr: FExpr) -> Predicate<T> {
                    Predicate::new(SqExpr::col(Alias::new(self.name)).lte(expr.to_simple_expr()))
                }
            }
        )+
    };
}

impl_f_col_ext!(
    crate::orm::column::IntCol<T>,
    crate::orm::column::NullableIntCol<T>,
    crate::orm::column::ForeignKeyCol<T>,
    crate::orm::column::NullableForeignKeyCol<T>,
    crate::orm::column::StrCol<T>,
    crate::orm::column::NullableStrCol<T>,
    crate::orm::column::F64Col<T>,
    crate::orm::column::NullableF64Col<T>,
    crate::orm::column::DateTimeCol<T>,
    crate::orm::column::NullableDateTimeCol<T>,
    crate::orm::column::NaiveDateTimeCol<T>,
    crate::orm::column::NullableNaiveDateTimeCol<T>,
    crate::orm::column::DateCol<T>,
    crate::orm::column::NullableDateCol<T>,
);

// ===========================================================================
// Q-objects
// ===========================================================================

/// A composable predicate builder.
///
/// `Q` provides named constructors for the three logical connectives — AND,
/// OR, and NOT — so complex WHERE trees can be expressed without reaching
/// for the `&` / `|` operator overloads. Both styles coexist: `Q::and(a, b)`
/// is the same as `a & b`; pick whichever reads better for your query.
///
/// ```rust,ignore
/// use umbral::orm::Q;
///
/// // OR: published OR authored by this user
/// Post::objects()
///     .filter(Q::or(
///         post::PUBLISHED.eq(true),
///         post::AUTHOR.eq(user_id),
///     ))
///     .fetch()
///     .await?;
///
/// // NOT: exclude spam author
/// Post::objects()
///     .filter(Q::not(post::AUTHOR.eq(spam_id)))
///     .fetch()
///     .await?;
///
/// // Nesting: (published AND title contains "rust") OR (author = me)
/// Post::objects()
///     .filter(Q::or(
///         Q::and(post::PUBLISHED.eq(true), post::TITLE.contains("rust")),
///         post::AUTHOR.eq(my_id),
///     ))
///     .fetch()
///     .await?;
/// ```
pub struct Q;

impl Q {
    /// Combine two predicates with logical AND.
    ///
    /// `Q::and(a, b)` is equivalent to `a & b`. Use this form when
    /// building the condition dynamically or when the infix notation
    /// reduces readability (e.g. deeply nested trees).
    pub fn and<T>(a: Predicate<T>, b: Predicate<T>) -> Predicate<T> {
        a & b
    }

    /// Combine two predicates with logical OR.
    ///
    /// `Q::or(a, b)` is equivalent to `a | b`.
    pub fn or<T>(a: Predicate<T>, b: Predicate<T>) -> Predicate<T> {
        a | b
    }

    /// Negate a predicate with logical NOT.
    ///
    /// Wraps the condition's `sea_query::SimpleExpr` in a NOT() wrapper.
    /// Both the default (`cond`) and optional SQLite override
    /// (`cond_sqlite`) are negated element-wise so backend routing stays
    /// correct.
    pub fn not<T>(p: Predicate<T>) -> Predicate<T> {
        use std::marker::PhantomData;
        let negated_cond = p.cond.not();
        let negated_sqlite = p.cond_sqlite.map(|c| c.not());
        Predicate {
            cond: negated_cond,
            cond_sqlite: negated_sqlite,
            _phantom: PhantomData,
        }
    }
}
