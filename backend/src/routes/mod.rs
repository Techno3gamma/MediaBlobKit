mod api_keys;
mod auth;
mod buckets;
mod files;
mod health;
pub mod jobs;
mod media;
mod projects;
pub mod upload;
mod users;

use axum::{
    middleware,
    routing::{delete, get, post, put},
    Router,
};
use sea_orm::DatabaseConnection;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

use crate::middleware::auth::auth_middleware;
use crate::middleware::role::require_su;
use crate::services::broadcaster::Broadcaster;

// Define the OpenAPI documentation
#[derive(OpenApi)]
#[openapi(
    servers((url = "/api", description = "MediaBlobKit API")),
    paths(
        health::health_check,
        auth::login,
        auth::refresh,
        auth::logout,
        auth::me,
        users::create_user,
        users::list_users,
        users::update_user,
        users::delete_user,
        buckets::list_buckets,
        buckets::create_bucket,
        buckets::update_bucket,
        buckets::check_bucket_connection,
        buckets::delete_bucket,
        buckets::list_bucket_grants,
        buckets::add_bucket_grant,
        buckets::remove_bucket_grant,
        buckets::map_legacy_projects,
        projects::create_project,
        projects::list_projects,
        projects::get_project,
        projects::update_project,
        projects::delete_project,
        projects::restore_project,
        projects::sync_variants,
        projects::delete_originals,
        projects::recalculate_storage,
        projects::get_reconciliation_status,
        projects::start_migration,
        projects::list_migrations,
        projects::resume_migration,
        projects::cancel_migration,
        projects::cleanup_source_after_migration,
        api_keys::create_api_key,
        api_keys::list_api_keys,
        api_keys::update_api_key,
        api_keys::delete_api_key,
        upload::upload_file,
        upload::upload_image,
        jobs::list_jobs,
        jobs::list_admin_jobs,
        jobs::retry_job,
        jobs::job_events,
        files::list_files,
        files::get_file,
        files::get_file_content,
        files::create_signed_url,
        files::generate_file_variants,
        files::delete_file,
        files::batch_delete_files,
    ),
    components(
        schemas(
            health::HealthResponse,
            auth::LoginRequest,
            auth::LoginResponse,
            auth::RefreshRequest,
            auth::RefreshResponse,
            auth::LogoutRequest,
            auth::LogoutResponse,
            auth::ErrorResponse,
            auth::UserProfile,
            users::CreateUserRequest,
            users::UserResponse,
            users::UserRole,
            crate::entities::user::Role,
            buckets::CreateBucketRequest,
            buckets::UpdateBucketRequest,
            buckets::BucketGrantRequest,
            buckets::BucketGrantResponse,
            buckets::MapLegacyRequest,
            buckets::StorageBucketResponse,
            projects::CreateProjectRequest,
            projects::UpdateProjectRequest,
            projects::StartMigrationRequest,
            projects::ProjectResponse,
            projects::ReconciliationTaskResponse,
            projects::UnresolvedObjectInfo,
            projects::ReconciliationStatusResponse,
            projects::ProjectMigrationResponse,
            crate::models::settings::ApiKeyPermissions,
            crate::models::settings::ApiKeyVariantLimits,
            crate::models::settings::VariantConfig,
            api_keys::CreateApiKeyRequest,
            api_keys::UpdateApiKeyRequest,
            api_keys::ApiKeyResponse,
            upload::FileUploadResponse,
            upload::ImageUploadResponse,
            jobs::JobResponse,
            jobs::PaginatedProjectJobsResponse,
            crate::services::file_presenter::FileResponse,
            crate::services::file_presenter::FileVariantDetail,
            crate::services::file_presenter::FileStorageSummary,
            files::SignedUrlRequest,
            files::SignedUrlResponse,
            files::VariantJobRef,
            files::GenerateVariantsResponse,
            files::BatchDeleteRequest,
            files::BatchDeleteResponse,
        )
    ),
    tags(
        (name = "General", description = "General API information"),
        (name = "Authentication", description = "Authentication endpoints for login, token refresh, and logout"),
        (name = "User Management", description = "User management endpoints (superuser access required)"),
        (name = "Storage Buckets", description = "Dashboard-managed storage bucket connections"),
        (name = "Project Management", description = "Project management endpoints"),
        (name = "Project Migrations", description = "Project bucket migration endpoints"),
        (name = "Project API Keys", description = "API Key management endpoints"),
        (name = "File Upload", description = "File and Image upload endpoints"),
        (name = "File Management", description = "File retrieval, variants, and serving endpoints"),
        (name = "Jobs", description = "Background job management endpoints")
    ),
    info(
        title = "MediaBlobKit API",
        version = "0.2.0",
        description = "A Rust/Axum application for media blob management with scoped API keys, managed delivery, dynamic variants, and storage migrations",
    ),
    modifiers(&SecurityAddon)
)]
struct ApiDoc;

