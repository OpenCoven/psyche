//! Durable SQLite substrate for Psyche contracts.

mod admission;
pub mod automation;
mod connection;
mod error;
mod execution_bindings;
#[cfg(feature = "test-fault-injection")]
#[doc(hidden)]
pub mod migration_test_support;
mod migrations;
mod quarantine;
pub mod receipt_verification;
mod records;
mod retention;
mod transition_rules;
mod transitions;

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, OnceLock},
};

use rusqlite::TransactionBehavior;

pub use admission::{AdmissionDenial, AdmissionFinding, AdmissionOutcome};
pub use error::StoreError;
pub use migrations::CURRENT_DATABASE_VERSION;
pub use quarantine::{
    AuditEvent, QuarantineId, QuarantineReasonCode, QuarantineRecord, QuarantineResolution,
    QuarantineResolutionCode, ResolveQuarantineOutcome,
};
pub use records::IngestOutcome;
pub use retention::PruneReport;
pub use transition_rules::{TransitionDenial, TransitionFinding};
pub use transitions::Transition;

/// Prepares a directory suitable for the durable store.
///
/// Missing directories are created with owner-only permissions on Unix.
/// Existing directories are validated but never have their permissions
/// changed. Returns whether the directory already existed.
///
/// # Errors
///
/// Returns [`StoreError`] when the path cannot be created or does not satisfy
/// the store's directory safety requirements.
pub fn prepare_data_dir(path: &Path) -> Result<bool, StoreError> {
    connection::prepare_data_dir(path)
}

/// A configured connection to Psyche's durable SQLite substrate.
#[derive(Debug)]
pub struct Store {
    connection: rusqlite::Connection,
}

static INITIALIZATION_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

impl Store {
    /// Inspect an existing database in one read-only snapshot, without migration.
    /// A missing database yields `None`. The callback cannot retain the connection.
    pub fn inspect_existing<T>(
        path: &Path,
        read: impl FnOnce(&Self) -> T,
    ) -> Result<Option<T>, StoreError> {
        let Some(connection) = connection::open_existing_reader(path)? else {
            return Ok(None);
        };
        let store = Self { connection };
        // The connection is fresh, so no transaction can already be active.
        // Borrow it immutably to allow ordinary Store::load calls inside the snapshot.
        let tx = store.connection.unchecked_transaction()?;
        let found = tx.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?;
        if found > CURRENT_DATABASE_VERSION {
            return Err(StoreError::UnsupportedDatabaseVersion { found });
        }
        migrations::validate_schema_at(&tx, found)?;
        let result = read(&store);
        tx.commit()?;
        Ok(Some(result))
    }

    /// Opens a store and atomically applies every missing known migration.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let initialization_lock = INITIALIZATION_LOCK.get_or_init(|| Mutex::new(()));
        let _initialization_guard = initialization_guard(initialization_lock)?;
        let (database_path, file_state) = connection::prepare(path)?;
        connection::validate_sidecars(&database_path)?;

        if file_state == connection::DatabaseFileState::Existing {
            let preflight = connection::open_read_only(&database_path)?;
            if let Some(found) = connection::file_user_version(&database_path)?
                && found > CURRENT_DATABASE_VERSION
            {
                return Err(StoreError::UnsupportedDatabaseVersion { found });
            }
            let found = match preflight
                .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
            {
                Ok(found) => found,
                Err(error) => {
                    connection::validate_sidecars(&database_path)?;
                    return Err(error.into());
                }
            };
            if found > CURRENT_DATABASE_VERSION {
                return Err(StoreError::UnsupportedDatabaseVersion { found });
            }
        }

        let mut connection = connection::open_read_write(&database_path)?;
        connection::enforce_database_permissions(&database_path)?;
        connection::validate_sidecars(&database_path)?;
        connection::configure(&connection)?;
        connection::enforce_sidecar_permissions(&database_path)?;

        let transaction = connection.transaction_with_behavior(TransactionBehavior::Exclusive)?;
        let found =
            transaction.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?;
        if found > CURRENT_DATABASE_VERSION {
            return Err(StoreError::UnsupportedDatabaseVersion { found });
        }

        if found < CURRENT_DATABASE_VERSION {
            // Upgrade only a genuine older schema; anything else is corrupt.
            if found > 0 {
                migrations::validate_schema_at(&transaction, found)?;
                receipt_verification::validate_all(&transaction)?;
            }
            for version in (found + 1)..=CURRENT_DATABASE_VERSION {
                migrations::apply_migration_sql(&transaction, version)?;
            }
            transaction.pragma_update(None, "user_version", CURRENT_DATABASE_VERSION)?;
        }
        migrations::validate_current_schema(&transaction)?;
        receipt_verification::schema_present(&transaction)?;
        transaction.commit()?;

        Ok(Self { connection })
    }

    /// Preflight bounded history inside an existing inspection snapshot. A caller
    /// outside that transaction cannot rely on the bound across subsequent reads.
    pub fn within_history_limit(
        &self,
        id: &psyche_core::id::RecordId,
        limit: u32,
    ) -> Result<bool, StoreError> {
        let kind = records::schema_kind_for_id(id);
        self.connection.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM transitions WHERE kind=?1 AND record_id=?2 LIMIT 1 OFFSET ?3)
             AND NOT EXISTS(SELECT 1 FROM execution_binding_revisions WHERE attempt_id=?2 LIMIT 1 OFFSET ?3)",
            rusqlite::params![records::kind_key(kind),id.as_str(),limit], |row| row.get(0)
        ).map_err(Into::into)
    }

    /// Returns SQLite's current application schema version.
    pub fn schema_version(&self) -> Result<u32, StoreError> {
        Ok(self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }
}

fn initialization_guard(lock: &Mutex<()>) -> Result<MutexGuard<'_, ()>, StoreError> {
    lock.lock()
        .map_err(|_| StoreError::InitializationUnavailable)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::initialization_guard;

    #[test]
    fn poisoned_initialization_lock_returns_a_stable_error() {
        let lock = Arc::new(Mutex::new(()));
        let poisoner = Arc::clone(&lock);
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.lock().unwrap();
            panic!("poison initialization lock");
        })
        .join();

        let error = initialization_guard(&lock).unwrap_err();

        assert_eq!(
            error.to_string(),
            "store database initialization is unavailable"
        );
        assert_eq!(
            format!("{error:?}"),
            "StoreError(store database initialization is unavailable)"
        );
    }
}
