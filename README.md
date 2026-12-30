# MediaBlobKit

[![Rust](https://img.shields.io/badge/rust-stable-brightgreen.svg)](https://www.rust-lang.org/)
[![Axum](https://img.shields.io/badge/axum-0.8-blue.svg)](https://github.com/tokio-rs/axum)
[![SeaORM](https://img.shields.io/badge/sea--orm-1.1-orange.svg)](https://www.sea-ql.org/SeaORM/)
[![React](https://img.shields.io/badge/react-19-blue.svg)](https://react.dev/)
[![TypeScript](https://img.shields.io/badge/typescript-6.0-blue.svg)](https://www.typescriptlang.org/)
[![Vite](https://img.shields.io/badge/vite-8.2-purple.svg)](https://vitejs.dev/)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)

**MediaBlobKit** is an async media storage and image processing service with a built-in React administration dashboard, powered by **Rust**, **Axum**, **SeaORM**, and **PostgreSQL**. It handles multi-tenant project isolation, S3-compatible object storage, background worker queues using `FOR UPDATE SKIP LOCKED`, and ships as one container image (`ghcr.io/techno3gamma/mediablobkit:latest`).

## Key Features

### Backend (`backend/`)
* **Multi-Tenant Project Isolation**: Files, quotas, and API keys are isolated per project with bucket key partitioning (`{project_slug}-{uuid}/...`).
* **Asynchronous Image Processing**: Automatic resizing, cropping, and format conversion to JPEG, WebP, AVIF, PNG, GIF, TIFF, BMP, ICO, EXR, HDR, TGA, QOI, PNM, and Farbfeld. GIF variants are still images, ICO output is limited to 256×256 pixels, AVIF input decoding is not enabled, and SVG uploads pass through as-is.
* **Per-Upload Variant Selection**: Request specific image variants during upload via `POST /api/upload/image?variants=thumbnail,card` or fall back to the project's default variant config.
* **Lock-Free Background Queue**: Distributed worker queue using PostgreSQL `FOR UPDATE SKIP LOCKED` guarantees safe horizontal scaling across multiple instances without duplicate job execution, with automatic retry backoff and scheduled cleanup.
* **Quality & Quota Controls**: Per-variant encoding quality (`quality: 1-100`), duplicate `content_hash` detection, storage and transformation quota tracking, and unlimited (`-1`) overrides.
* **Authentication & RBAC**:
  * **Password Hashing**: Argon2id.
  * **Tokens**: Short-lived JWT access tokens + SHA-256 hashed refresh tokens with rotation.
  * **API Keys**: Scoped project API keys (`x-api-key` or `Authorization: Bearer mbk_...`) for uploads, file management, and job listing.
  * **Roles**: `Su` (Superuser), `Admin`, and `User`.
* **Observability & OpenAPI Docs**: Structured `tracing` HTTP logs, `/health` database probe, and Swagger UI at `/swagger-ui/`.

### Dashboard (`frontend/`)
* **Built-In Serving**: Built into `/app/public` and served by Axum at `/dashboard/` (`/` redirects to `/dashboard/`), sending API requests to same-origin `/api`.
* **Project & Variant Management**: Create, edit, soft/hard delete, and restore projects; configure variant rules (`width`, `height`, `fit`, `format`, `quality`, `keep_original`); edit project quotas; and re-run variant generation (`POST /api/projects/{id}/sync-variants`).
* **API Keys**: Create, toggle, and delete scoped project API keys with one-time secret display on creation.
* **Media Gallery & Uploader**: Paginated media browser with image lightbox, batch deletion, presigned download links (`GET /api/files/{id}/content`), upload progress bar, and per-upload variant checkboxes.
* **Live Job Monitor**: Connects to the backend Server-Sent Events stream (`GET /api/admin/jobs/events`) to track `Pending`, `Processing`, `Completed`, and `Failed` jobs with retry support and polling fallback.
* **User Management & UI**: User CRUD for superusers (`POST` / `GET` / `PATCH` / `DELETE /api/users`), dark/light theme toggle, and responsive mobile drawer navigation.

## Architecture & How It Works

```text
                        +----------------------------+
                        |  Browser UI (/dashboard/)  |
                        |  or Client Application API |
                        +--------------+-------------+
                                       |
                   +-------------------v-------------------+
                   |   Axum Server (:3000)                 |
                   |   - /dashboard/* -> React Static UI   |
                   |   - /api/* & /*  -> REST + SSE API    |
                   |   - /swagger-ui/ -> OpenAPI 3.0 Docs  |
                   +-------------------+-------------------+
                                       |
                   +-------------------v-------------------+
                   |     Fast S3 Original Upload & DB      |
                   |  (Immediately returns file metadata)  |
                   +-------------------+-------------------+
                                       |
                          +------------v------------+
                          |   PostgreSQL Job Queue  |
                          | (FOR UPDATE SKIP LOCKED)|
                          +------------+------------+
                                       |
            +--------------------------v--------------------------+
            | Async Worker Pool (Semaphore Concurrency Controlled)|
            +--------------------------+--------------------------+
                                       |
       +-------------------------------+-------------------------------+
       |                                                               |
+------v-----------------------+                     +-----------------v---------------+
| Image Processing (Resizing,  |                     | Upload Generated Variants to S3 |
| Format Conversion & Quality) |                     | & Update DB `variants_json`     |
+------------------------------+                     +---------------------------------+
```

1. **Single Image Packaging**: Node builds `frontend/dist`, Cargo Chef + Rust compile the `media-blob-kit` release binary, and the `debian:bookworm-slim` runtime stage keeps only `/usr/local/bin/media-blob-kit` and `/app/public`.
2. **Upload Request**: Clients or the dashboard upload files (`/api/upload/file` or `/api/upload/image`) using `x-api-key` or a Bearer JWT.
3. **Immediate Storage**: For new uploads, the original file is written to AWS S3, MinIO, or Oracle Object Storage, a file record is saved in PostgreSQL, and a job is queued when image variants are needed.
4. **Worker Processing**: Background workers claim jobs via `FOR UPDATE SKIP LOCKED`, process image variants in parallel (`tokio::task::spawn_blocking`), upload variants to S3, and update `variants_json`.
5. **File Retrieval**: Clients query `GET /api/files` for metadata and variant URLs, or call `GET /api/files/{id}/content?variant=thumb` for a 307 redirect to an S3 presigned URL.

Both upload endpoints return HTTP 200 with `duplicate: true`, a `message`, and the existing ID and URLs when the file bytes match a stored hash in the same project. Renaming the file makes no difference. This skips storage writes, quota charges, and new processing jobs. Image uploads return the stored variants even if the request specifies different ones. Previously queued variants may still be processing. If `keep_original` is false, the original URL may point to a deleted object. Reuse does not restore it. New uploads return `duplicate: false` and omit `message`.

## Repository Layout

```text
MediaBlobKit/
├── frontend/                     React + TypeScript + Vite dashboard
├── backend/                      Rust + Axum + SeaORM API and worker
├── .github/workflows/publish.yml Multi-arch GHCR release workflow
├── Dockerfile                    Multi-stage Node, Cargo Chef, and Debian runtime
├── compose.yaml                  Pull and run the published image
├── .env.example                  Blank runtime configuration
├── LICENSE                       AGPL-3.0
└── README.md
```

## Run with Docker

Download [`compose.yaml`](compose.yaml) and [`.env.example`](.env.example), copy `.env.example` to `.env`, and configure PostgreSQL, your JWT secret, and an existing S3-compatible bucket.

- For a new installation, set both `SU_USERNAME` and `SU_PASSWORD` to create the first superuser on startup. Omit both when using an existing account.
- Supported `S3_PROVIDER` values are `aws`, `minio` (default), and `oracle`. Set `S3_ENDPOINT` for MinIO, Oracle, or custom S3-compatible storage.

```bash
docker compose pull
docker compose up -d
```

Open:
* **Dashboard**: [http://localhost:3000/dashboard/](http://localhost:3000/dashboard/) (`/` redirects here)
* **Swagger UI**: [http://localhost:3000/swagger-ui/](http://localhost:3000/swagger-ui/)
* **API**: `http://localhost:3000/api` (original unprefixed API routes also remain active)
* **Health Check**: `http://localhost:3000/health`

To build the image locally:

```bash
docker build -t media-blob-kit:local .
```

## Environment Variables

Create a `.env` file in the repository root from `.env.example`:

```env
# Server Binding
HOST=0.0.0.0
PORT=3000

# Database
DATABASE_URL=postgres://postgres:password@localhost:5432/mediablobkit

# Security
JWT_SECRET=super_secret_jwt_key_at_least_32_chars_long

# S3-compatible storage configuration
AWS_REGION=us-east-1
AWS_ACCESS_KEY_ID=your_access_key
AWS_SECRET_ACCESS_KEY=your_secret_key
S3_BUCKET_NAME=mediablobkit-bucket
S3_PROVIDER=aws                      # aws, minio (default), or oracle
# S3_ENDPOINT=https://storage.example.org

# Worker & Startup Configuration
# WORKER_CONCURRENCY=1               # Number of parallel jobs per worker instance (default: 1)
# AUTO_MIGRATE=true                  # Apply pending migrations on startup (default: true)
# ALLOWED_ORIGINS=https://client.example.org
# STATIC_DIR=public                  # Directory serving built dashboard assets

# Optional Auto-Superuser Creation on Startup
# SU_USERNAME=admin
# SU_PASSWORD=
```

For **Oracle Object Storage**, set `S3_PROVIDER=oracle`, `AWS_REGION` to the OCI region, `S3_ENDPOINT` to `https://<namespace>.compat.objectstorage.<region>.oraclecloud.com`, and the AWS key variables to an OCI Customer Secret Key pair. Create the bucket and grant the key's user access through OCI IAM. The app does not set bucket policies or object ACLs for this provider; direct object URLs require public bucket access, whereas `/api/files/{id}/content` issues signed URLs for private objects.

## Local Development

### Prerequisites

* **Rust** (latest stable)
* **PostgreSQL** (v14+)
* **Node.js** (v22.12+) & **npm**
* **S3 Storage** (AWS S3, MinIO, Oracle Object Storage, Cloudflare R2, or DigitalOcean Spaces)

### 1. Database & Superuser CLI

```bash
# Apply pending database migrations
cargo run --locked --manifest-path backend/Cargo.toml --bin media-blob-kit -- migrate

# Create an initial superuser interactively (optional if using SU_USERNAME/SU_PASSWORD)
cargo run --locked --manifest-path backend/Cargo.toml --bin media-blob-kit -- create-superuser --username admin

# Reset database (refresh migrations)
cargo run --locked --manifest-path backend/Cargo.toml --bin media-blob-kit -- reset
```

### 2. Run Backend & Frontend

With `.env` configured in the repository root:

```bash
# Terminal 1: Rust API & background worker on http://127.0.0.1:3000
cargo run --locked --manifest-path backend/Cargo.toml --bin media-blob-kit

# Terminal 2: React + Vite dashboard with /api proxy on http://127.0.0.1:5173/dashboard/
cd frontend && npm ci && npm run dev
```

### 3. Tests & Linting

```bash
# Backend unit tests
cargo test --locked --manifest-path backend/Cargo.toml

# Frontend lint & production build
cd frontend && npm run lint && npm run build
```

## API Overview

All API routes are mounted under `/api/*` as well as their original root paths (`/*`).

| Category | Endpoint | Method | Auth | Description |
| :--- | :--- | :--- | :--- | :--- |
| **General** | `/` | `GET` | Public | Redirects to `/dashboard/` |
| **Health** | `/health` | `GET` | Public | Database health JSON |
| **Docs** | `/swagger-ui/` | `GET` | Public | Interactive OpenAPI documentation |
| **Auth** | `/api/auth/login` | `POST` | Public | Authenticate user & issue tokens |
| **Auth** | `/api/auth/refresh` | `POST` | Public | Obtain new access token via refresh token |
| **Auth** | `/api/auth/logout` | `POST` | Public | Revoke refresh token |
| **Auth** | `/api/auth/me` | `GET` | Bearer JWT | Fetch current user profile |
| **Users** | `/api/users` | `POST` / `GET` | Bearer (`Su`) | Create or list users (paginated) |
| **Users** | `/api/users/{id}` | `PATCH` / `DELETE` | Bearer (`Su`) | Update role/password or delete user |
| **Projects** | `/api/projects` | `POST` / `GET` | Bearer JWT | Create or list user projects |
| **Projects** | `/api/projects/{id}` | `GET` / `PUT` / `DELETE` | Bearer JWT | Manage project settings & soft/hard delete |
| **Projects** | `/api/projects/{id}/restore` | `POST` | Bearer JWT | Restore a soft-deleted project |
| **Projects** | `/api/projects/{id}/sync-variants` | `POST` | Bearer JWT | Regenerate variants across project files |
| **Projects** | `/api/projects/{id}/delete-originals` | `POST` | Bearer JWT | Delete original source files after processing |
| **API Keys** | `/api/projects/{id}/keys` | `POST` / `GET` | Bearer JWT | Create or list project API keys |
| **API Keys** | `/api/projects/{id}/keys/{key_id}` | `PATCH` / `DELETE` | Bearer JWT | Update or delete a project API key |
| **Upload** | `/api/upload/file` | `POST` | API Key / JWT | Upload raw file to S3 |
| **Upload** | `/api/upload/image` | `POST` | API Key / JWT | Upload image with optional `?variants=thumb,card` |
| **Files** | `/api/files` | `GET` | API Key / JWT | List project files (paginated) |
| **Files** | `/api/files/{id}` | `GET` / `DELETE` | API Key / JWT | Get file details or delete file + S3 objects |
| **Files** | `/api/files/batch-delete` | `POST` | API Key / JWT | Batch delete multiple files |
| **Files** | `/api/files/{id}/content` | `GET` | API Key / JWT | Redirect to S3 presigned URL (`?variant=name`) |
| **Jobs** | `/api/jobs` | `GET` | API Key | List background image processing jobs |
| **Jobs** | `/api/admin/jobs` | `GET` | Bearer JWT | System-wide job monitoring |
| **Jobs** | `/api/admin/jobs/{id}/retry` | `POST` | Bearer JWT | Retry a failed job |
| **Jobs** | `/api/admin/jobs/events` | `GET` | Bearer JWT | Real-time SSE stream for job updates |

## Scaling & Publishing

| Hardware Spec | Minimum | Recommended |
| :--- | :--- | :--- |
| **CPU** | 1 vCPU | 2-4 vCPU (for heavy image processing) |
| **RAM** | 512 MB | 2 GB |
| **Disk** | 5 GB | 20 GB (for OS & temp storage) |

* **Parallel Worker Concurrency**: Adjust `WORKER_CONCURRENCY` in `.env` to match available CPU cores.
* **Horizontal Scaling**: Run multiple containers against the same PostgreSQL database and S3 bucket. PostgreSQL `FOR UPDATE SKIP LOCKED` prevents duplicate job execution across instances.
* **Publish to GHCR**: Push a stable version tag such as `v1.0.0` to trigger [`.github/workflows/publish.yml`](.github/workflows/publish.yml), building one multi-platform (`linux/amd64` + `linux/arm64`) image tagged with the version and `latest`.

## License

Copyright (C) 2025-2026 Techno3gamma. This project is licensed under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0).
