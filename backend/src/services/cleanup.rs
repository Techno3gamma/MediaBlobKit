use chrono::{Datelike, Utc};
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use std::time::Duration;

use crate::entities::{file, file_variant, project, refresh_token};
use crate::services::s3::bucket_resolver;
use crate::utils::extract_s3_key_for_bucket;

pub struct CleanupService {
    db: DatabaseConnection,
}

impl CleanupService {
    pub fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }

    pub async fn run_scheduler(self) {
        tracing::info!("Cleanup Scheduler started");
        let mut interval = tokio::time::interval(Duration::from_secs(86400));
        let mut last_reset_month = 0;

        loop {
            interval.tick().await;

            if let Err(e) = self.clean_soft_deleted_projects().await {
                tracing::error!("Cleanup Scheduler | Error cleaning projects: {}", e);
            }

            if let Err(e) = self.clean_expired_refresh_tokens().await {
                tracing::error!("Cleanup Scheduler | Error cleaning refresh tokens: {}", e);
            }

            let now = Utc::now();
            if now.day() == 1 && now.month() != last_reset_month {
                if let Err(e) = self.reset_monthly_transforms().await {
                    tracing::error!(
                        "Cleanup Scheduler | Error resetting monthly transforms: {}",
                        e
                    );
                } else {
                    last_reset_month = now.month();
                }
            }
        }
    }

    async fn clean_soft_deleted_projects(&self) -> Result<(), Box<dyn std::error::Error>> {
        let threshold = Utc::now().naive_utc() - chrono::Duration::days(30);

        let projects_to_delete = project::Entity::find()
            .filter(project::Column::DeletedAt.is_not_null())
            .filter(project::Column::DeletedAt.lt(threshold))
            .all(&self.db)
            .await?;

        if projects_to_delete.is_empty() {
            return Ok(());
        }

        for p in projects_to_delete {
            if let Ok((_proj, bucket, s3_service)) =
                bucket_resolver().resolve_for_project(&self.db, p.id).await
            {
                let files = file::Entity::find()
                    .filter(file::Column::ProjectId.eq(p.id))
                    .all(&self.db)
                    .await?;

                for f in files {
                    let _ = s3_service.delete_object(&f.s3_key).await;

                    let variants = file_variant::Entity::find()
                        .filter(file_variant::Column::FileId.eq(f.id))
                        .all(&self.db)
                        .await?;
                    for v in variants {
                        let _ = s3_service.delete_object(&v.object_key).await;
                    }

                    if let Some(legacy) = f.variants_json.as_object() {
                        for (_v_name, v_path) in legacy {
                            if let Some(v_str) = v_path.as_str() {
                                let k = extract_s3_key_for_bucket(v_str, &bucket.bucket_name);
                                let _ = s3_service.delete_object(&k).await;
                            }
                        }
                    }
                }
            }

            project::Entity::delete_by_id(p.id).exec(&self.db).await?;
        }

        Ok(())
    }

    async fn clean_expired_refresh_tokens(&self) -> Result<(), Box<dyn std::error::Error>> {
        let threshold = Utc::now().naive_utc() - chrono::Duration::days(7);

        refresh_token::Entity::delete_many()
            .filter(
                refresh_token::Column::Revoked
                    .eq(true)
                    .or(refresh_token::Column::ExpiresAt.lt(threshold)),
            )
            .exec(&self.db)
            .await?;

        Ok(())
    }

    async fn reset_monthly_transforms(&self) -> Result<(), Box<dyn std::error::Error>> {
        project::Entity::update_many()
            .col_expr(project::Column::TransformsUsed, Expr::value(0i64))
            .exec(&self.db)
            .await?;

        Ok(())
    }
}
