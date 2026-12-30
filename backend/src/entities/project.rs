use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Deserialize, Serialize)]
#[sea_orm(table_name = "projects")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub owner_id: Uuid,
    pub bucket_id: Option<Uuid>,
    pub name: String,
    pub description: Option<String>,
    pub settings: Json,
    pub url_mode: String,
    pub access_policy: String,
    pub policy_version: i32,
    pub storage_used_bytes: i64,
    pub storage_reserved_bytes: i64,
    pub storage_limit_bytes: i64,
    pub transforms_used: i64,
    pub transforms_limit: i64,
    pub transforms_total: i64,
    pub created_at: DateTime,
    pub updated_at: DateTime,
    pub deleted_at: Option<DateTime>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::user::Entity",
        from = "Column::OwnerId",
        to = "super::user::Column::Id",
        on_delete = "Cascade"
    )]
    User,
    #[sea_orm(
        belongs_to = "super::storage_bucket::Entity",
        from = "Column::BucketId",
        to = "super::storage_bucket::Column::Id",
        on_delete = "Restrict"
    )]
    StorageBucket,
    #[sea_orm(has_many = "super::api_key::Entity")]
    ApiKey,
    #[sea_orm(has_many = "super::file::Entity")]
    File,
}

impl Related<super::user::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl Related<super::storage_bucket::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::StorageBucket.def()
    }
}

impl Related<super::api_key::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ApiKey.def()
    }
}

impl Related<super::file::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::File.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
