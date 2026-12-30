use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Deserialize, Serialize)]
#[sea_orm(table_name = "project_migrations")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub project_id: Uuid,
    pub source_bucket_id: Uuid,
    pub destination_bucket_id: Uuid,
    pub status: String,
    pub total_objects: i64,
    pub copied_objects: i64,
    pub verified_objects: i64,
    pub total_bytes: i64,
    pub copied_bytes: i64,
    pub retained_source_bytes: i64,
    pub source_cleaned_at: Option<DateTime>,
    pub last_error: Option<String>,
    pub started_by: Uuid,
    pub created_at: DateTime,
    pub updated_at: DateTime,
    pub completed_at: Option<DateTime>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::project::Entity",
        from = "Column::ProjectId",
        to = "super::project::Column::Id",
        on_delete = "Cascade"
    )]
    Project,
    #[sea_orm(has_many = "super::project_migration_item::Entity")]
    ProjectMigrationItem,
}

impl Related<super::project::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Project.def()
    }
}

impl Related<super::project_migration_item::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ProjectMigrationItem.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
