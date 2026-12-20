mod common;
use common::Fixture;
use hopon::db;

#[tokio::test]
async fn verification_restores_a_copy_without_changing_backup_or_live_data() {
    let fixture = Fixture::new().await;
    fixture.signup("backup@example.com").await;
    assert!(
        db::verify_backup(&fixture.config.database_path)
            .await
            .is_err()
    );
    let path = fixture._dir.path().join("snapshot.sqlite");
    db::backup(&fixture.pool, &path).await.unwrap();
    let original = std::fs::read(&path).unwrap();
    fixture.signup("later@example.com").await;
    let report = db::verify_backup(&path).await.unwrap();
    assert_eq!(report.subscribers, 1);
    assert_eq!(report.queued_messages, 1);
    assert_eq!(report.sha256.len(), 64);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subscribers")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
    assert!(!path.with_extension("sqlite-wal").exists());
}

#[tokio::test]
async fn verification_rejects_missing_corrupt_foreign_key_and_migration_history_damage() {
    let fixture = Fixture::new().await;
    fixture.signup("backup@example.com").await;
    let path = fixture._dir.path().join("snapshot.sqlite");
    assert!(db::verify_backup(&path).await.is_err());
    std::fs::write(&path, b"not SQLite").unwrap();
    assert!(db::verify_backup(&path).await.is_err());
    std::fs::remove_file(&path).unwrap();
    db::backup(&fixture.pool, &path).await.unwrap();
    let pool = db::connect(&path).await.unwrap();
    sqlx::query("UPDATE _sqlx_migrations SET checksum = X'00'")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    assert!(db::verify_backup(&path).await.is_err());
    std::fs::remove_file(&path).unwrap();
    db::backup(&fixture.pool, &path).await.unwrap();
    let pool = db::connect(&path).await.unwrap();
    sqlx::query("PRAGMA foreign_keys=OFF")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE email_outbox SET subscriber_id=99999")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    assert!(db::verify_backup(&path).await.is_err());
}
