use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Deserialize, Serialize)]
#[sea_orm(table_name = "storage_buckets")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub owner_id: Option<Uuid>,
    pub name: String,
    pub provider: String,
    pub endpoint: Option<String>,
    pub region: String,
    pub bucket_name: String,
    pub public_base_url: Option<String>,
    pub access_mode: String,
    pub visibility: String,
    pub encrypted_credentials: String,
    pub encryption_key_version: i32,
    pub connection_status: String,
    pub last_checked_at: Option<DateTime>,
    pub last_error: Option<String>,
    pub is_legacy_default: bool,
    pub created_at: DateTime,
    pub updated_at: DateTime,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::project::Entity")]
    Project,
    #[sea_orm(has_many = "super::bucket_access_grant::Entity")]
    BucketAccessGrant,
}

impl Related<super::project::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Project.def()
    }
}

impl Related<super::bucket_access_grant::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::BucketAccessGrant.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
