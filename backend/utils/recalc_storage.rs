use sea_orm::{ConnectionTrait, Database, Statement};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL not set");
    let db = Database::connect(&db_url).await?;

    let sql = r#"
        UPDATE projects p
        SET storage_used_bytes =
            COALESCE((SELECT SUM(COALESCE(original_bytes, 0)) FROM files WHERE project_id = p.id AND original_status = 'present'), 0)
            +
            COALESCE((SELECT SUM(COALESCE(fv.bytes, 0)) FROM file_variants fv INNER JOIN files f ON f.id = fv.file_id WHERE f.project_id = p.id AND fv.status = 'ready'), 0);
    "#;

    let stmt = Statement::from_string(db.get_database_backend(), sql.to_string());
    let res = db.execute(stmt).await?;
    println!(
        "Updated storage quotas for {} projects based on verified object inventory.",
        res.rows_affected()
    );

    Ok(())
}
