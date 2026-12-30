use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Deserialize, Serialize)]
#[sea_orm(table_name = "project_migration_items")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub migration_id: Uuid,
    pub file_id: Uuid,
    pub variant_id: Option<Uuid>,
    pub object_key: String,
    pub expected_bytes: i64,
    pub expected_checksum: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub updated_at: DateTime,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::project_migration::Entity",
        from = "Column::MigrationId",
        to = "super::project_migration::Column::Id",
        on_delete = "Cascade"
    )]
    ProjectMigration,
}

impl Related<super::project_migration::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ProjectMigration.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
