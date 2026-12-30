use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Deserialize, Serialize)]
#[sea_orm(table_name = "files")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub project_id: Uuid,
    #[sea_orm(unique)]
    pub s3_key: String,
    pub filename: String,
    pub mime_type: String,
    pub size: i64,
    pub original_status: String, // present, deleted, missing, unknown
    pub original_bytes: Option<i64>,
    pub original_width: Option<i32>,
    pub original_height: Option<i32>,
    pub status: String, // uploaded, processing, ready, error
    pub variants_json: Json,
    pub content_hash: Option<String>,
    pub created_at: DateTime,
    pub updated_at: DateTime,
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
    #[sea_orm(has_many = "super::file_variant::Entity")]
    FileVariant,
}

impl Related<super::project::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Project.def()
    }
}

impl Related<super::file_variant::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::FileVariant.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
