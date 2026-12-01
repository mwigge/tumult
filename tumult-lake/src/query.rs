//! Statements built at run time, with their values bound.
//!
//! A reader whose filters or sort a request chooses builds its statement
//! with sea-query and renders it with the Postgres builder. That builder
//! puts every name in double quotes and every value in a `$n` placeholder,
//! and DuckDB reads both. [`Built::select`] renders a statement and hands
//! its values to duckdb-rs. A value of a kind the binder does not cover is
//! an [`UnsupportedValue`], never a panic.
//!
//! A fragment of SQL text with its own bound values, a [`Bound`] such as a
//! scope predicate, joins a built statement through [`fragment`]. Its `$1`,
//! `$2`, and so on are numbered again in the order of the whole statement.
//! A query written as text, such as a rule of the lake, is a table of a
//! built statement through [`table`].

use duckdb::types::Value as DuckValue;
use sea_query::{
    Expr, Func, IntoIden, PostgresQueryBuilder, SelectStatement, TableRef, Value, Values,
};

use crate::bind::Bound;

/// A value of a kind the binder does not hand to duckdb-rs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a value of the kind {kind} cannot be bound to a statement of the lake")]
pub struct UnsupportedValue {
    /// The kind of the value, as sea-query names it.
    pub kind: String,
}

/// A statement built at run time: its text, and the values of its `$n`
/// placeholders. Its text is the statement as a SQL corpus keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    /// The text, with a placeholder where each value goes.
    pub sql: String,
    /// The values of the placeholders, in order.
    pub params: Vec<DuckValue>,
}

impl Built {
    /// `statement` rendered for the lake, with its values bound.
    ///
    /// # Errors
    ///
    /// [`UnsupportedValue`] when the statement holds a value of a kind the
    /// binder does not cover.
    pub fn select(statement: &SelectStatement) -> Result<Self, UnsupportedValue> {
        let (sql, values) = statement.build(PostgresQueryBuilder);
        Ok(Self {
            sql,
            params: bind(values)?,
        })
    }
}

impl AsRef<str> for Built {
    fn as_ref(&self) -> &str {
        &self.sql
    }
}

/// The values of a built statement, as duckdb-rs binds them, in order.
///
/// # Errors
///
/// [`UnsupportedValue`] for the first value of a kind the binder does not
/// cover.
pub fn bind(values: Values) -> Result<Vec<DuckValue>, UnsupportedValue> {
    values.into_iter().map(duck_value).collect()
}

/// `value` as duckdb-rs binds it. A missing value of any kind is NULL.
fn duck_value(value: Value) -> Result<DuckValue, UnsupportedValue> {
    let bound = match value {
        Value::Bool(v) => v.map(DuckValue::Boolean),
        Value::TinyInt(v) => v.map(DuckValue::TinyInt),
        Value::SmallInt(v) => v.map(DuckValue::SmallInt),
        Value::Int(v) => v.map(DuckValue::Int),
        Value::BigInt(v) => v.map(DuckValue::BigInt),
        Value::TinyUnsigned(v) => v.map(DuckValue::UTinyInt),
        Value::SmallUnsigned(v) => v.map(DuckValue::USmallInt),
        Value::Unsigned(v) => v.map(DuckValue::UInt),
        Value::BigUnsigned(v) => v.map(DuckValue::UBigInt),
        Value::Float(v) => v.map(DuckValue::Float),
        Value::Double(v) => v.map(DuckValue::Double),
        Value::String(v) => v.map(DuckValue::Text),
        Value::Char(v) => v.map(|c| DuckValue::Text(c.to_string())),
        Value::Bytes(v) => v.map(DuckValue::Blob),
        // A Postgres enum, and every kind a feature of sea-query adds
        // (arrays, JSON, dates and times): the lake binds none of them. The
        // Postgres builder itself turns an enum into a text with a cast,
        // which DuckDB refuses when it prepares the statement.
        other => return Err(unsupported(&other)),
    };
    Ok(bound.unwrap_or(DuckValue::Null))
}

