use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use hopon::{
    admin,
    config::Config,
    db,
    domain::{Clock, SystemClock},
    email::{self, SmtpMailer},
    routes::{AppState, router},
    subscriptions,
    templates::Templates,
    turnstile::CloudflareVerifier,
};
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[arg(long, default_value = ".env", global = true)]
    env_file: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Validate configuration and templates without opening the database.
    CheckConfig,
    /// Export current subscribers to stdout, including per-recipient unsubscribe URLs.
    Export,
    /// Apply database migrations and exit.
    Migrate,
    /// Write a consistent live SQLite backup to a new file (inside the container).
    Backup { destination: PathBuf },
    /// Verify restoration and migrations in a temporary copy, without loading instance configuration.
    VerifyBackup { source: PathBuf },
    /// Read subscriber totals and delivery queue health; timestamps are Unix seconds (UTC).
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Inspect an address privately; never print tokens or message bodies.
    InspectSubscriber {
        #[arg(long)]
        email: String,
        #[arg(long)]
        json: bool,
    },
    /// Preview deletion; --execute permanently removes this subscriber and related records.
    DeleteSubscriber {
        #[arg(long)]
        email: String,
        #[arg(long, conflicts_with = "dry_run")]
        execute: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
    /// Check the local readiness endpoint without reading configuration or opening SQLite.
    Healthcheck {
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Some(Command::VerifyBackup { source }) = &cli.command {
        println!(
            "{}",
            serde_json::to_string_pretty(&db::verify_backup(source).await?)?
        );
        return Ok(());
    }
    if let Some(Command::Healthcheck { port }) = cli.command {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()?
            .get(format!("http://127.0.0.1:{port}/health/ready"))
            .send()
            .await?
            .error_for_status()?;
        return Ok(());
    }
    ensure!(
        cli.env_file.exists() || cli.env_file == std::path::Path::new(".env"),
        "Specified environment file does not exist"
    );
    let config = Config::load(&cli.env_file)?;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_new(&config.log_filter).context("Invalid RUST_LOG filter")?)
        .json()
        .with_writer(std::io::stderr)
        .init();
    if matches!(cli.command, Some(Command::CheckConfig)) {
        Templates::load(&config)?;
        tracing::info!("Configuration and templates are valid");
        return Ok(());
    }
    match &cli.command {
        Some(Command::DeleteSubscriber {
            email,
            execute,
            json,
            ..
        }) => {
            ensure!(
                config.database_path.is_file(),
                "Database does not exist; check DATABASE_PATH"
            );
            let pool = if *execute {
                db::connect(&config.database_path).await?
            } else {
                db::open_read_only(&config.database_path).await?
            };
            print_report(
                &admin::delete_subscriber(&pool, &config, email, *execute).await?,
                *json,
            )?;
            return Ok(());
        }
        Some(Command::Status { json }) => {
            let pool = db::open_read_only(&config.database_path).await?;
            print_report(&admin::status(&pool, SystemClock.now()).await?, *json)?;
            return Ok(());
        }
        Some(Command::InspectSubscriber { email, json }) => {
            let pool = db::open_read_only(&config.database_path).await?;
            let report =
                admin::inspect_subscriber(&pool, &config, email, SystemClock.now()).await?;
            print_report(
                &serde_json::json!({"found":report.is_some(), "details":report}),
                *json,
            )?;
            return Ok(());
        }
        _ => {}
    }
    let pool = db::connect(&config.database_path).await?;
    match cli.command {
        Some(Command::Export) => {
            subscriptions::export_csv(&pool, &config, SystemClock.now(), std::io::stdout()).await?;
            return Ok(());
        }
        Some(Command::Migrate) => return Ok(()),
        Some(Command::Backup { destination }) => {
            db::backup(&pool, &destination).await?;
            tracing::info!("Database backup completed");
            return Ok(());
        }
        _ => {}
    }
    let templates = Templates::load(&config)?;
    let mailer = SmtpMailer::new(config.clone())?;
    let verifier = Arc::new(CloudflareVerifier::new(config.clone())?);
    let state = AppState::new(
        config.clone(),
        pool.clone(),
        templates,
        verifier,
        Arc::new(SystemClock),
    );
    let listener = tokio::net::TcpListener::bind(config.listen_addr)
        .await
        .context("Cannot bind LISTEN_ADDR")?;
    let (stop_tx, mut stop_rx) = watch::channel(false);
    let worker_pool = pool.clone();
    let worker = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(config.outbox_poll_seconds));
        loop {
            tokio::select! {
                _ = stop_rx.changed() => break,
                _ = interval.tick() => {
                    if email::cleanup(&worker_pool, &config, SystemClock.now()).await.is_err() {
                        tracing::error!("Database cleanup failed");
                    }
                    // Bound each batch so shutdown and other tasks remain responsive.
                    for _ in 0..20 {
                        match email::deliver_one(&worker_pool, &config, &mailer, SystemClock.now()).await {
                            Ok(true) => {},
                            Ok(false) => break,
                            Err(_) => {tracing::error!("Outbox processing failed"); break;}
                        }
                        if *stop_rx.borrow() { break; }
                    }
                }
            }
        }
    });
    tracing::info!(address = %listener.local_addr()?, "Hopon listening");
    let result = axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await;
    let _ = stop_tx.send(true);
    worker.await?;
    pool.close().await;
    result?;
    Ok(())
}

fn print_report(value: &impl serde::Serialize, json: bool) -> Result<()> {
    let value = serde_json::to_value(value)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!("Timestamps are Unix seconds (UTC).");
        print_fields(&value, 0);
    }
    Ok(())
}

fn print_fields(value: &serde_json::Value, indent: usize) {
    match value {
        serde_json::Value::Object(fields) => {
            for (key, value) in fields {
                print!("{:indent$}{}:", "", key.replace('_', " "));
                if value.is_object() || value.is_array() {
                    println!();
                    print_fields(value, indent + 2);
                } else {
                    println!(
                        " {}",
                        value
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| value.to_string())
                    );
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                print_fields(item, indent + 2);
            }
        }
        _ => println!("{:indent$}{}", "", value),
    }
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
}
