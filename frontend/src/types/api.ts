export type Role = 'su' | 'admin' | 'user'

export interface User {
  id: string
  username: string
  role: Role
  created_at: string
}

export interface VariantConfig {
  format?: string
  quality?: number
  width?: number
  height?: number
  max_width?: number
  max_height?: number
  fit?: string
}

export interface ApiKeyPermissions {
  read: boolean
  write: boolean
  delete: boolean
  create_variants: boolean
}

export interface ApiKeyVariantLimits {
  max_width: number
  max_height: number
  max_variants_per_image: number
  max_daily_transforms: number
  allowed_formats: string[]
}

export interface ProjectSettings {
  variants?: Record<string, VariantConfig>
  keep_original?: boolean
  max_upload_bytes?: number | null
  max_variant_width?: number | null
  max_variant_height?: number | null
  max_variants_per_image?: number | null
}

export interface StorageBucket {
  id: string
  owner_id?: string | null
  name: string
  provider: 'aws' | 'minio' | 'oracle' | 'compatible'
  endpoint?: string | null
  region: string
  bucket_name: string
  public_base_url?: string | null
  access_mode: 'private' | 'public'
  visibility: 'private' | 'shared'
  connection_status: string
  last_checked_at?: string | null
  last_error?: string | null
  is_legacy_default: boolean
  assigned_project_count: number
  can_manage: boolean
  created_at: string
  updated_at: string
}

export interface BucketGrant {
  id: string
  bucket_id: string
  user_id: string
  username: string
  created_at: string
}

export interface Project {
  id: string
  bucket_id?: string | null
  bucket_name?: string | null
  bucket_access_mode?: 'private' | 'public' | null
  name: string
  description?: string
  url_mode: 'direct' | 'managed'
  access_policy: 'public' | 'signed' | 'authenticated'
  policy_version: number
  settings: ProjectSettings
  storage_used_bytes?: number
  storage_reserved_bytes?: number
  storage_limit_bytes?: number
  transforms_used?: number
  transforms_limit?: number
  transforms_total?: number
  reconciliation_status?: string | null
  unresolved_objects_count?: number
  active_migration_id?: string | null
  created_at: string
  updated_at: string
}

export interface ReconciliationTask {
  id: string
  project_id: string
  status: string
  total_files: number
  scanned_files: number
  unresolved_count: number
  missing_count: number
  last_error?: string | null
  started_at?: string | null
  completed_at?: string | null
  updated_at: string
}

export interface UnresolvedObjectInfo {
  file_id: string
  filename: string
  kind: 'original' | 'variant'
  variant_name?: string | null
  object_key: string
  status: string
}

export interface ReconciliationStatusResponse {
  task: ReconciliationTask | null
  unresolved_objects: UnresolvedObjectInfo[]
}

export interface ProjectMigration {
  id: string
  project_id: string
  source_bucket_id: string
  destination_bucket_id: string
  status: string
  total_objects: number
  copied_objects: number
  verified_objects: number
  total_bytes: number
  copied_bytes: number
  retained_source_bytes: number
  source_cleaned_at?: string | null
  last_error?: string | null
  created_at: string
  updated_at: string
  completed_at?: string | null
}

export interface ApiKey {
  id: string
  project_id: string
  name: string
  permissions: ApiKeyPermissions
  variant_limits?: ApiKeyVariantLimits | null
  key?: string
  is_active: boolean
  expires_at?: string
  created_at: string
}

export interface FileVariantDetail {
  name: string
  status: string
  bytes?: number | null
  mime_type?: string | null
  width?: number | null
  height?: number | null
  source: string
  url?: string | null
  config?: VariantConfig | null
}

export interface FileStorageSummary {
  original_bytes: number
  variants_bytes: number
  total_bytes: number
}

export interface FileItem {
  id: string
  project_id: string
  filename: string
  mime_type: string
  size: number
  status: string
  original_exists: boolean
  original_status: string
  url: string | null
  variants: Record<string, string>
  variant_details?: FileVariantDetail[]
  storage?: FileStorageSummary
  created_at: string
}

export interface JobItem {
  id: string
  file_id: string
  status: 'pending' | 'processing' | 'completed' | 'failed'
  payload: Record<string, unknown>
  created_at: string
  updated_at: string
}

export interface PaginatedResponse<T> {
  data: T[]
  total_items: number
  total_pages: number
  current_page: number
  page_size: number
}

export interface LoginResponse {
  access_token: string
  refresh_token: string
  expires_in: number
}

export interface RefreshResponse {
  access_token: string
  refresh_token: string
}
