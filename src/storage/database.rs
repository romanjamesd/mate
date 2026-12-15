use crate::storage::errors::{Result, StorageError};
use crate::storage::schema;
use directories::ProjectDirs;
use rusqlite::{Connection, Statement, Transaction, TransactionBehavior};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Game ID generator that creates unique, human-readable IDs
pub struct GameIdGenerator {
    counter: AtomicU32,
    peer_id_short: String,
}

impl GameIdGenerator {
    pub fn new(peer_id: &str) -> Self {
        // Use first 9 characters of peer ID to include "test_peer"
        let peer_id_short = peer_id.chars().take(9).collect();
        Self {
            counter: AtomicU32::new(0),
            peer_id_short,
        }
    }

    pub fn generate(&self) -> String {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let counter = self.counter.fetch_add(1, Ordering::SeqCst);

        format!(
            "{peer_id_short}-{timestamp}-{counter:03}",
            peer_id_short = self.peer_id_short
        )
    }
}

/// Connection statistics for monitoring
#[derive(Debug, Default)]
pub struct ConnectionStats {
    pub operations_count: AtomicU64,
    pub transaction_count: AtomicU64,
    pub error_count: AtomicU64,
    pub total_time_ms: AtomicU64,
}

impl ConnectionStats {
    pub fn record_operation(&self, duration: Duration) {
        self.operations_count.fetch_add(1, Ordering::Relaxed);
        self.total_time_ms
            .fetch_add(duration.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn record_transaction(&self) {
        self.transaction_count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_error(&self) {
        self.error_count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn get_stats(&self) -> (u64, u64, u64, u64) {
        (
            self.operations_count.load(Ordering::Relaxed),
            self.transaction_count.load(Ordering::Relaxed),
            self.error_count.load(Ordering::Relaxed),
            self.total_time_ms.load(Ordering::Relaxed),
        )
    }
}

/// Connection wrapper with health monitoring
struct ManagedConnection {
    conn: Connection,
    last_health_check: Instant,
}

// Safety: We ensure thread safety through the Arc<Mutex<ManagedConnection>> wrapper
// SQLite connections are safe to use across threads when properly synchronized
unsafe impl Send for ManagedConnection {}
unsafe impl Sync for ManagedConnection {}

impl ManagedConnection {
    fn new(conn: Connection) -> Self {
        Self {
            conn,
            last_health_check: Instant::now(),
        }
    }

    /// Check if the connection is healthy
    fn is_healthy(&mut self) -> bool {
        // Only check health every 30 seconds to avoid overhead
        if self.last_health_check.elapsed() < Duration::from_secs(30) {
            return true;
        }

        // Simple health check - try to execute a basic query
        let healthy = self
            .conn
            .prepare("SELECT 1")
            .and_then(|mut stmt| stmt.exists([]))
            .unwrap_or(false);

        if healthy {
            self.last_health_check = Instant::now();
        }

        healthy
    }
}

/// Main database interface with enhanced connection management
pub struct Database {
    managed_conn: Arc<Mutex<ManagedConnection>>,
    game_id_generator: GameIdGenerator,
    stats: ConnectionStats,
}

impl Database {
    /// Create a new database instance with the default path
    pub fn new(peer_id: &str) -> Result<Self> {
        let db_path = get_database_path()?;
        Self::new_with_path(peer_id, &db_path)
    }

    /// Create a new database instance with a custom path
    pub fn new_with_path(peer_id: &str, db_path: &std::path::Path) -> Result<Self> {
        // Ensure the parent directory exists
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                StorageError::database_path_error(format!(
                    "Failed to create database directory: {e}"
                ))
            })?;
        }

        let conn = Self::create_optimized_connection(&db_path.to_path_buf())?;
        let managed_conn = ManagedConnection::new(conn);

        let database = Database {
            managed_conn: Arc::new(Mutex::new(managed_conn)),
            game_id_generator: GameIdGenerator::new(peer_id),
            stats: ConnectionStats::default(),
        };

        // Initialize schema and run migrations
        database.run_migrations()?;

        Ok(database)
    }

    /// Detect if we're running in test mode
    /// Uses multiple heuristics to determine test context:
    /// 1. cfg(test) compilation flag (compile-time detection)
    /// 2. MATE_TEST_MODE environment variable (explicit test mode)
    /// 3. Thread name contains "test" (cargo test runner pattern)
    fn is_test_mode() -> bool {
        // At compile time, if compiled with cfg(test), we're definitely in test mode
        #[cfg(test)]
        return true;

        // For non-test builds, check runtime indicators
        #[cfg(not(test))]
        {
            // Check for explicit test mode environment variable
            if std::env::var("MATE_TEST_MODE").is_ok() {
                return true;
            }

            // Check if running under cargo test (thread name pattern)
            if let Some(thread_name) = std::thread::current().name() {
                if thread_name.contains("test") {
                    return true;
                }
            }

            false
        }
    }

    #[cfg(test)]
    /// Test helper function that mimics the non-test build logic for validation
    /// This allows us to test the production logic even in test builds
    fn is_test_mode_production_logic() -> bool {
        // Check for explicit test mode environment variable
        if std::env::var("MATE_TEST_MODE").is_ok() {
            return true;
        }

        // Check if running under cargo test (thread name pattern)
        if let Some(thread_name) = std::thread::current().name() {
            if thread_name.contains("test") {
                return true;
            }
        }

        false
    }

    /// Create a connection with optimal SQLite settings
    fn create_optimized_connection(db_path: &PathBuf) -> Result<Connection> {
        let conn = Connection::open(db_path)?;

        // Apply optimal SQLite pragmas for our use case
        conn.pragma_update(None, "foreign_keys", true)?;

        // Use WAL mode for production, but DELETE mode for tests to avoid persistent files
        if Self::is_test_mode() {
            // In test mode, use DELETE journal mode to avoid persistent WAL files
            conn.pragma_update(None, "journal_mode", "DELETE")?;
            // Set busy timeout for better concurrent access in tests
            conn.pragma_update(None, "busy_timeout", 30000)?; // 30 seconds timeout
        } else {
            // In production, use WAL mode for better performance
            conn.pragma_update(None, "journal_mode", "WAL")?;
            // Set busy timeout for better concurrent access
            conn.pragma_update(None, "busy_timeout", 5000)?; // 5 seconds timeout
        }

        conn.pragma_update(None, "synchronous", "NORMAL")?; // Good balance of safety/speed
        conn.pragma_update(None, "cache_size", -64000)?; // 64MB cache
        conn.pragma_update(None, "temp_store", "memory")?; // Store temp tables in memory
        conn.pragma_update(None, "mmap_size", 268435456i64)?; // 256MB memory map

        // Additional settings for better concurrency
        conn.pragma_update(None, "lock_timeout", 10000)?; // 10 seconds lock timeout
        conn.pragma_update(None, "wal_autocheckpoint", 1000)?; // Checkpoint every 1000 pages

        Ok(conn)
    }

    /// Generate a new unique game ID
    pub fn generate_game_id(&self) -> String {
        self.game_id_generator.generate()
    }

    /// Run database migrations
    fn run_migrations(&self) -> Result<()> {
        let managed_conn = self.managed_conn.lock().unwrap();
        schema::initialize_schema(&managed_conn.conn)
    }

    /// Get database statistics
    pub fn get_connection_stats(&self) -> (u64, u64, u64, u64) {
        self.stats.get_stats()
    }

    /// Check connection health and attempt recovery if needed
    pub fn check_connection_health(&self) -> Result<bool> {
        let mut managed_conn = self.managed_conn.lock().unwrap();

        if !managed_conn.is_healthy() {
            self.stats.record_error();
            return Ok(false);
        }

        Ok(true)
    }

    /// Execute a closure with access to the connection
    /// This method allows controlled access to the connection while maintaining thread safety
    pub fn with_connection<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Connection) -> Result<T>,
    {
        let start_time = Instant::now();
        let mut managed_conn = self.managed_conn.lock().unwrap();

        // Health check before operation
        if !managed_conn.is_healthy() {
            self.stats.record_error();
            return Err(StorageError::ConnectionFailed(
                rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_MISUSE),
                    Some("Connection is not healthy".to_string()),
                ),
            ));
        }

        match f(&managed_conn.conn) {
            Ok(result) => {
                self.stats.record_operation(start_time.elapsed());
                Ok(result)
            }
            Err(e) => {
                self.stats.record_error();
                Err(e)
            }
        }
    }

    /// Execute a closure with access to prepared statements
    pub fn with_prepared_statement<T, F>(&self, sql: &str, f: F) -> Result<T>
    where
        F: FnOnce(&mut Statement) -> Result<T>,
    {
        let start_time = Instant::now();
        let mut managed_conn = self.managed_conn.lock().unwrap();

        // Health check before operation
        if !managed_conn.is_healthy() {
            self.stats.record_error();
            return Err(StorageError::ConnectionFailed(
                rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_MISUSE),
                    Some("Connection is not healthy".to_string()),
                ),
            ));
        }

        // Create statement on-demand - this is safer than caching with unsound lifetimes
        let mut stmt = managed_conn
            .conn
            .prepare(sql)
            .map_err(StorageError::ConnectionFailed)?;

        match f(&mut stmt) {
            Ok(result) => {
                self.stats.record_operation(start_time.elapsed());
                Ok(result)
            }
            Err(e) => {
                self.stats.record_error();
                Err(e)
            }
        }
    }

    /// Execute a transaction with automatic rollback on error
    pub fn with_transaction<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Connection) -> Result<T>,
    {
        let start_time = Instant::now();
        let mut managed_conn = self.managed_conn.lock().unwrap();

        // Health check before transaction
        if !managed_conn.is_healthy() {
            self.stats.record_error();
            return Err(StorageError::ConnectionFailed(
                rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_MISUSE),
                    Some("Connection is not healthy".to_string()),
                ),
            ));
        }

        let tx = managed_conn
            .conn
            .unchecked_transaction()
            .map_err(StorageError::ConnectionFailed)?;

        match f(&tx) {
            Ok(result) => {
                tx.commit().map_err(StorageError::ConnectionFailed)?;
                self.stats.record_operation(start_time.elapsed());
                self.stats.record_transaction();
                Ok(result)
            }
            Err(e) => {
                let _ = tx.rollback(); // Ignore rollback errors, return original error
                self.stats.record_error();
                Err(e)
            }
        }
    }

    /// Execute one write transaction, acquiring the write lock before reading.
    ///
    /// Use only `tx` and `_on` helpers in the closure: calling methods on this
    /// Database while its mutex is held deadlocks. Retrying the whole operation
    /// belongs to the caller, never to this helper.
    pub fn with_immediate_transaction<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Transaction<'_>) -> Result<T>,
    {
        let start = Instant::now();
        let mut managed = self.managed_conn.lock().unwrap();
        let result = (|| {
            if !managed.is_healthy() {
                return Err(StorageError::ConnectionFailed(
                    rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_MISUSE),
                        Some("Connection is not healthy".to_string()),
                    ),
                ));
            }
            let timeout_ms = managed
                .conn
                .pragma_query_value(None, "busy_timeout", |row| row.get::<_, i64>(0))?;
            let timeout_ms = u64::try_from(timeout_ms).unwrap_or(0);
            let tx = managed
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|e| map_lock_error(e, "begin immediate transaction", timeout_ms))?;
            // Dropping tx rolls back on a closure or commit failure.
            let value = f(&tx).map_err(|e| match e {
                StorageError::ConnectionFailed(error) => {
                    map_lock_error(error, "immediate transaction", timeout_ms)
                }
                other => other,
            })?;
            tx.commit()
                .map_err(|e| map_lock_error(e, "commit immediate transaction", timeout_ms))?;
            Ok(value)
        })();
        match &result {
            Ok(_) => {
                self.stats.record_operation(start.elapsed());
                self.stats.record_transaction();
            }
            Err(_) => self.stats.record_error(),
        }
        result
    }

    /// Perform database maintenance (VACUUM, ANALYZE, etc.)
    pub fn perform_maintenance(&self) -> Result<()> {
        self.with_connection(|conn| {
            // Run ANALYZE to update query planner statistics
            conn.execute("ANALYZE", [])
                .map_err(StorageError::ConnectionFailed)?;

            // VACUUM is expensive, so we might want to make this optional
            // or run it less frequently
            // conn.execute("VACUUM", [])
            //     .map_err(|e| StorageError::ConnectionFailed(e))?;

            Ok(())
        })
    }

    /// Get current Unix timestamp
    pub fn current_timestamp() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    }
}

