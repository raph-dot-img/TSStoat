//! The encrypted database. SQLite only sees pseudonyms and ciphertexts.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, Row, params};
use zeroize::Zeroizing;

use crate::record::{Entry, MasterKey, NONCE_LEN, RECORD_VERSION, RecordKeys, SealedRecord, Space};
use crate::{Result, StoreError, files};

/// Marks the file as a TSStoat database ("TSSt").
const APPLICATION_ID: i64 = 0x5453_5374;

/// Record that proves that the database belongs to the vault.
const META: Space = Space::new("meta");
const OWNER_KEY: &[u8] = b"owner";
const OWNER_VALUE: &[u8] = b"TSStoat/v1/database";

type Migration = fn(&rusqlite::Transaction<'_>, &RecordKeys) -> Result<()>;

/// Step `n` upgrades schema `n` to schema `n + 1`. Never change a released
/// step: add a new one, and a fixture in `fixtures/` for the version it leaves.
const MIGRATIONS: &[Migration] = &[create_schema_1];

fn create_schema_1(tx: &rusqlite::Transaction<'_>, keys: &RecordKeys) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE record (
            space   TEXT    NOT NULL,
            id      BLOB    NOT NULL,
            grp     BLOB,
            version INTEGER NOT NULL,
            nonce   BLOB    NOT NULL,
            body    BLOB    NOT NULL,
            PRIMARY KEY (space, id)
        ) STRICT, WITHOUT ROWID;
        CREATE INDEX record_grp ON record (space, grp) WHERE grp IS NOT NULL;",
    )?;
    insert(tx, META, &keys.seal(META, OWNER_KEY, None, OWNER_VALUE)?)
}

/// A set of changes that the database applies completely or not at all.
///
/// Put the new ratchet state and the message that depends on it in the same
/// batch (I8). The values are erased from memory when the batch is dropped.
#[derive(Default)]
pub struct Batch(Vec<Change>);

struct Change {
    space: Space,
    key: Zeroizing<Vec<u8>>,
    /// `None` deletes the record.
    content: Option<Content>,
}

struct Content {
    group: Option<Zeroizing<Vec<u8>>>,
    value: Zeroizing<Vec<u8>>,
}

impl Batch {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces a record.
    pub fn put(&mut self, space: Space, key: &[u8], value: &[u8]) -> &mut Self {
        self.push(space, key, None, value)
    }

    /// Adds or replaces a record that [`Database::group`] can find.
    pub fn put_in_group(
        &mut self,
        space: Space,
        group: &[u8],
        key: &[u8],
        value: &[u8],
    ) -> &mut Self {
        self.push(space, key, Some(Zeroizing::new(group.to_vec())), value)
    }

    /// Deletes a record. A missing record is not an error.
    pub fn delete(&mut self, space: Space, key: &[u8]) -> &mut Self {
        self.0.push(Change {
            space,
            key: Zeroizing::new(key.to_vec()),
            content: None,
        });
        self
    }

    fn push(
        &mut self,
        space: Space,
        key: &[u8],
        group: Option<Zeroizing<Vec<u8>>>,
        value: &[u8],
    ) -> &mut Self {
        self.0.push(Change {
            space,
            key: Zeroizing::new(key.to_vec()),
            content: Some(Content {
                group,
                value: Zeroizing::new(value.to_vec()),
            }),
        });
        self
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Batch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Batch({} changes)", self.0.len())
    }
}

/// An open database. Drop it to erase its keys from memory.
pub struct Database {
    connection: Connection,
    keys: RecordKeys,
    /// Keeps the profile locked as long as the database is open.
    _lock: Arc<File>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Database(..)")
    }
}

impl Database {
    /// Opens the database, creates it if it is missing, and upgrades its schema.
    pub(crate) fn open(path: &Path, master: &MasterKey, lock: Arc<File>) -> Result<Self> {
        // SQLite gives its side files the same rights as the main file.
        drop(files::open_private(path)?);
        let mut connection = Connection::open(path)?;
        configure(&connection)?;
        let keys = RecordKeys::new(master)?;
        migrate(&mut connection, &keys, MIGRATIONS)?;

        let database = Self {
            connection,
            keys,
            _lock: lock,
        };
        match database.get(META, OWNER_KEY) {
            Ok(Some(value)) if value.as_slice() == OWNER_VALUE => Ok(database),
            Ok(_) | Err(StoreError::DamagedRecord { .. }) => Err(StoreError::ForeignDatabase),
            Err(error) => Err(error),
        }
    }

