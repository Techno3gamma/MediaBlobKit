// Copyright (C) 2025-2026 Techno3gamma. Licensed under GNU AGPLv3.

pub mod config;
mod entities;
mod error;
mod middleware;
pub mod models;
mod pagination;
mod routes;
pub mod services;
pub mod utils;

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
    Argon2,
};
use clap::{Parser, Subcommand};
use entities::{storage_bucket, user};
use migration::{Migrator, MigratorTrait};
use routes::create_routes;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Database, EntityTrait, IntoActiveModel, QueryFilter, Set,
    TransactionTrait,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(author, version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Apply pending migrations
    Migrate,
    /// Reset database (refresh migrations)
    Reset,
    /// Create a superuser
    CreateSuperuser {
        #[arg(short, long)]
        username: String,
    },
    /// Re-encrypt all stored bucket credentials from an old key to the current STORAGE_ENCRYPTION_KEY
    RotateEncryptionKey {
        /// Previous STORAGE_ENCRYPTION_KEY used to decrypt existing bucket credentials
        #[arg(long)]
        old_key: String,
    },
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let config = config::get_config();

    let db = Database::connect(&config.database_url)
        .await
        .expect("Failed to connect to database");

    let cli = Cli::parse();

    match &cli.command {
        Some(Commands::Migrate) => {
            Migrator::up(&db, None).await.expect("Migration failed");
            println!("Migrations applied successfully");
        }
        Some(Commands::Reset) => {
            Migrator::refresh(&db)
                .await
                .expect("Migration refresh failed");
            println!("Database reset successfully");
        }
        Some(Commands::CreateSuperuser { username }) => {
            let password = rpassword::prompt_password("Enter password: ").unwrap();
            let salt = SaltString::generate(&mut OsRng);
            let argon2 = Argon2::default();
            let password_hash = argon2
                .hash_password(password.as_bytes(), &salt)
                .unwrap()
                .to_string();

            let user = user::ActiveModel {
                id: Set(Uuid::new_v4()),
                username: Set(username.clone()),
                password: Set(password_hash),
                role: Set(user::Role::Su),
                created_at: Set(chrono::Utc::now().naive_utc()),
                ..Default::default()
            };

            match user.insert(&db).await {
                Ok(_) => println!("Superuser '{}' created successfully", username),
                Err(e) => eprintln!("Failed to create superuser: {}", e),
            }
        }
        Some(Commands::RotateEncryptionKey { old_key }) => {
            if config.storage_encryption_key.is_none() {
                eprintln!(
                    "STORAGE_ENCRYPTION_KEY (or MBK_ENCRYPTION_KEY) must be set in the environment"
                );
                std::process::exit(1);
            }

            let txn = db
                .begin()
                .await
                .expect("Failed to start database transaction");
            let buckets = storage_bucket::Entity::find()
                .all(&txn)
                .await
                .expect("Failed to query storage_buckets");

            let mut rotated = 0usize;
            let mut already_current = 0usize;
            let now = chrono::Utc::now().naive_utc();

            for bucket in buckets {
                let creds = match utils::crypto::decrypt_credentials_with_secret(
                    &bucket.encrypted_credentials,
                    old_key,
                ) {
                    Ok(c) => c,
                    Err(old_err) => {
                        if utils::crypto::decrypt_credentials(&bucket.encrypted_credentials).is_ok()
                        {
                            already_current += 1;
                            println!(
                                "Bucket {} ({}): already decryptable with current STORAGE_ENCRYPTION_KEY, skipping",
                                bucket.name, bucket.id
                            );
                            continue;
                        }
                        eprintln!(
                            "Failed to decrypt bucket {} ({}) with --old-key: {}",
                            bucket.name, bucket.id, old_err
                        );
                        std::process::exit(1);
                    }
                };

                let new_encrypted = utils::crypto::encrypt_credentials(&creds)
                    .expect("Failed to re-encrypt bucket credentials");
                let new_version = bucket.encryption_key_version + 1;
                let bucket_name = bucket.name.clone();
                let bucket_id = bucket.id;

                let mut active = bucket.into_active_model();
                active.encrypted_credentials = Set(new_encrypted);
                active.encryption_key_version = Set(new_version);
                active.updated_at = Set(now);
                active
                    .update(&txn)
                    .await
                    .expect("Failed to update bucket credentials");

                rotated += 1;
                println!(
                    "Bucket {} ({}): re-encrypted (encryption_key_version={})",
                    bucket_name, bucket_id, new_version
                );
            }

            txn.commit()
                .await
                .expect("Failed to commit encryption key rotation");
            println!(
                "Key rotation complete: {} rotated, {} already current",
                rotated, already_current
            );
        }
        None => {
            if config.auto_migrate {
                tracing::info!("Checking and running pending database migrations...");
                if let Err(e) = Migrator::up(&db, None).await {
                    tracing::error!("Failed to run database migrations: {}", e);
                } else {
                    tracing::info!("Database migrations checked/applied successfully");
                }
            } else {
                tracing::info!("Auto-migration disabled via AUTO_MIGRATE=false");
            }

            // Auto-create superuser if configured
            if let (Some(username), Some(password)) = (&config.su_username, &config.su_password) {
                let user_exists = user::Entity::find()
                    .filter(user::Column::Username.eq(username))
                    .one(&db)
                    .await
                    .expect("Failed to check for existing user");

                if user_exists.is_none() {
                    let salt = SaltString::generate(&mut OsRng);
                    let argon2 = Argon2::default();
                    let password_hash = argon2
                        .hash_password(password.as_bytes(), &salt)
                        .unwrap()
                        .to_string();

                    let user = user::ActiveModel {
                        id: Set(Uuid::new_v4()),
                        username: Set(username.clone()),
                        password: Set(password_hash),
                        role: Set(user::Role::Su),
                        created_at: Set(chrono::Utc::now().naive_utc()),
                        ..Default::default()
                    };

                    match user.insert(&db).await {
                        Ok(_) => println!("Auto-created superuser '{}'", username),
                        Err(e) => eprintln!("Failed to auto-create superuser: {}", e),
                    }
                } else {
                    println!("Superuser '{}' already exists, skipping creation", username);
                }
            }

            // One-time idempotent legacy S3 import & binding before enabling bucket-dependent workers
            match services::s3::import_legacy_bucket_if_needed(&db).await {
                Ok(services::s3::LegacyImportOutcome::NothingToImport) => {
                    tracing::info!("No unassigned legacy projects found");
                }
                Ok(services::s3::LegacyImportOutcome::ImportedOrBound {
                    bucket_id,
                    bound_projects,
                }) => {
                    tracing::info!(
                        bucket_id = %bucket_id,
                        bound_projects,
                        "Legacy storage imported and bound to projects"
                    );
                }
                Ok(services::s3::LegacyImportOutcome::AwaitingManualMapping {
                    unassigned_projects,
                }) => {
                    tracing::warn!(
                        unassigned_projects,
                        "Unassigned legacy projects detected without legacy S3 env vars; waiting for administrator mapping"
                    );
                }
                Err(e) => {
                    tracing::error!("Legacy storage import error: {}", e);
                }
            }

            let broadcaster = services::broadcaster::Broadcaster::new(500);

            let cors_layer = if config.allowed_origins.is_empty() {
                tower_http::cors::CorsLayer::permissive()
            } else {
                let origins: Vec<axum::http::HeaderValue> = config
                    .allowed_origins
                    .iter()
                    .filter_map(|o| o.parse().ok())
                    .collect();
                tower_http::cors::CorsLayer::new()
                    .allow_origin(origins)
                    .allow_methods(tower_http::cors::Any)
                    .allow_headers(tower_http::cors::Any)
            };

            let app = create_routes(db.clone(), broadcaster.clone()).layer(cors_layer);

            // Spawn background worker
            let worker_db = db.clone();
            let worker_broadcaster = broadcaster.clone();
            tokio::spawn(async move {
                let worker = services::worker::Worker::new(worker_db, worker_broadcaster).await;
                worker.run().await;
            });

            // Spawn background storage reconciler
            let recon_db = db.clone();
            tokio::spawn(async move {
                let reconciler = services::reconciler::ReconcilerService::new(recon_db);
                reconciler.run().await;
            });

            // Spawn background bucket migration runner
            let mig_db = db.clone();
            tokio::spawn(async move {
                let runner = services::migrator::MigrationRunner::new(mig_db);
                runner.run().await;
            });

            // Spawn cleanup scheduler
            let cleanup_db = db.clone();
            tokio::spawn(async move {
                let cleanup = services::cleanup::CleanupService::new(cleanup_db);
                cleanup.run_scheduler().await;
            });

            let addr = format!("{}:{}", config.host, config.port);
            let listener = tokio::net::TcpListener::bind(&addr)
                .await
                .unwrap_or_else(|e| panic!("Failed to bind to {}: {}", addr, e));
            println!("Listening on {}", listener.local_addr().unwrap());
            axum::serve(listener, app)
                .with_graceful_shutdown(shutdown_signal())
                .await
                .unwrap();
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    tracing::info!("Shutdown signal received, starting graceful shutdown...");
}