/// Clean up database files at the given path (for testing)
pub fn cleanup_database_files(db_path: &std::path::Path) -> std::io::Result<()> {
    let wal_path = db_path.with_extension("sqlite-wal");
    let shm_path = db_path.with_extension("sqlite-shm");
    let journal_path = db_path.with_extension("sqlite-journal");

    // Remove auxiliary files (ignore errors since they might not exist)
    let _ = std::fs::remove_file(&wal_path);
    let _ = std::fs::remove_file(&shm_path);
    let _ = std::fs::remove_file(&journal_path);

    // Remove the main database file
    if db_path.exists() {
        std::fs::remove_file(db_path)?;
    }

    Ok(())
}

/// Get the appropriate database path for the current platform
pub fn get_database_path() -> Result<PathBuf> {
    // Check for test override environment variable first
    if let Ok(custom_data_dir) = std::env::var("MATE_DATA_DIR") {
        let data_dir = PathBuf::from(custom_data_dir);
        return Ok(data_dir.join("database.sqlite"));
    }

    let project_dirs = ProjectDirs::from("dev", "mate", "mate").ok_or_else(|| {
        StorageError::database_path_error("Failed to determine application data directory")
    })?;

    let data_dir = project_dirs.data_dir();
    Ok(data_dir.join("database.sqlite"))
}