/// The error for `value`, named by its kind only: the value itself may
/// come from a request, so it stays out of the message.
fn unsupported(value: &Value) -> UnsupportedValue {
    let shown = format!("{value:?}");
    let kind = shown.split('(').next().unwrap_or_default().to_string();
    UnsupportedValue { kind }
}

/// The SQL fragment `bound` as an expression of a built statement, with
/// its values. Each `$n` of its text names one of its own values, as
/// [`crate::bind::Binds`] numbers them; the builder numbers them again in
/// the order of the whole statement.
///
/// The builder reads text in square brackets as a quoted name, so a `$n`
/// there is not numbered again. A map is read with `map_extract_value`,
/// which is what `map[key]` reads.
#[must_use]
pub fn fragment(bound: Bound) -> Expr {
    Expr::cust_with_values(bound.sql, bound.binds.params().to_vec())
}

/// The query `sql` as the table `alias` of a built statement, to read
/// from or to join. `sql` is SQL text, with the values of its `$n`
/// placeholders when it has any, as [`Expr::cust_with_values`] holds them;
/// the builder numbers them again in the order of the whole statement.
///
/// sea-query holds no table written as text. Its Postgres builder writes a
/// custom function with no name as its arguments in parentheses, so the
/// table is `(sql) AS "alias"`, the way a subquery reads.
#[must_use]
pub fn table(sql: Expr, alias: &str) -> TableRef {
    TableRef::FunctionCall(Func::cust("").arg(sql), alias.to_string().into_iden())
}

