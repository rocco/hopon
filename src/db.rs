use std::{path::Path, time::Duration};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

pub async fn connect(path: &Path) -> Result<SqlitePool> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).context("Cannot create database directory")?;
    }
    // Restrict newly-created database files; SQLite uses matching permissions for WAL files.
    let mut file = std::fs::OpenOptions::new();
    file.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        file.mode(0o600);
    }
    file.open(path).context("Cannot open database file")?;
    let options = SqliteConnectOptions::new()
        .filename(path)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(Duration::from_secs(5));
    // One connection serializes this small service's writes and avoids deferred write upgrades.
    // No external HTTP/SMTP calls are made while holding a database transaction.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(options)
        .await?;
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("Database migrations failed")?;
    Ok(pool)
}

/// Operator inspection must never create a database or apply migrations.
pub async fn open_read_only(path: &Path) -> Result<SqlitePool> {
    ensure!(
        path.is_file(),
        "Database does not exist; check DATABASE_PATH"
    );
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .read_only(true)
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5)),
        )
        .await
        .context("Cannot open existing database read-only")
}

/// A process-shared lock serializes SMTP delivery with explicit subscriber deletion.
/// Never remove this lock file while the instance is running: its inode identifies
/// the lock across the API and separate CLI processes sharing the same data volume.
pub async fn delivery_guard(database: &Path) -> Result<std::fs::File> {
    let path =
        std::fs::canonicalize(database).context("Cannot resolve database for delivery lock")?;
    let mut name = path.as_os_str().to_os_string();
    name.push(".delivery.lock");
    tokio::task::spawn_blocking(move || -> Result<std::fs::File> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options
            .open(Path::new(&name))
            .context("Cannot open delivery lock")?;
        file.lock().context("Cannot acquire delivery lock")?;
        Ok(file)
    })
    .await
    .context("Delivery lock task failed")?
}

/// SQLite-aware, consistent live backup. Never overwrite an existing destination.
pub async fn backup(pool: &SqlitePool, destination: &Path) -> Result<()> {
    let name = destination.to_str().context("Backup path must be UTF-8")?;
    if let Some(parent) = destination.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).context("Cannot create backup directory")?;
    }
    let mut file = std::fs::OpenOptions::new();
    file.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        file.mode(0o600);
    }
    file.open(destination)
        .context("Cannot create backup (destination must not exist)")?;
    // VACUUM INTO accepts a bound filename and an existing, empty output file.
    if let Err(error) = sqlx::query("VACUUM INTO ?").bind(name).execute(pool).await {
        let _ = std::fs::remove_file(destination);
        return Err(error).context("SQLite backup failed");
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct BackupReport {
    pub sha256: String,
    pub source_schema_version: i64,
    pub restored_schema_version: i64,
    pub subscribers: i64,
    pub tokens: i64,
    pub queued_messages: i64,
}

/// Restore into a private scratch directory, check integrity and foreign keys,
/// and apply current migrations only to that copy. Never open the source writable.
pub async fn verify_backup(source: &Path) -> Result<BackupReport> {
    ensure!(source.is_file(), "Backup file does not exist");
    let mut wal = source.as_os_str().to_os_string();
    wal.push("-wal");
    ensure!(
        std::fs::metadata(Path::new(&wal)).map_or(true, |metadata| metadata.len() == 0),
        "Verify a completed backup snapshot, not an active WAL database"
    );
    let scratch = tempfile::tempdir().context("Cannot create restore verification directory")?;
    let restored = scratch.path().join("restored.sqlite");
    std::fs::copy(source, &restored).context("Cannot copy backup for verification")?;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut reader = std::fs::File::open(&restored)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 65536];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let sha256 = hex::encode(digest.finalize());
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&restored)
                .read_only(true)
                .immutable(true),
        )
        .await
        .context("Cannot open backup copy")?;
    check_integrity(&pool).await?;
    let versions: Vec<(i64, Vec<u8>, bool)> =
        sqlx::query_as("SELECT version, checksum, success FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await
            .context("Backup has no Hopon migration history")?;
    let migrator = sqlx::migrate!("./migrations");
    let known: Vec<_> = migrator.iter().collect();
    ensure!(
        !versions.is_empty() && versions.len() <= known.len(),
        "Unsupported backup schema; use the matching or a newer Hopon release"
    );
    for ((version, checksum, success), expected) in versions.iter().zip(&known) {
        ensure!(
            *success
                && *version == expected.version
                && checksum.as_slice() == expected.checksum.as_ref(),
            "Backup migration history does not match this release"
        );
    }
    let source_schema_version = versions.last().expect("Nonempty history").0;
    pool.close().await;
    let pool = connect(&restored)
        .await
        .context("Cannot migrate restored backup copy")?;
    check_integrity(&pool).await?;
    let report = BackupReport {
        sha256,
        source_schema_version,
        restored_schema_version: known.last().expect("Embedded migrations exist").version,
        subscribers: sqlx::query_scalar("SELECT COUNT(*) FROM subscribers")
            .fetch_one(&pool)
            .await?,
        tokens: sqlx::query_scalar("SELECT COUNT(*) FROM subscription_tokens")
            .fetch_one(&pool)
            .await?,
        queued_messages: sqlx::query_scalar(
            "SELECT COUNT(*) FROM email_outbox WHERE status = 'pending'",
        )
        .fetch_one(&pool)
        .await?,
    };
    pool.close().await;
    Ok(report)
}

async fn check_integrity(pool: &SqlitePool) -> Result<()> {
    let results: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_all(pool)
        .await?;
    ensure!(results == ["ok"], "Backup integrity check failed");
    ensure!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(pool)
            .await?
            .is_empty(),
        "Backup foreign key check failed"
    );
    Ok(())
}