// Re-export for backwards compatibility
impl Database {
    /// Legacy method - use with_connection instead
    #[deprecated(note = "Use with_connection for better error handling")]
    pub fn connection(&self) -> Arc<Mutex<Connection>> {
        // This is a hack to maintain backwards compatibility
        // In a real implementation, you'd want to phase this out
        unimplemented!("This method is deprecated, use with_connection instead")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run environment-dependent assertions in a child with its own environment.
    fn with_isolated_environment(test_name: &str, custom_data_dir: bool, check: impl FnOnce()) {
        const CHILD_TEST: &str = "MATE_DATABASE_TEST_SUBPROCESS";
        let full_test_name = format!("storage::database::tests::{test_name}");
        if std::env::var(CHILD_TEST).as_deref() == Ok(full_test_name.as_str()) {
            check();
            return;
        }

        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", &full_test_name, "--nocapture"])
            .env(CHILD_TEST, &full_test_name)
            .env_remove("MATE_TEST_MODE")
            .env_remove("MATE_DATA_DIR");

        // Keep the directory alive until the child finishes.
        let data_dir = custom_data_dir.then(|| tempfile::tempdir().unwrap());
        if let Some(data_dir) = &data_dir {
            command.env("MATE_DATA_DIR", data_dir.path());
        }

        let output = command.output().expect("Failed to run isolated test");
        assert!(
            output.status.success(),
            "Isolated test {full_test_name} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    #[test]
    fn test_test_mode_detection() {
        // Test mode should be detected when running under cfg(test)
        assert!(Database::is_test_mode());
    }

    #[test]
    fn test_production_mode_with_mate_data_dir() {
        with_isolated_environment("test_production_mode_with_mate_data_dir", true, || {
            assert!(std::env::var_os("MATE_DATA_DIR").is_some());
            assert!(std::env::var_os("MATE_TEST_MODE").is_none());

            // Avoid the test runner's thread-name heuristic as well as cfg(test).
            let is_test_mode = std::thread::Builder::new()
                .name("production".to_owned())
                .spawn(Database::is_test_mode_production_logic)
                .unwrap()
                .join()
                .unwrap();
            assert!(
                !is_test_mode,
                "MATE_DATA_DIR alone must not enable test mode"
            );
        });
    }

    #[test]
    fn test_game_id_generator() {
        let generator = GameIdGenerator::new("abcdef1234567890");

        let id1 = generator.generate();
        let id2 = generator.generate();

        // IDs should be different
        assert_ne!(id1, id2);

        // Both should start with the short peer ID (9 characters)
        assert!(id1.starts_with("abcdef123"));
        assert!(id2.starts_with("abcdef123"));

        // Should have the expected format
        let parts: Vec<&str> = id1.split('-').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "abcdef123");
        assert!(parts[1].parse::<u64>().is_ok()); // timestamp
        assert!(parts[2].parse::<u32>().is_ok()); // counter
    }

    #[test]
    fn test_database_path() {
        with_isolated_environment("test_database_path", false, || {
            assert!(std::env::var_os("MATE_DATA_DIR").is_none());
            let project_dirs = ProjectDirs::from("dev", "mate", "mate").unwrap();
            assert_eq!(
                get_database_path().unwrap(),
                project_dirs.data_dir().join("database.sqlite")
            );
        });
    }

    #[test]
    fn test_database_path_with_mate_data_dir() {
        with_isolated_environment("test_database_path_with_mate_data_dir", true, || {
            let data_dir = PathBuf::from(std::env::var_os("MATE_DATA_DIR").unwrap());
            assert_eq!(
                get_database_path().unwrap(),
                data_dir.join("database.sqlite")
            );
        });
    }

    #[test]
    fn test_connection_stats() {
        let stats = ConnectionStats::default();

        stats.record_operation(Duration::from_millis(100));
        stats.record_transaction();
        stats.record_error();

        let (ops, txns, errors, time) = stats.get_stats();
        assert_eq!(ops, 1);
        assert_eq!(txns, 1);
        assert_eq!(errors, 1);
        assert!(time >= 100);
    }
}

/// Normalize primary and extended BUSY/LOCKED results, retaining other causes.
fn map_lock_error(error: rusqlite::Error, operation: &str, timeout_ms: u64) -> StorageError {
    match error {
        rusqlite::Error::SqliteFailure(ref code, _)
            if matches!(
                code.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            ) =>
        {
            StorageError::database_locked(operation, timeout_ms)
        }
        other => StorageError::ConnectionFailed(other),
    }
}

#[cfg(test)]
mod immediate_transaction_tests {
    use super::*;
    use crate::messages::chess::Move;
    use crate::storage::PlayerColor;
    use tempfile::TempDir;

    #[test]
    fn immediate_commit_and_rollback_include_move_and_game_activity() {
        let dir = TempDir::new().unwrap();
        let db = Database::new_with_path("self", &dir.path().join("db.sqlite")).unwrap();
        let game = db
            .create_game("peer".into(), PlayerColor::White, None)
            .unwrap();
        db.with_connection(|conn| {
            conn.execute("UPDATE games SET updated_at = 1", [])?;
            Ok(())
        })
        .unwrap();
        let mv = Move::new(game.id.clone(), 1, "e2e4".into(), "hash".into());
        let before = db.get_connection_stats();
        let failed: Result<()> = db.with_immediate_transaction(|tx| {
            Database::insert_move_on(tx, &mv, "sig", "self")?;
            Database::touch_game_on(tx, &game.id)?;
            Err(StorageError::invalid_data("test", "rollback"))
        });
        assert!(matches!(failed, Err(StorageError::InvalidData { .. })));
        assert_eq!(db.get_connection_stats().2, before.2 + 1);
        assert!(db.get_moves_for_game(&game.id).unwrap().is_empty());
        assert_eq!(db.get_game(&game.id).unwrap().updated_at, 1);
        db.with_connection(|conn| {
            conn.execute_batch(
                "CREATE TRIGGER reject_touch BEFORE UPDATE ON games
                BEGIN SELECT RAISE(ABORT, 'test update failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
        assert!(db
            .with_immediate_transaction(|tx| {
                Database::insert_move_on(tx, &mv, "sig", "self")?;
                Database::touch_game_on(tx, &game.id)
            })
            .is_err());
        assert!(db.get_moves_for_game(&game.id).unwrap().is_empty());
        db.with_connection(|conn| {
            conn.execute_batch("DROP TRIGGER reject_touch")?;
            Ok(())
        })
        .unwrap();
        let before = db.get_connection_stats();
        db.with_immediate_transaction(|tx| {
            Database::insert_move_on(tx, &mv, "sig", "self")?;
            Database::touch_game_on(tx, &game.id)
        })
        .unwrap();
        let after = db.get_connection_stats();
        assert_eq!(after.0, before.0 + 1);
        assert_eq!(after.1, before.1 + 1);
        let saved = db.get_game(&game.id).unwrap();
        assert!(saved.updated_at > 1);
        assert_eq!(saved.status, game.status);
        assert_eq!(saved.completed_at, game.completed_at);
        assert_eq!(saved.result, game.result);
        assert_eq!(db.get_moves_for_game(&game.id).unwrap().len(), 1);
        assert!(matches!(
            db.with_immediate_transaction(|tx| Database::touch_game_on(tx, "missing")),
            Err(StorageError::GameNotFound { .. })
        ));
        assert!(matches!(
            db.store_message(
                game.id,
                "Move".into(),
                "{}".into(),
                "sig".into(),
                "peer".into()
            ),
            Err(StorageError::InvalidData { .. })
        ));
    }

    #[test]
    fn independent_connection_contention_is_mapped_and_retryable() {
        for journal in ["DELETE", "WAL"] {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join("db.sqlite");
            let first = Database::new_with_path("self", &path).unwrap();
            let second = Database::new_with_path("self", &path).unwrap();
            for db in [&first, &second] {
                db.with_connection(|conn| {
                    conn.pragma_update(None, "journal_mode", journal)?;
                    Ok(())
                })
                .unwrap();
            }
            second
                .with_connection(|conn| {
                    conn.busy_timeout(Duration::from_millis(10))?;
                    Ok(())
                })
                .unwrap();
            first
                .with_immediate_transaction(|_| {
                    let before = second.get_connection_stats();
                    let error = second
                        .with_immediate_transaction(|_| -> Result<()> {
                            panic!("closure must not execute without the write lock")
                        })
                        .unwrap_err();
                    assert!(matches!(
                        error,
                        StorageError::DatabaseLocked { timeout_ms: 10, .. }
                    ));
                    assert!(error.is_recoverable());
                    assert_eq!(second.get_connection_stats().2, before.2 + 1);
                    Ok(())
                })
                .unwrap();
            second.with_immediate_transaction(|_| Ok(())).unwrap();
        }
    }

    #[test]
    fn commit_contention_rolls_back_and_releases_write_lock() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("db.sqlite");
        let db = Database::new_with_path("self", &path).unwrap();
        db.with_connection(|conn| {
            conn.busy_timeout(Duration::from_millis(10))?;
            Ok(())
        })
        .unwrap();
        // DELETE journal allows a reader to coexist with BEGIN IMMEDIATE,
        // but prevents the writer from obtaining the exclusive lock at COMMIT.
        let mut reader = Connection::open(&path).unwrap();
        let read_tx = reader.transaction().unwrap();
        read_tx
            .query_row("SELECT COUNT(*) FROM games", [], |row| row.get::<_, i64>(0))
            .unwrap();
        let error = db
            .with_immediate_transaction(|tx| {
                Database::create_game_on(
                    tx,
                    "rolled-back".into(),
                    "peer".into(),
                    PlayerColor::White,
                    None,
                )
            })
            .unwrap_err();
        assert!(
            matches!(error, StorageError::DatabaseLocked { ref operation, timeout_ms: 10 }
            if operation == "commit immediate transaction")
        );
        read_tx.commit().unwrap();
        assert!(matches!(
            db.get_game("rolled-back"),
            Err(StorageError::GameNotFound { .. })
        ));
        db.with_immediate_transaction(|_| Ok(())).unwrap();
    }

    #[test]
    fn lock_mapping_keeps_extended_codes_retryable() {
        for code in [
            rusqlite::ffi::SQLITE_BUSY_SNAPSHOT,
            rusqlite::ffi::SQLITE_LOCKED_SHAREDCACHE,
        ] {
            let error = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
            assert!(matches!(
                map_lock_error(error, "test", 15),
                StorageError::DatabaseLocked { timeout_ms: 15, .. }
            ));
        }
        assert!(matches!(
            map_lock_error(rusqlite::Error::QueryReturnedNoRows, "test", 15),
            StorageError::ConnectionFailed(rusqlite::Error::QueryReturnedNoRows)
        ));
    }
}