/// The rows where `expr` matches `pattern` in any case, as
/// `ILIKE ... ESCAPE '\'` reads it. A pattern from
/// [`crate::bind::like_contains`] matches its text anywhere, and a `%` or a
/// `_` in that text only as itself. The pattern is bound.
///
/// It is written as custom SQL: the Postgres builder puts the pattern and
/// its `ESCAPE` of an `ILIKE` in parentheses, which DuckDB does not parse.
#[must_use]
pub fn ilike(expr: Expr, pattern: String) -> Expr {
    Expr::cust_with_exprs("$1 ILIKE $2 ESCAPE '\\'", [expr, Expr::val(pattern)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bind::Binds;
    use sea_query::{EnumTypeName, ExprTrait, JoinType, OptionEnum, Query};

    /// A fresh connection to an empty lake in a temp dir.
    fn lake() -> (tempfile::TempDir, duckdb::Connection) {
        let dir = tempfile::tempdir().expect("temp dir");
        let conn = duckdb::Connection::open(dir.path().join("lake.duckdb")).expect("lake");
        (dir, conn)
    }

    /// The type DuckDB gives the bound `value`, and the value it reads
    /// back, from a real statement.
    fn round_trip(conn: &duckdb::Connection, value: Value) -> (String, DuckValue) {
        let statement = Query::select()
            .expr_as(Expr::cust_with_values("typeof($1)", [value.clone()]), "t")
            .expr_as(Expr::val(value), "v")
            .to_owned();
        let built = Built::select(&statement).expect("a bound value");
        let mut stmt = conn.prepare(&built.sql).expect("prepared");
        stmt.query_row(duckdb::params_from_iter(built.params.iter()), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("a row")
    }

    #[test]
    fn each_value_kind_comes_back_from_a_real_statement_as_it_went_in() {
        let (_dir, conn) = lake();
        let cases = [
            (Value::Bool(Some(true)), "BOOLEAN", DuckValue::Boolean(true)),
            (Value::TinyInt(Some(-8)), "TINYINT", DuckValue::TinyInt(-8)),
            (
                Value::SmallInt(Some(-16)),
                "SMALLINT",
                DuckValue::SmallInt(-16),
            ),
            (Value::Int(Some(-32)), "INTEGER", DuckValue::Int(-32)),
            (
                Value::BigInt(Some(1_774_900_000_000_000_000)),
                "BIGINT",
                DuckValue::BigInt(1_774_900_000_000_000_000),
            ),
            (
                Value::TinyUnsigned(Some(8)),
                "UTINYINT",
                DuckValue::UTinyInt(8),
            ),
            (
                Value::SmallUnsigned(Some(16)),
                "USMALLINT",
                DuckValue::USmallInt(16),
            ),
            (Value::Unsigned(Some(32)), "UINTEGER", DuckValue::UInt(32)),
            (
                Value::BigUnsigned(Some(u64::MAX)),
                "UBIGINT",
                DuckValue::UBigInt(u64::MAX),
            ),
            (Value::Float(Some(1.5)), "FLOAT", DuckValue::Float(1.5)),
            (
                Value::Double(Some(-2.25)),
                "DOUBLE",
                DuckValue::Double(-2.25),
            ),
            (
                Value::String(Some("o'hare_50%".into())),
                "VARCHAR",
                DuckValue::Text("o'hare_50%".into()),
            ),
            (
                Value::Char(Some('é')),
                "VARCHAR",
                DuckValue::Text("é".into()),
            ),
            (
                Value::Bytes(Some(vec![0, 39, 255])),
                "BLOB",
                DuckValue::Blob(vec![0, 39, 255]),
            ),
        ];
        for (value, kind, back) in cases {
            let shown = format!("{value:?}");
            assert_eq!(
                round_trip(&conn, value),
                (kind.to_string(), back),
                "{shown}"
            );
        }
    }

    #[test]
    fn a_missing_value_of_each_kind_is_bound_as_null() {
        let values = Values(vec![
            Value::Bool(None),
            Value::TinyInt(None),
            Value::SmallInt(None),
            Value::Int(None),
            Value::BigInt(None),
            Value::TinyUnsigned(None),
            Value::SmallUnsigned(None),
            Value::Unsigned(None),
            Value::BigUnsigned(None),
            Value::Float(None),
            Value::Double(None),
            Value::String(None),
            Value::Char(None),
            Value::Bytes(None),
        ]);
        let bound = bind(values).expect("every kind binds");
        assert_eq!(bound, vec![DuckValue::Null; 14]);

        let (_dir, conn) = lake();
        let (_, back) = round_trip(&conn, Value::BigInt(None));
        assert_eq!(back, DuckValue::Null);
    }

    #[test]
    fn a_kind_the_binder_does_not_cover_is_an_error_that_names_only_the_kind() {
        let secret = sea_query::Enum {
            type_name: EnumTypeName::from("mood"),
            value: "secret".into(),
        };
        let values = Values(vec![
            Value::Int(Some(1)),
            Value::Enum(OptionEnum::Some(Box::new(secret))),
        ]);

        let error = bind(values).expect_err("an enum is not bound");

        assert_eq!(error.kind, "Enum");
        assert!(!error.to_string().contains("secret"), "{error}");
        assert_eq!(
            bind(Values(vec![Value::Enum(OptionEnum::None("mood".into()))])),
            Err(UnsupportedValue {
                kind: "Enum".into()
            })
        );
    }

    /// The names in the table `t` that `ilike` keeps for a search of
    /// `text`, and the statement that reads them.
    fn found(conn: &duckdb::Connection, text: &str) -> (Vec<String>, String) {
        let statement = Query::select()
            .column("name")
            .from("t")
            .and_where(ilike(Expr::col("name"), crate::bind::like_contains(text)))
            .order_by("name", sea_query::Order::Asc)
            .to_owned();
        let built = Built::select(&statement).expect("bound values");
        let mut stmt = conn.prepare(&built.sql).expect("prepared");
        let names = stmt
            .query_map(duckdb::params_from_iter(built.params.iter()), |row| {
                row.get(0)
            })
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("names");
        (names, built.sql)
    }

    #[test]
    fn a_search_matches_any_case_and_a_wildcard_only_as_itself() {
        let (_dir, conn) = lake();
        conn.execute_batch(
            "CREATE TABLE t (name VARCHAR); INSERT INTO t VALUES \
             ('cache 50% hit'), ('cache 500 hit'), ('O''Neil_run'), ('o''neilXrun')",
        )
        .expect("a table");

        let (names, sql) = found(&conn, "50%");
        assert_eq!(names, ["cache 50% hit"]);
        assert_eq!(
            sql,
            r#"SELECT "name" FROM "t" WHERE "name" ILIKE $1 ESCAPE '\' ORDER BY "name" ASC"#
        );
        assert_eq!(found(&conn, "o'neil_").0, ["O'Neil_run"]);
        assert_eq!(found(&conn, "HIT").0, ["cache 50% hit", "cache 500 hit"]);
    }

    #[test]
    fn a_query_written_as_text_joins_a_built_statement_with_its_values_in_order() {
        let (_dir, conn) = lake();
        conn.execute_batch(
            "CREATE TABLE runs (id VARCHAR, n BIGINT); \
             CREATE TABLE logs (id VARCHAR, ts BIGINT); \
             INSERT INTO runs VALUES ('a', 1), ('b', 2), ('c', 3); \
             INSERT INTO logs VALUES ('a', 10), ('b', 20), ('c', 5)",
        )
        .expect("two tables");
        let late = table(
            Expr::cust_with_values("SELECT id, ts FROM logs WHERE ts >= $1", [10_i64]),
            "l",
        );
        let statement = Query::select()
            .expr(Expr::cust("r.id, l.ts"))
            .from_as("runs", "r")
            .join(JoinType::LeftJoin, late, Expr::cust("l.id = r.id"))
            .and_where(Expr::col(("r", "n")).gte(2_i64))
            .order_by(("r", "id"), sea_query::Order::Asc)
            .to_owned();

        let built = Built::select(&statement).expect("bound values");

        assert_eq!(
            built.sql,
            r#"SELECT r.id, l.ts FROM "runs" AS "r" LEFT JOIN (SELECT id, ts FROM logs WHERE ts >= $1) AS "l" ON l.id = r.id WHERE "r"."n" >= $2 ORDER BY "r"."id" ASC"#
        );
        assert_eq!(built.params, [DuckValue::BigInt(10), DuckValue::BigInt(2)]);
        let mut stmt = conn.prepare(&built.sql).expect("prepared");
        let rows: Vec<(String, Option<i64>)> = stmt
            .query_map(duckdb::params_from_iter(built.params.iter()), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("the runs");
        assert_eq!(rows, [("b".to_string(), Some(20)), ("c".to_string(), None)]);
    }

    #[test]
    fn a_fragment_keeps_its_values_numbered_in_the_order_of_the_statement() {
        let mut binds = Binds::new();
        let envs = ["prod".to_string(), "o'hare".to_string()];
        let scope =
            crate::scope::in_list("target_environment", &envs, &mut binds).expect("a scope");
        let statement = Query::select()
            .column("experiment_id")
            .from("run_roots")
            .and_where(Expr::col("experiment_name").eq("pg-failover"))
            .and_where(fragment(Bound { sql: scope, binds }))
            .and_where(Expr::col("ts_ns").gte(7_i64))
            .to_owned();

        let built = Built::select(&statement).expect("bound values");

        assert_eq!(
            built.sql,
            r#"SELECT "experiment_id" FROM "run_roots" WHERE "experiment_name" = $1 AND (target_environment IN ($2, $3)) AND "ts_ns" >= $4"#
        );
        assert_eq!(
            built.params,
            [
                DuckValue::Text("pg-failover".into()),
                DuckValue::Text("prod".into()),
                DuckValue::Text("o'hare".into()),
                DuckValue::BigInt(7),
            ]
        );
        let text: &str = built.as_ref();
        assert_eq!(text, built.sql);
    }
}
