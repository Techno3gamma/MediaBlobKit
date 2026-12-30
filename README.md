# MediaBlobKit

[![Rust](https://img.shields.io/badge/rust-stable-brightgreen.svg)](https://www.rust-lang.org/)
[![Axum](https://img.shields.io/badge/axum-0.8-blue.svg)](https://github.com/tokio-rs/axum)
[![SeaORM](https://img.shields.io/badge/sea--orm-1.1-orange.svg)](https://www.sea-ql.org/SeaORM/)
[![React](https://img.shields.io/badge/react-19-blue.svg)](https://react.dev/)
[![TypeScript](https://img.shields.io/badge/typescript-6.0-blue.svg)](https://www.typescriptlang.org/)
[![Vite](https://img.shields.io/badge/vite-8.2-purple.svg)](https://vitejs.dev/)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)

**MediaBlobKit** is an async media storage and image processing service with a built-in React administration dashboard, powered by **Rust**, **Axum**, **SeaORM**, and **PostgreSQL**. It handles multi-tenant project isolation, dashboard-managed S3-compatible storage buckets, explicit API key permissions, managed media delivery, dynamic image variants, accurate object inventory accounting, live bucket migration, and background worker queues using `FOR UPDATE SKIP LOCKED`.

## Key Features

### Backend (`backend/`)
* **Dashboard-Managed Storage Buckets**: Register and verify AWS S3, MinIO, Oracle Object Storage, and S3-compatible buckets in **Settings → Storage Buckets**. Credentials are encrypted at rest with AES-256-GCM (`STORAGE_ENCRYPTION_KEY`) and custom endpoints are validated against `APPROVED_STORAGE_ENDPOINTS` (blocking metadata services and unapproved redirects).
* **Explicit Scoped API Keys**: Keys require explicit `read`, `write`, `delete`, and `create_variants` booleans, plus optional dynamic variant limits (`max_width`, `max_height`, `max_variants_per_image`, `max_daily_transforms`, `allowed_formats`).
* **Managed Media Delivery**: Serve stable media URLs (`GET/HEAD /m/{file_id}` and `/m/{file_id}/{variant_name}`) with HTTP `Range`, `ETag`, `If-None-Match`, active-content isolation, and `public`, `signed` (`POST /api/files/{id}/signed-url`), or `authenticated` policies.
* **Dynamic Image Variants**: Request project presets (`?variants=thumb,card`), inline `custom_variants` during `POST /api/upload/image`, or additive variants on existing images via `POST /api/files/{id}/variants`.
* **Accurate Object Inventory & Backfill**: Tracks original availability (`present`, `deleted`, `missing`, `unknown`) and individual `file_variants` byte sizes, reserves quota before concurrent writes, and reconciles legacy installations via resumable background tasks and **Recalculate Storage**.
* **Live Project Bucket Migration**: Move a project between storage buckets with write pausing, in-flight drain, checksum verification, atomic cutover, preserved managed URLs (`/m/{file_id}`), and optional post-cutover source cleanup.
* **Lock-Free Background Queue**: Distributed worker queue using PostgreSQL `FOR UPDATE SKIP LOCKED` with retry backoff and SSE job updates.

### Dashboard (`frontend/`)
* **Settings → Storage Buckets**: Register, test, edit, share (`bucket_access_grants`), and delete unreferenced buckets.
* **Project Management**: Require a permitted bucket (with **Quick add bucket** during creation), configure `direct` vs `managed` delivery and `public`/`signed`/`authenticated` access policies, inspect reconciliation progress, and run **Migrate Storage**.
* **API Key Management**: Paired mutually exclusive Allow/Deny choices for all four permissions, dynamic variant limit inputs when `Create variants` is allowed, and atomic permission updates.
* **Media Gallery & Inspector**: Displays total stored bytes per item, original vs individual variant sizes and statuses, inline `custom_variants` upload, and on-demand dynamic variant generation.

## API Key Permissions & Error Responses

Every API key carries four explicit permissions:

| Permission | Allowed Operations |
| --- | --- |
| `read` | List files (`GET /api/files`), read metadata (`GET /api/files/{id}`), read protected content (`GET /api/files/{id}/content`), issue signed URLs (`POST /api/files/{id}/signed-url`), read authenticated `/m/*`, list project jobs (`GET /api/jobs`) |
| `write` | Upload raw files (`POST /api/upload/file`) and images with project presets (`POST /api/upload/image`) |
| `delete` | Delete a file (`DELETE /api/files/{id}`) and batch-delete (`POST /api/files/batch-delete`) |
| `create_variants` | Generate custom variants on existing images (`POST /api/files/{id}/variants`) |
| `write` + `create_variants` | Upload an image with inline `custom_variants` (`POST /api/upload/image`) |
| Dashboard JWT only | Manage presets, buckets, migrations, users, and API keys |

**Error Semantics:**
* `401 Unauthorized`: Missing, invalid, inactive, or expired API key / JWT / signed URL.
* `403 Forbidden`: Valid credentials lacking the required permission for the operation.
* `404 Not Found`: Missing resource or resource belonging to a different project than the API key.
* `409 Conflict`: Variant name collision with different settings, unavailable original image for transforms, bucket edit/delete blocked by assigned projects, incomplete reconciliation blocking migration, or project writes paused during active migration.

**Write-Only & Create-Only Callers:** Callers with `write` or `create_variants` without `read` receive success acknowledgments without disclosing existing protected metadata, URLs, or signed links. Duplicate uploads for authorized readers (`read: true`) continue returning HTTP `200` with `duplicate: true`, the existing ID, URLs, and message without re-processing or charging quota.

## Dynamic Variant Limits & Delivery Policies

* **Limits Hierarchy**: Dynamic transforms enforce the strictest limit across application bounds (`10000×10000` max dimensions, `100,000,000` max decoded pixels, max 20 variants per batch), project limits (`max_variant_width`, `max_variant_height`, `max_variants_per_image`), and API key `variant_limits` (`max_width`, `max_height`, `max_variants_per_image`, `max_daily_transforms`, `allowed_formats`).
* **Delivery Modes**:
  * `direct`: Provider storage URLs (disallowed for `private` buckets on creation or switch).
  * `managed`: Streams objects through MBK at `/m/{file_id}` and `/m/{file_id}/{variant_name}` with `Range`, `ETag`, `If-None-Match`, and active-content isolation (`X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src 'none'; sandbox` for active types).
* **Managed Policies**:
  * `public`: Anonymous requests permitted (`Cache-Control: public, max-age=3600`).
  * `signed`: Requires HMAC-SHA256 grant issued by `POST /api/files/{id}/signed-url` bound to file, variant, expiry, and `policy_version` (`Cache-Control: private, no-store`). Bucket migrations preserve `policy_version` so existing signed links remain valid across storage moves.
  * `authenticated`: Requires `x-api-key` (with `read`) or authorized dashboard session (`Cache-Control: private, no-store`).

## Environment Variables

Fresh installations require **no S3 environment variables**—all storage buckets are managed in **Settings → Storage Buckets**.

```env
HOST=0.0.0.0
PORT=3000
DATABASE_URL=postgres://postgres:password@localhost:5432/mediablobkit
JWT_SECRET=super_secret_jwt_key_at_least_32_chars_long
STORAGE_ENCRYPTION_KEY=replace_with_32_byte_hex_or_strong_secret
APPROVED_STORAGE_ENDPOINTS=https://*.amazonaws.com,http://minio:9000
# SIGNING_SECRET=optional_separate_hmac_secret
# PUBLIC_BASE_URL=https://media.example.org
WORKER_CONCURRENCY=1
AUTO_MIGRATE=true
ALLOWED_ORIGINS=https://client.example.org
# SU_USERNAME=admin
# SU_PASSWORD=
```

## Upgrade & Deployment Guide (From Legacy Releases)

> **Important Breaking Change:** Every pre-existing API key is backfilled during migration with `read: true`, `write: true`, `delete: false`, and `create_variants: false`. Customers relying on automated deletion via API keys must explicitly grant `delete` permission in the dashboard after upgrading.

### Recommended Deployment Order
1. **Maintenance Window**: Stop all older worker replicas and API instances so older workers cannot write legacy `variants_json` maps or mutate objects during the schema transition.
2. **Database Backup**: Take a full PostgreSQL backup (`pg_dump`) before running migrations.
3. **Configure Secrets**: Set `STORAGE_ENCRYPTION_KEY` in the deployment environment (outside PostgreSQL). Keep `APPROVED_STORAGE_ENDPOINTS` configured for any MinIO or custom S3 endpoints.
4. **Temporary Legacy Import Inputs**: If upgrading an existing database with projects that have no `bucket_id`, keep the legacy environment variables (`AWS_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `S3_BUCKET_NAME`, `S3_PROVIDER`, `S3_ENDPOINT`) set for the first boot of the upgraded release.
   * On startup, MediaBlobKit acquires a PostgreSQL advisory lock (idempotent across replicas), imports those credentials into **Default Storage**, binds all unassigned projects to it, and starts background reconciliation tasks for each existing project.
   * If legacy credentials are unavailable in env vars, unassigned projects remain paused until an administrator registers a bucket in **Settings → Storage Buckets** and maps them via `POST /api/buckets/map-legacy`.
5. **Verify & Remove Legacy Env Vars**: Wait for automatic storage reconciliation to show `completed` in **Project Settings → Storage & Reconciliation** (or **Media Gallery**), then remove the legacy `AWS_*` and `S3_*` environment variables and restart cleanly.

### Restart & Migration Recovery
* **Reconciliation Recovery**: Interrupted reconciliation scans resume from their `last_file_id` checkpoint on startup. Unresolved S3 errors mark the scan `incomplete` and block bucket migration until **Recalculate Storage** succeeds.
* **Bucket Migration Recovery**: Active migrations pause project writes and drain in-flight jobs before snapshotting objects. If the server restarts mid-copy, the migration runner automatically resumes unverified items on startup (or via `POST /api/projects/{id}/migrations/{migration_id}/resume`). Reads continue serving from the source bucket until every item is verified and cutover commits atomically. Source copies are retained by default (`retained_source_bytes`) and can be cleaned up explicitly only after cutover.

## Local Development & Verification

```bash
# Backend unit tests
cargo test --workspace --manifest-path backend/Cargo.toml

# Frontend lint & build
cd frontend && npm ci && npm run lint && npm run build

# Run backend
cargo run --locked --manifest-path backend/Cargo.toml --bin media-blob-kit
```

## License

Copyright (C) 2025-2026 Techno3gamma. This project is licensed under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0).