    /// Applies a batch in one transaction. When this returns `Ok`, the changes
    /// are on the disk. When it returns an error, nothing changed.
    pub fn commit(&mut self, batch: &Batch) -> Result<()> {
        let tx = self.connection.transaction()?;
        for change in &batch.0 {
            match &change.content {
                Some(Content { group, value }) => {
                    let group = group.as_ref().map(|group| group.as_slice());
                    insert(
                        &tx,
                        change.space,
                        &self.keys.seal(change.space, &change.key, group, value)?,
                    )?;
                }
                None => {
                    tx.prepare_cached("DELETE FROM record WHERE space = ?1 AND id = ?2")?
                        .execute(params![
                            change.space.name(),
                            self.keys.id(change.space, &change.key)?
                        ])?;
                }
            }
        }
        Ok(tx.commit()?)
    }

    /// Tells whether the database holds no user record.
    pub fn is_empty(&self) -> Result<bool> {
        let used: bool = self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM record WHERE space != ?1)",
            [META.name()],
            |row| row.get(0),
        )?;
        Ok(!used)
    }

    pub fn get(&self, space: Space, key: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let row = self
            .connection
            .prepare_cached(
                "SELECT id, grp, version, nonce, body FROM record WHERE space = ?1 AND id = ?2",
            )?
            .query_row(params![space.name(), self.keys.id(space, key)?], |row| {
                Ok(read_row(space, row))
            })
            .optional()?;
        let Some(row) = row else { return Ok(None) };
        let (version, record) = row?;
        Ok(Some(self.keys.open(space, version, &record)?.value))
    }

    /// Reads all records of a space, in no particular order.
    ///
    /// Each record has its own result, so one damaged record does not hide the
    /// others.
    pub fn scan(&self, space: Space) -> Result<Vec<Result<Entry>>> {
        self.read_many(
            space,
            "SELECT id, grp, version, nonce, body FROM record WHERE space = ?1",
            params![space.name()],
        )
    }

    /// Reads all records of a group, in no particular order.
    pub fn group(&self, space: Space, group: &[u8]) -> Result<Vec<Result<Entry>>> {
        self.read_many(
            space,
            "SELECT id, grp, version, nonce, body FROM record WHERE space = ?1 AND grp = ?2",
            params![space.name(), self.keys.group(space, group)?],
        )
    }

    fn read_many(
        &self,
        space: Space,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<Result<Entry>>> {
        let mut statement = self.connection.prepare_cached(sql)?;
        let mut rows = statement.query(params)?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            entries.push(
                read_row(space, row)
                    .and_then(|(version, record)| self.keys.open(space, version, &record)),
            );
        }
        Ok(entries)
    }

    /// Moves the journal into the main file and empties it, so that deleted
    /// records do not stay in the journal.
    pub fn checkpoint(&self) -> Result<()> {
        self.connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        // Best effort: SQLite also does it when the last connection closes.
        let _ = self.checkpoint();
    }
}

fn configure(connection: &Connection) -> Result<()> {
    // EXCLUSIVE before WAL: the index of the journal then stays in memory.
    // FULL: a commit is on the disk before the network send that follows (I8).
    connection.execute_batch(
        "PRAGMA locking_mode = EXCLUSIVE;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = FULL;
         PRAGMA fullfsync = ON;
         PRAGMA secure_delete = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA trusted_schema = OFF;
         PRAGMA cell_size_check = ON;",
    )?;
    Ok(())
}

fn migrate(connection: &mut Connection, keys: &RecordKeys, steps: &[Migration]) -> Result<()> {
    let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Exclusive)?;
    let found: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let application: i64 = tx.query_row("PRAGMA application_id", [], |row| row.get(0))?;
    let done = usize::try_from(found).map_err(|_| StoreError::ForeignDatabase)?;
    if done > steps.len() {
        return Err(StoreError::NewerSchema { found });
    }
    if done > 0 && application != APPLICATION_ID {
        return Err(StoreError::ForeignDatabase);
    }
    for step in &steps[done..] {
        step(&tx, keys)?;
    }
    tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    tx.pragma_update(None, "user_version", steps.len() as i64)?;
    Ok(tx.commit()?)
}