struct SecurityAddon;

impl utoipa::Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.as_mut().unwrap();
        components.add_security_scheme(
            "bearer_auth",
            utoipa::openapi::security::SecurityScheme::Http(
                utoipa::openapi::security::Http::new(
                    utoipa::openapi::security::HttpAuthScheme::Bearer,
                ),
            ),
        );
        components.add_security_scheme(
            "api_key",
            utoipa::openapi::security::SecurityScheme::ApiKey(
                utoipa::openapi::security::ApiKey::Header(
                    utoipa::openapi::security::ApiKeyValue::new("x-api-key"),
                ),
            ),
        );
    }
}

pub fn create_routes(db: DatabaseConnection, broadcaster: Broadcaster) -> Router {
    let swagger_router: Router = SwaggerUi::new("/swagger-ui")
        .url("/api-docs/openapi.json", ApiDoc::openapi())
        .into();

    // Protected dashboard routes that require JWT auth
    let protected_routes = Router::new()
        .route("/auth/me", get(auth::me))
        .route("/buckets", get(buckets::list_buckets).post(buckets::create_bucket))
        .route("/buckets/map-legacy", post(buckets::map_legacy_projects))
        .route(
            "/buckets/{id}",
            put(buckets::update_bucket)
                .patch(buckets::update_bucket)
                .delete(buckets::delete_bucket),
        )
        .route("/buckets/{id}/check", post(buckets::check_bucket_connection))
        .route(
            "/buckets/{id}/grants",
            get(buckets::list_bucket_grants).post(buckets::add_bucket_grant),
        )
        .route(
            "/buckets/{id}/grants/{user_id}",
            delete(buckets::remove_bucket_grant),
        )
        .route("/projects", post(projects::create_project).get(projects::list_projects))
        .route(
            "/projects/{id}",
            get(projects::get_project)
                .put(projects::update_project)
                .delete(projects::delete_project),
        )
        .route("/projects/{id}/restore", post(projects::restore_project))
        .route("/projects/{id}/sync-variants", post(projects::sync_variants))
        .route("/projects/{id}/delete-originals", post(projects::delete_originals))
        .route(
            "/projects/{id}/recalculate-storage",
            post(projects::recalculate_storage),
        )
        .route(
            "/projects/{id}/reconciliation",
            get(projects::get_reconciliation_status),
        )
        .route(
            "/projects/{id}/migrations",
            post(projects::start_migration).get(projects::list_migrations),
        )
        .route(
            "/projects/{id}/migrations/{migration_id}/resume",
            post(projects::resume_migration),
        )
        .route(
            "/projects/{id}/migrations/{migration_id}/cancel",
            post(projects::cancel_migration),
        )
        .route(
            "/projects/{id}/migrations/{migration_id}/cleanup-source",
            post(projects::cleanup_source_after_migration),
        )
        .route(
            "/projects/{id}/keys",
            post(api_keys::create_api_key).get(api_keys::list_api_keys),
        )
        .route(
            "/projects/{id}/keys/{key_id}",
            axum::routing::patch(api_keys::update_api_key).delete(api_keys::delete_api_key),
        )
        .route("/admin/jobs", get(jobs::list_admin_jobs))
        .route("/admin/jobs/{id}/retry", post(jobs::retry_job))
        .route("/admin/jobs/events", get(jobs::job_events))
        .layer(middleware::from_fn(auth_middleware));

    // File routes supporting both API Key and User JWT
    let file_routes = Router::new()
        .route("/files", get(files::list_files))
        .route("/files/batch-delete", post(files::batch_delete_files))
        .route("/files/{id}", get(files::get_file).delete(files::delete_file))
        .route("/files/{id}/content", get(files::get_file_content))
        .route("/files/{id}/signed-url", post(files::create_signed_url))
        .route("/files/{id}/variants", post(files::generate_file_variants))
        .layer(axum::middleware::from_fn_with_state(
            db.clone(),
            crate::middleware::auth::dual_auth_middleware,
        ));

    // Su and Admin user management routes
    let su_routes = Router::new()
        .route("/users", post(users::create_user).get(users::list_users))
        .route(
            "/users/{id}",
            axum::routing::patch(users::update_user).delete(users::delete_user),
        )
        .layer(middleware::from_fn(require_su))
        .layer(middleware::from_fn(auth_middleware));

    let rate_limiter = crate::middleware::rate_limit::RateLimiter::new(120, 60);

    // Managed media delivery routes (GET & HEAD)
    let media_routes = Router::new()
        .route(
            "/m/{file_id}",
            get(media::serve_original).head(media::serve_original),
        )
        .route(
            "/m/{file_id}/{variant_name}",
            get(media::serve_variant).head(media::serve_variant),
        );

    let app_routes = Router::new()
        .route("/health", get(health::health_check))
        .route("/favicon.ico", get(|| async { axum::http::StatusCode::NO_CONTENT }))
        .route("/auth/login", post(auth::login))
        .route("/auth/refresh", post(auth::refresh))
        .route("/auth/logout", post(auth::logout))
        .merge(media_routes)
        .merge(protected_routes)
        .merge(su_routes)
        .merge(file_routes)
        .merge(
            Router::new()
                .route("/upload/file", post(upload::upload_file))
                .route("/upload/image", post(upload::upload_image))
                .layer(axum::extract::DefaultBodyLimit::max(50 * 1024 * 1024))
                .route("/jobs", get(jobs::list_jobs))
                .layer(axum::middleware::from_fn_with_state(
                    db.clone(),
                    crate::middleware::api_key::api_key_auth,
                )),
        )
        .layer(axum::middleware::from_fn_with_state(
            rate_limiter,
            crate::middleware::rate_limit::rate_limit_middleware,
        ))
        .layer(axum::Extension(broadcaster))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(db);

    use axum::{response::Redirect, routing::get_service};
    use tower_http::services::{ServeDir, ServeFile};

    let public = std::path::PathBuf::from(
        std::env::var_os("STATIC_DIR").unwrap_or_else(|| "public".into()),
    );
    let index = ServeFile::new(public.join("index.html"));
    let mut ui = Router::new()
        .route("/", get(|| async { Redirect::temporary("/dashboard/") }))
        .route("/dashboard", get(|| async { Redirect::temporary("/dashboard/") }))
        .nest_service("/dashboard/assets", ServeDir::new(public.join("assets")))
        .route(
            "/dashboard/favicon.svg",
            get_service(ServeFile::new(public.join("favicon.svg"))),
        )
        .route(
            "/dashboard/icons.svg",
            get_service(ServeFile::new(public.join("icons.svg"))),
        );

    for path in [
        "/dashboard/",
        "/dashboard/login",
        "/dashboard/projects",
        "/dashboard/media",
        "/dashboard/jobs",
        "/dashboard/users",
        "/dashboard/settings",
        "/dashboard/settings/buckets",
    ] {
        ui = ui.route(path, get_service(index.clone()));
    }

    Router::new()
        .merge(swagger_router)
        .nest("/api", app_routes.clone())
        .merge(app_routes)
        .merge(ui)
}
