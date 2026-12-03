//! The statements of the store itself: the schema version and the
//! storage version (`store.rs`, `writer.rs`, `backup.rs`). The schema
//! steps keep their own statements in `migrate`.

pub(crate) const SCHEMA_META_EXISTS: &str =
    "SELECT count(*) > 0 FROM information_schema.tables WHERE table_name = 'schema_meta'";

pub(crate) const NEWEST_SCHEMA_VERSION: &str =
    "SELECT max(value) FROM schema_meta WHERE key = 'version'";

pub(crate) const SCHEMA_VERSION: &str = "SELECT value FROM schema_meta WHERE key = 'version'";

pub(crate) const STORAGE_VERSION: &str = "SELECT tags['storage_version'] FROM duckdb_databases() \
    WHERE database_name = current_database()";

pub(crate) const SCHEMA_VERSION_AS_V: &str =
    "SELECT value AS v FROM schema_meta WHERE key = 'version'";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        SCHEMA_META_EXISTS,
        NEWEST_SCHEMA_VERSION,
        SCHEMA_VERSION,
        SCHEMA_VERSION_AS_V,
        STORAGE_VERSION
    ]
}