fn insert(tx: &rusqlite::Transaction<'_>, space: Space, record: &SealedRecord) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO record (space, id, grp, version, nonce, body)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (space, id) DO UPDATE SET
            grp = excluded.grp, version = excluded.version,
            nonce = excluded.nonce, body = excluded.body",
    )?
    .execute(params![
        space.name(),
        record.id,
        record.group,
        RECORD_VERSION,
        record.nonce,
        record.body
    ])?;
    Ok(())
}

/// The file can have been changed, so a wrong type or length is damage, not a
/// programming error.
fn read_row(space: Space, row: &Row<'_>) -> Result<(i64, SealedRecord)> {
    let damaged = |_| StoreError::DamagedRecord {
        space: space.name(),
    };
    let nonce: [u8; NONCE_LEN] = row.get(3).map_err(damaged)?;
    Ok((
        row.get(2).map_err(damaged)?,
        SealedRecord {
            id: row.get(0).map_err(damaged)?,
            group: row.get(1).map_err(damaged)?,
            nonce,
            body: row.get(4).map_err(damaged)?,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Space = Space::new("a");
    const B: Space = Space::new("b");

    fn master(byte: u8) -> MasterKey {
        MasterKey::from_slice(&[byte; 32]).unwrap()
    }

    fn open(dir: &tempfile::TempDir) -> Result<Database> {
        open_with(dir, 7)
    }

    fn open_with(dir: &tempfile::TempDir, key: u8) -> Result<Database> {
        let lock = files::open_private(&dir.path().join("lock"))?;
        Database::open(&dir.path().join("store.db"), &master(key), Arc::new(lock))
    }

    fn value(database: &Database, space: Space, key: &[u8]) -> Option<Vec<u8>> {
        database.get(space, key).unwrap().map(|v| v.to_vec())
    }

    #[test]
    fn put_get_replace_delete() {
        let dir = tempfile::tempdir().unwrap();
        let mut database = open(&dir).unwrap();
        database
            .commit(Batch::new().put(A, b"k", b"1").put(B, b"k", b"2"))
            .unwrap();
        assert_eq!(value(&database, A, b"k").unwrap(), b"1");
        assert_eq!(value(&database, B, b"k").unwrap(), b"2");
        database
            .commit(
                Batch::new()
                    .put(A, b"k", b"3")
                    .delete(B, b"k")
                    .delete(B, b"none"),
            )
            .unwrap();
        drop(database);
        let database = open(&dir).unwrap();
        assert_eq!(value(&database, A, b"k").unwrap(), b"3");
        assert_eq!(value(&database, B, b"k"), None);
    }

    #[test]
    fn groups_and_scan() {
        let dir = tempfile::tempdir().unwrap();
        let mut database = open(&dir).unwrap();
        database
            .commit(
                Batch::new()
                    .put_in_group(A, b"g1", b"1", b"x")
                    .put_in_group(A, b"g1", b"2", b"y")
                    .put_in_group(A, b"g2", b"3", b"z"),
            )
            .unwrap();
        let mut keys: Vec<_> = database
            .group(A, b"g1")
            .unwrap()
            .into_iter()
            .map(|entry| entry.unwrap().key.to_vec())
            .collect();
        keys.sort();
        assert_eq!(keys, [b"1", b"2"]);
        assert_eq!(database.scan(A).unwrap().len(), 3);
        assert!(database.scan(B).unwrap().is_empty());
    }

    /// A failure in the middle of a batch must not leave the ratchet and the
    /// message in different states.
    #[test]
    fn i8_ratchet_and_message_commit_together_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let mut database = open(&dir).unwrap();
        database
            .commit(Batch::new().put(A, b"ratchet", b"1"))
            .unwrap();
        let too_large = vec![0; crate::MAX_VALUE_LEN + 1];
        let mut batch = Batch::new();
        batch
            .put(A, b"ratchet", b"2")
            .put(B, b"message", &too_large);
        assert!(database.commit(&batch).is_err());
        assert_eq!(value(&database, A, b"ratchet").unwrap(), b"1");
        assert_eq!(value(&database, B, b"message"), None);
    }

    /// Runs SQL on the file, as an attacker with the disk would.
    fn tamper(dir: &tempfile::TempDir, sql: &str) {
        let connection = Connection::open(dir.path().join("store.db")).unwrap();
        connection.execute_batch(sql).unwrap();
    }

    #[test]
    fn i7_a_record_copied_to_another_row_is_refused() {
        for (sql, space, key) in [
            // Swap the content of two rows of the same table.
            (
                "CREATE TABLE t AS SELECT * FROM record WHERE space = 'a';
                 UPDATE record SET (nonce, body) =
                    (SELECT nonce, body FROM t WHERE t.id != record.id) WHERE space = 'a';",
                A,
                b"k1",
            ),
            // Move a row to another table.
            (
                "INSERT INTO record SELECT 'b', id, grp, version, nonce, body
                    FROM record WHERE space = 'a' AND grp IS NULL;",
                B,
                b"k1",
            ),
            // Move a row to another group.
            (
                "UPDATE record SET grp = zeroblob(32) WHERE space = 'a';",
                A,
                b"k1",
            ),
            ("UPDATE record SET version = 2 WHERE space = 'a';", A, b"k1"),
            (
                "UPDATE record SET nonce = x'00' WHERE space = 'a';",
                A,
                b"k1",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut database = open(&dir).unwrap();
            database
                .commit(Batch::new().put(A, b"k1", b"1").put(A, b"k2", b"2"))
                .unwrap();
            drop(database);
            tamper(&dir, sql);
            let database = open(&dir).unwrap();
            if space == B {
                // The pseudonym of the other table differs: a lookup finds
                // nothing, and a scan reports the damage.
                assert_eq!(value(&database, B, key), None);
            } else {
                assert!(
                    matches!(
                        database.get(space, key),
                        Err(StoreError::DamagedRecord { .. })
                    ),
                    "{sql}"
                );
            }
            assert!(database.scan(space).unwrap().iter().any(Result::is_err));
        }
    }

    #[test]
    fn a_foreign_or_newer_database_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        drop(open(&dir).unwrap());
        assert!(matches!(
            open_with(&dir, 8),
            Err(StoreError::ForeignDatabase)
        ));
        tamper(&dir, "PRAGMA user_version = 999;");
        assert!(matches!(
            open(&dir),
            Err(StoreError::NewerSchema { found: 999 })
        ));
        tamper(&dir, "PRAGMA user_version = 1; PRAGMA application_id = 1;");
        assert!(matches!(open(&dir), Err(StoreError::ForeignDatabase)));
    }

    /// The fixture is a dump of a database made by schema 1, with the master
    /// key `07` repeated. Each released schema keeps its fixture here.
    #[test]
    fn upgrades_from_each_released_schema() {
        const FIXTURES: [&str; MIGRATIONS.len()] = [include_str!("../fixtures/schema-1.sql")];
        for fixture in FIXTURES {
            let dir = tempfile::tempdir().unwrap();
            tamper(&dir, fixture);
            let database = open(&dir).unwrap();
            assert_eq!(value(&database, A, b"key").unwrap(), b"value");
            assert_eq!(database.group(A, b"group").unwrap().len(), 1);
        }
    }

    #[test]
    fn a_failed_migration_changes_nothing() {
        fn break_after_a_change(tx: &rusqlite::Transaction<'_>, _: &RecordKeys) -> Result<()> {
            tx.execute_batch("DROP TABLE record")?;
            Err(StoreError::Encryption)
        }
        let dir = tempfile::tempdir().unwrap();
        let mut database = open(&dir).unwrap();
        database.commit(Batch::new().put(A, b"k", b"1")).unwrap();
        let steps = [MIGRATIONS, &[break_after_a_change]].concat();
        assert!(migrate(&mut database.connection, &database.keys, &steps).is_err());
        drop(database);
        assert_eq!(value(&open(&dir).unwrap(), A, b"k").unwrap(), b"1");
    }

    #[test]
    fn i7_errors_and_debug_output_hide_content() {
        let mut batch = Batch::new();
        batch.put(A, b"MARKER", b"MARKER");
        assert_eq!(format!("{batch:?}"), "Batch(1 changes)");
        assert!(!batch.is_empty());
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(format!("{:?}", open(&dir).unwrap()), "Database(..)");
    }
}
