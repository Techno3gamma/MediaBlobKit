import React, { useState, useEffect, useCallback } from 'react'
import { api } from '@/api/client'
import type {
  Project,
  ApiKey,
  ApiKeyPermissions,
  ApiKeyVariantLimits,
  VariantConfig,
  PaginatedResponse,
  StorageBucket,
  ReconciliationStatusResponse,
  ProjectMigration,
} from '@/types/api'
import { formatDate, formatBytes } from '@/lib/utils'
import { useToast } from '@/context/ToastContext'
import { Card, CardHeader, CardTitle, CardDescription, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Badge } from '@/components/ui/badge'
import { Switch } from '@/components/ui/switch'
import { Skeleton } from '@/components/ui/skeleton'
import { Separator } from '@/components/ui/separator'
import { Tabs, TabsList, TabsTrigger, TabsContent } from '@/components/ui/tabs'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
  SheetFooter,
} from '@/components/ui/sheet'
import { ConfirmAlertDialog } from '@/components/ConfirmAlertDialog'
import { Pagination } from '@/components/ui/pagination'
import { ActionTooltip } from '@/components/ui/tooltip'
import { BucketFormSheet } from '@/components/BucketFormSheet'
import {
  RiAddLine,
  RiKey2Fill,
  RiSettings3Fill,
  RiDeleteBin6Line,
  RiFileCopyLine,
  RiCheckLine,
  RiRefreshLine,
  RiCheckboxFill,
  RiCheckboxBlankLine,
  RiFolder3Line,
  RiAlertFill,
  RiCloseLine,
  RiArrowDownSLine,
  RiDatabase2Fill,
  RiPencilLine,
} from '@remixicon/react'

const VARIANT_PRESETS: { label: string; name: string; config: VariantConfig }[] = [
  { label: 'Thumbnail (150×150)', name: 'thumbnail', config: { width: 150, height: 150, fit: 'cover', format: 'webp', quality: 80 } },
  { label: 'Card (600×400)', name: 'card', config: { width: 600, height: 400, fit: 'cover', format: 'webp', quality: 85 } },
  { label: 'Banner (1200×630)', name: 'banner', config: { width: 1200, height: 630, fit: 'cover', format: 'webp', quality: 85 } },
  { label: 'HD (1920×1080)', name: 'hd', config: { width: 1920, height: 1080, fit: 'contain', format: 'webp', quality: 90 } },
  { label: '4K (3840×2160)', name: '4k', config: { width: 3840, height: 2160, fit: 'contain', format: 'webp', quality: 90 } },
  { label: 'Avatar (80×80)', name: 'avatar', config: { width: 80, height: 80, fit: 'cover', format: 'webp', quality: 85 } },
  { label: 'Icon (32×32)', name: 'icon', config: { width: 32, height: 32, fit: 'cover', format: 'png', quality: 100 } },
  { label: 'Mobile (480×auto)', name: 'mobile', config: { width: 480, fit: 'contain', format: 'webp', quality: 80 } },
  { label: 'Tablet (768×auto)', name: 'tablet', config: { width: 768, fit: 'contain', format: 'webp', quality: 85 } },
  { label: 'Social OG (1200×628)', name: 'og', config: { width: 1200, height: 628, fit: 'cover', format: 'jpg', quality: 85 } },
]

const FORMAT_OPTIONS = ['webp', 'jpg', 'png', 'avif', 'gif', 'tiff', 'bmp', 'ico', 'exr', 'hdr', 'tga', 'qoi', 'pnm', 'ff', 'original']
const KEY_LIMIT_FORMATS = ['webp', 'jpg', 'png', 'avif', 'gif', 'original']
const FIT_OPTIONS = ['cover', 'contain', 'fill', 'inside']

type PermChoice = boolean | null
type StorageUnit = 'KB' | 'MB' | 'GB' | 'unlimited'
const STORAGE_UNIT_BYTES: Record<'KB' | 'MB' | 'GB', number> = {
  KB: 1024,
  MB: 1024 * 1024,
  GB: 1024 * 1024 * 1024,
}

function bytesToUnitValue(bytes: number): { value: string; unit: StorageUnit } {
  if (bytes === -1) return { value: '', unit: 'unlimited' }
  if (bytes >= STORAGE_UNIT_BYTES.GB && bytes % STORAGE_UNIT_BYTES.GB === 0) {
    return { value: String(bytes / STORAGE_UNIT_BYTES.GB), unit: 'GB' }
  }
  if (bytes >= STORAGE_UNIT_BYTES.MB && bytes % STORAGE_UNIT_BYTES.MB === 0) {
    return { value: String(bytes / STORAGE_UNIT_BYTES.MB), unit: 'MB' }
  }
  if (bytes >= STORAGE_UNIT_BYTES.GB) {
    return { value: String(Number((bytes / STORAGE_UNIT_BYTES.GB).toFixed(2))), unit: 'GB' }
  }
  if (bytes >= STORAGE_UNIT_BYTES.MB) {
    return { value: String(Number((bytes / STORAGE_UNIT_BYTES.MB).toFixed(2))), unit: 'MB' }
  }
  return { value: String(Number((bytes / STORAGE_UNIT_BYTES.KB).toFixed(2))), unit: 'KB' }
}

interface PermDraft {
  read: PermChoice
  write: PermChoice
  delete: PermChoice
  create_variants: PermChoice
}

const EMPTY_PERM_DRAFT: PermDraft = {
  read: null,
  write: null,
  delete: null,
  create_variants: null,
}

const PERMISSION_ROWS: { key: keyof PermDraft; label: string; hint: string }[] = [
  { key: 'read', label: 'Read', hint: 'List files, read metadata/content, issue signed URLs, view jobs' },
  { key: 'write', label: 'Write', hint: 'Upload files or images with project presets' },
  { key: 'delete', label: 'Delete', hint: 'Delete single files or batch-delete files' },
  { key: 'create_variants', label: 'Create variants', hint: 'Generate dynamic custom variants on existing or new images' },
]

interface VariantEditorCardProps {
  name: string
  config: VariantConfig
  onUpdate: (name: string, config: VariantConfig) => void
  onRename: (oldName: string, newName: string) => void
  onRemove: (name: string) => void
}

const VariantEditorCard: React.FC<VariantEditorCardProps> = ({ name, config, onUpdate, onRename, onRemove }) => {
  const [editingName, setEditingName] = useState(false)
  const [tempName, setTempName] = useState(name)

  const handleNameSubmit = () => {
    const trimmed = tempName.trim().toLowerCase().replace(/[^a-z0-9_-]/g, '-')
    if (trimmed && trimmed !== name) {
      onRename(name, trimmed)
    }
    setEditingName(false)
  }

  return (
    <div className="p-3 rounded-md border border-border bg-card space-y-3 group">
      <div className="flex items-center justify-between gap-2">
        {editingName ? (
          <Input
            type="text"
            value={tempName}
            onChange={(e) => setTempName(e.target.value)}
            onBlur={handleNameSubmit}
            onKeyDown={(e) => { if (e.key === 'Enter') handleNameSubmit() }}
            className="h-7 text-xs font-mono w-40"
            autoFocus
          />
        ) : (
          <button
            type="button"
            onClick={() => { setTempName(name); setEditingName(true) }}
            className="font-mono font-medium text-xs text-foreground px-2 py-0.5 rounded bg-muted border border-border hover:border-foreground/30 transition-colors cursor-text"
            title="Click to rename"
          >
            {name}
          </button>
        )}
        <ActionTooltip label="Remove variant" side="top">
          <button
            type="button"
            onClick={() => onRemove(name)}
            className="h-6 w-6 rounded flex items-center justify-center text-muted-foreground hover:text-destructive hover:bg-destructive/10 transition-colors opacity-70 group-hover:opacity-100"
            aria-label={`Remove variant ${name}`}
          >
            <RiCloseLine className="h-3.5 w-3.5" />
          </button>
        </ActionTooltip>
      </div>

      <div className="grid grid-cols-2 gap-2">
        <div className="space-y-1">
          <label className="text-xs font-medium text-muted-foreground">Width</label>
          <Input
            type="number"
            placeholder="auto"
            value={config.width ?? ''}
            onChange={(e) => onUpdate(name, { ...config, width: e.target.value ? Number(e.target.value) : undefined })}
            className="h-7 text-xs font-mono tabular-nums"
            min={1}
            max={10000}
          />
        </div>
        <div className="space-y-1">
          <label className="text-xs font-medium text-muted-foreground">Height</label>
          <Input
            type="number"
            placeholder="auto"
            value={config.height ?? ''}
            onChange={(e) => onUpdate(name, { ...config, height: e.target.value ? Number(e.target.value) : undefined })}
            className="h-7 text-xs font-mono tabular-nums"
            min={1}
            max={10000}
          />
        </div>
      </div>

      <div className="grid grid-cols-2 gap-2">
        <div className="space-y-1">
          <label className="text-xs font-medium text-muted-foreground">Format</label>
          <div className="relative">
            <select
              value={config.format === 'jpeg' ? 'jpg' : (config.format ?? 'original')}
              onChange={(e) => onUpdate(name, { ...config, format: e.target.value })}
              className="w-full h-7 text-xs font-mono appearance-none bg-background border border-input rounded-md px-2 pr-6 focus:outline-none focus:ring-1 focus:ring-ring text-foreground cursor-pointer"
            >
              {FORMAT_OPTIONS.map((f) => (
                <option key={f} value={f}>{f.toUpperCase()}</option>
              ))}
            </select>
            <RiArrowDownSLine className="absolute right-1.5 top-1/2 -translate-y-1/2 h-3 w-3 text-muted-foreground pointer-events-none" />
          </div>
        </div>
        <div className="space-y-1">
          <label className="text-xs font-medium text-muted-foreground">Fit mode</label>
          <div className="relative">
            <select
              value={config.fit ?? 'contain'}
              onChange={(e) => onUpdate(name, { ...config, fit: e.target.value })}
              className="w-full h-7 text-xs font-mono appearance-none bg-background border border-input rounded-md px-2 pr-6 focus:outline-none focus:ring-1 focus:ring-ring text-foreground cursor-pointer"
            >
              {FIT_OPTIONS.map((f) => (
                <option key={f} value={f}>{f}</option>
              ))}
            </select>
            <RiArrowDownSLine className="absolute right-1.5 top-1/2 -translate-y-1/2 h-3 w-3 text-muted-foreground pointer-events-none" />
          </div>
        </div>
      </div>

      {config.format === 'gif' && <p className="text-xs text-muted-foreground">GIF variants are still images; animation is not preserved.</p>}
      {config.format === 'ico' && <p className="text-xs text-muted-foreground">ICO images must be at most 256 × 256 px.</p>}

      <div className="space-y-1">
        <div className="flex items-center justify-between">
          <label className="text-xs font-medium text-muted-foreground">JPEG quality</label>
          <span className="text-xs font-mono text-foreground font-medium tabular-nums">{config.quality ?? 80}%</span>
        </div>
        <input
          type="range"
          min={10}
          max={100}
          step={5}
          value={config.quality ?? 80}
          onChange={(e) => onUpdate(name, { ...config, quality: Number(e.target.value) })}
          className="w-full h-1.5 bg-secondary rounded-full appearance-none cursor-pointer accent-foreground"
        />
        <div className="flex justify-between text-xs text-muted-foreground font-mono">
          <span>10</span>
          <span>50</span>
          <span>100</span>
        </div>
      </div>
    </div>
  )
}

interface KeyPermissionsFormProps {
  perms: PermDraft
  onChangePerms: (next: PermDraft) => void
  maxWidth: string
  setMaxWidth: (v: string) => void
  maxHeight: string
  setMaxHeight: (v: string) => void
  maxVariantsPerImage: string
  setMaxVariantsPerImage: (v: string) => void
  maxDailyTransforms: string
  setMaxDailyTransforms: (v: string) => void
  allowedFormats: string[]
  setAllowedFormats: (v: string[]) => void
}

const KeyPermissionsForm: React.FC<KeyPermissionsFormProps> = ({
  perms,
  onChangePerms,
  maxWidth,
  setMaxWidth,
  maxHeight,
  setMaxHeight,
  maxVariantsPerImage,
  setMaxVariantsPerImage,
  maxDailyTransforms,
  setMaxDailyTransforms,
  allowedFormats,
  setAllowedFormats,
}) => {
  const toggleFormat = (fmt: string) => {
    if (allowedFormats.includes(fmt)) {
      setAllowedFormats(allowedFormats.filter((f) => f !== fmt))
    } else {
      setAllowedFormats([...allowedFormats, fmt])
    }
  }

  return (
    <div className="space-y-4">
      <div className="divide-y divide-border border-y border-border">
        <div className="flex items-center justify-between text-xs font-medium text-muted-foreground py-2">
          <span>Permission</span>
          <div className="flex items-center gap-6 pr-1">
            <span>Allow</span>
            <span>Deny</span>
          </div>
        </div>
        {PERMISSION_ROWS.map((row) => {
          const val = perms[row.key]
          return (
            <div key={row.key} className="flex items-center justify-between gap-2 py-2.5">
              <div className="min-w-0">
                <p className="text-xs font-medium text-foreground">{row.label}</p>
                <p className="text-xs text-muted-foreground">{row.hint}</p>
              </div>
              <div className="flex items-center gap-8 shrink-0 pr-1">
                <label className="flex items-center gap-1 cursor-pointer" title={`Allow ${row.label}`}>
                  <input
                    type="checkbox"
                    aria-label={`${row.label} Allow`}
                    checked={val === true}
                    onChange={() => onChangePerms({ ...perms, [row.key]: true })}
                    className="h-4 w-4 accent-emerald-600 cursor-pointer"
                  />
                </label>
                <label className="flex items-center gap-1 cursor-pointer" title={`Deny ${row.label}`}>
                  <input
                    type="checkbox"
                    aria-label={`${row.label} Deny`}
                    checked={val === false}
                    onChange={() => onChangePerms({ ...perms, [row.key]: false })}
                    className="h-4 w-4 accent-destructive cursor-pointer"
                  />
                </label>
              </div>
            </div>
          )
        })}
      </div>

      {perms.create_variants === true && (
        <div className="pt-2 space-y-3 border-b border-border pb-4">
          <p className="text-xs font-medium text-foreground">
            Dynamic variant limits (required)
          </p>
          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1">
              <label className="text-xs font-medium text-muted-foreground">Max width (px)</label>
              <Input
                type="number"
                min={1}
                max={10000}
                value={maxWidth}
                onChange={(e) => setMaxWidth(e.target.value)}
                required
                className="h-8 text-xs font-mono"
              />
            </div>
            <div className="space-y-1">
              <label className="text-xs font-medium text-muted-foreground">Max height (px)</label>
              <Input
                type="number"
                min={1}
                max={10000}
                value={maxHeight}
                onChange={(e) => setMaxHeight(e.target.value)}
                required
                className="h-8 text-xs font-mono"
              />
            </div>
            <div className="space-y-1">
              <label className="text-xs font-medium text-muted-foreground">Custom variants / image</label>
              <Input
                type="number"
                min={1}
                value={maxVariantsPerImage}
                onChange={(e) => setMaxVariantsPerImage(e.target.value)}
                required
                className="h-8 text-xs font-mono"
              />
            </div>
            <div className="space-y-1">
              <label className="text-xs font-medium text-muted-foreground">Daily transforms</label>
              <Input
                type="number"
                min={1}
                value={maxDailyTransforms}
                onChange={(e) => setMaxDailyTransforms(e.target.value)}
                required
                className="h-8 text-xs font-mono"
              />
            </div>
          </div>

          <div className="space-y-1.5">
            <label className="text-xs font-medium text-muted-foreground block">
              Allowed formats (select at least one)
            </label>
            <div className="flex flex-wrap gap-2">
              {KEY_LIMIT_FORMATS.map((fmt) => (
                <label
                  key={fmt}
                  className="flex items-center gap-1.5 text-xs font-mono px-2.5 py-1 rounded border border-border bg-background cursor-pointer"
                >
                  <input
                    type="checkbox"
                    checked={allowedFormats.includes(fmt)}
                    onChange={() => toggleFormat(fmt)}
                    className="accent-foreground"
                  />
                  <span>{fmt}</span>
                </label>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  )
}

function isPermDraftComplete(p: PermDraft): p is ApiKeyPermissions {
  return p.read !== null && p.write !== null && p.delete !== null && p.create_variants !== null
}

function buildLimitsIfAllowed(
  createVariants: boolean,
  maxWidth: string,
  maxHeight: string,
  maxVariantsPerImage: string,
  maxDailyTransforms: string,
  allowedFormats: string[]
): { valid: boolean; limits?: ApiKeyVariantLimits } {
  if (!createVariants) return { valid: true }
  const mw = Number(maxWidth)
  const mh = Number(maxHeight)
  const mv = Number(maxVariantsPerImage)
  const md = Number(maxDailyTransforms)
  if (!Number.isInteger(mw) || mw <= 0 || !Number.isInteger(mh) || mh <= 0 || !Number.isInteger(mv) || mv <= 0 || !Number.isInteger(md) || md <= 0) {
    return { valid: false }
  }
  if (allowedFormats.length === 0) return { valid: false }
  return {
    valid: true,
    limits: {
      max_width: mw,
      max_height: mh,
      max_variants_per_image: mv,
      max_daily_transforms: md,
      allowed_formats: allowedFormats,
    },
  }
}

export const Projects: React.FC = () => {
  const { toast } = useToast()
  const [projects, setProjects] = useState<Project[]>([])
  const [buckets, setBuckets] = useState<StorageBucket[]>([])
  const [loading, setLoading] = useState(true)
  const [loadFailed, setLoadFailed] = useState(false)

  // Pagination
  const [page, setPage] = useState(1)
  const [pageSize, setPageSize] = useState(10)
  const [totalItems, setTotalItems] = useState(0)
  const [totalPages, setTotalPages] = useState(1)

  // Create Project Sheet
  const [isCreateOpen, setIsCreateOpen] = useState(false)
  const [newProjectName, setNewProjectName] = useState('')
  const [newProjectDesc, setNewProjectDesc] = useState('')
  const [newBucketId, setNewBucketId] = useState('')
  const [newUrlMode, setNewUrlMode] = useState<'direct' | 'managed'>('managed')
  const [newAccessPolicy, setNewAccessPolicy] = useState<'public' | 'signed' | 'authenticated'>('signed')
  const [creatingProject, setCreatingProject] = useState(false)
  const [isQuickAddBucketOpen, setIsQuickAddBucketOpen] = useState(false)

  // API Keys Sheet
  const [selectedProject, setSelectedProject] = useState<Project | null>(null)
  const [apiKeys, setApiKeys] = useState<ApiKey[]>([])
  const [isKeySheetOpen, setIsKeySheetOpen] = useState(false)
  const [newKeyName, setNewKeyName] = useState('')
  const [createPerms, setCreatePerms] = useState<PermDraft>(EMPTY_PERM_DRAFT)
  const [createMaxWidth, setCreateMaxWidth] = useState('2000')
  const [createMaxHeight, setCreateMaxHeight] = useState('2000')
  const [createMaxPerImg, setCreateMaxPerImg] = useState('10')
  const [createMaxDaily, setCreateMaxDaily] = useState('500')
  const [createFormats, setCreateFormats] = useState<string[]>(['webp', 'jpg', 'png'])
  const [createdKeySecret, setCreatedKeySecret] = useState('')
  const [copiedKey, setCopiedKey] = useState(false)
  const [creatingKey, setCreatingKey] = useState(false)

  // Edit Key inside Keys Sheet
  const [editingKey, setEditingKey] = useState<ApiKey | null>(null)
  const [editKeyActive, setEditKeyActive] = useState(true)
  const [editPerms, setEditPerms] = useState<PermDraft>(EMPTY_PERM_DRAFT)
  const [editMaxWidth, setEditMaxWidth] = useState('2000')
  const [editMaxHeight, setEditMaxHeight] = useState('2000')
  const [editMaxPerImg, setEditMaxPerImg] = useState('10')
  const [editMaxDaily, setEditMaxDaily] = useState('500')
  const [editFormats, setEditFormats] = useState<string[]>(['webp', 'jpg', 'png'])
  const [savingKey, setSavingKey] = useState(false)

  const [keyToDelete, setKeyToDelete] = useState<ApiKey | null>(null)
  const [deletingKey, setDeletingKey] = useState(false)

  // Project Settings Sheet
  const [isSettingsOpen, setIsSettingsOpen] = useState(false)
  const [settingsTab, setSettingsTab] = useState<'general' | 'storage' | 'migrate'>('general')
  const [editVariants, setEditVariants] = useState<Record<string, VariantConfig>>({})
  const [editKeepOriginal, setEditKeepOriginal] = useState(true)
  const [editUrlMode, setEditUrlMode] = useState<'direct' | 'managed'>('managed')
  const [editAccessPolicy, setEditAccessPolicy] = useState<'public' | 'signed' | 'authenticated'>('public')
  const [editTransformsLimit, setEditTransformsLimit] = useState<number | null>(null)
  const [editStorageLimit, setEditStorageLimit] = useState<number | null>(null)
  const [storageLimitInput, setStorageLimitInput] = useState('5')
  const [storageLimitUnit, setStorageLimitUnit] = useState<StorageUnit>('GB')
  const [savingSettings, setSavingSettings] = useState(false)
  const [showPresetsDropdown, setShowPresetsDropdown] = useState(false)
  const [customVariantName, setCustomVariantName] = useState('')

  // Reconciliation & Migration state
  const [reconStatus, setReconStatus] = useState<ReconciliationStatusResponse | null>(null)
  const [recalculating, setRecalculating] = useState(false)
  const [migrations, setMigrations] = useState<ProjectMigration[]>([])
  const [destBucketId, setDestBucketId] = useState('')
  const [startingMigration, setStartingMigration] = useState(false)

  // Delete Originals & Project Delete
  const [isDeletingOriginals, setIsDeletingOriginals] = useState(false)
  const [showDeleteOriginalsConfirm, setShowDeleteOriginalsConfirm] = useState(false)
  const [projectToDelete, setProjectToDelete] = useState<Project | null>(null)
  const [isSoftDelete, setIsSoftDelete] = useState(true)
  const [deletingProject, setDeletingProject] = useState(false)

  const fetchBuckets = useCallback(async () => {
    try {
      const res = await api.get<StorageBucket[]>('/buckets')
      setBuckets(res.data)
      return res.data
    } catch {
      return []
    }
  }, [])

  const fetchProjects = useCallback(async () => {
    setLoading(true)
    setLoadFailed(false)
    try {
      const res = await api.get<PaginatedResponse<Project>>(`/projects?page=${page}&limit=${pageSize}`)
      if (page > Math.max(1, res.data.total_pages)) {
        setPage(Math.max(1, res.data.total_pages))
        return
      }
      setProjects(res.data.data)
      setTotalItems(res.data.total_items)
      setTotalPages(res.data.total_pages)
    } catch (e) {
      console.error(e)
      setLoadFailed(true)
    } finally {
      setLoading(false)
    }
  }, [page, pageSize])

  useEffect(() => {
    fetchProjects()
    fetchBuckets()
  }, [fetchProjects, fetchBuckets])

  const selectedCreateBucket = buckets.find((b) => b.id === newBucketId)

  const handleSelectCreateBucket = (bid: string) => {
    setNewBucketId(bid)
    const b = buckets.find((x) => x.id === bid)
    if (b?.access_mode === 'private') {
      setNewUrlMode('managed')
      setNewAccessPolicy('signed')
    }
  }

  const handleCreateProject = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!newProjectName.trim() || !newBucketId) return

    setCreatingProject(true)
    try {
      await api.post('/projects', {
        name: newProjectName.trim(),
        description: newProjectDesc.trim() || undefined,
        bucket_id: newBucketId,
        url_mode: newUrlMode,
        access_policy: newAccessPolicy,
        settings: {
          keep_original: true,
          variants: {
            thumbnail: { width: 150, height: 150, fit: 'cover', format: 'webp', quality: 80 },
            card: { width: 600, fit: 'contain', format: 'jpg', quality: 85 },
          },
        },
      })
      toast({
        title: 'Project Created',
        description: `Project "${newProjectName}" is ready.`,
        variant: 'success',
      })
      setIsCreateOpen(false)
      setNewProjectName('')
      setNewProjectDesc('')
      setNewBucketId('')
      fetchProjects()
    } catch (err: unknown) {
      let msg = 'Unable to create project.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Creation Failed', description: msg, variant: 'destructive' })
    } finally {
      setCreatingProject(false)
    }
  }

  const loadProjectKeys = async (projectId: string) => {
    try {
      const res = await api.get<PaginatedResponse<ApiKey>>(`/projects/${projectId}/keys`)
      setApiKeys(res.data.data)
    } catch (e) {
      console.error('Failed to load project keys', e)
    }
  }

  const handleOpenKeys = (project: Project) => {
    setSelectedProject(project)
    setIsKeySheetOpen(true)
    setCreatedKeySecret('')
    setCopiedKey(false)
    setNewKeyName('')
    setCreatePerms(EMPTY_PERM_DRAFT)
    setCreateMaxWidth('2000')
    setCreateMaxHeight('2000')
    setCreateMaxPerImg('10')
    setCreateMaxDaily('500')
    setCreateFormats(['webp', 'jpg', 'png'])
    loadProjectKeys(project.id)
  }

  const createLimitsCheck = buildLimitsIfAllowed(
    createPerms.create_variants === true,
    createMaxWidth,
    createMaxHeight,
    createMaxPerImg,
    createMaxDaily,
    createFormats
  )

  const canSubmitCreateKey =
    !!newKeyName.trim() && isPermDraftComplete(createPerms) && createLimitsCheck.valid

  const handleCreateKey = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!selectedProject || !canSubmitCreateKey || !isPermDraftComplete(createPerms)) return

    setCreatingKey(true)
    try {
      const payload: Record<string, unknown> = {
        name: newKeyName.trim(),
        permissions: {
          read: Boolean(createPerms.read),
          write: Boolean(createPerms.write),
          delete: Boolean(createPerms.delete),
          create_variants: Boolean(createPerms.create_variants),
        },
      }
      if (createPerms.create_variants && createLimitsCheck.limits) {
        payload.variant_limits = createLimitsCheck.limits
      }

      const res = await api.post<ApiKey>(`/projects/${selectedProject.id}/keys`, payload)
      if (res.data.key) setCreatedKeySecret(res.data.key)

      toast({
        title: 'API Key Created',
        description: `Scoped key "${res.data.name}" generated. Copy it now.`,
        variant: 'success',
      })
      setNewKeyName('')
      setCreatePerms(EMPTY_PERM_DRAFT)
      await loadProjectKeys(selectedProject.id)
    } catch (err: unknown) {
      let msg = 'Failed to create scoped API key.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Key Generation Failed', description: msg, variant: 'destructive' })
    } finally {
      setCreatingKey(false)
    }
  }

  const handleOpenEditKey = (k: ApiKey) => {
    setEditingKey(k)
    setEditKeyActive(k.is_active)
    setEditPerms({
      read: k.permissions.read,
      write: k.permissions.write,
      delete: k.permissions.delete,
      create_variants: k.permissions.create_variants,
    })
    setEditMaxWidth(String(k.variant_limits?.max_width ?? 2000))
    setEditMaxHeight(String(k.variant_limits?.max_height ?? 2000))
    setEditMaxPerImg(String(k.variant_limits?.max_variants_per_image ?? 10))
    setEditMaxDaily(String(k.variant_limits?.max_daily_transforms ?? 500))
    setEditFormats(k.variant_limits?.allowed_formats ?? ['webp', 'jpg', 'png'])
  }

  const editLimitsCheck = buildLimitsIfAllowed(
    editPerms.create_variants === true,
    editMaxWidth,
    editMaxHeight,
    editMaxPerImg,
    editMaxDaily,
    editFormats
  )

  const handleSaveEditKey = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!selectedProject || !editingKey || !isPermDraftComplete(editPerms) || !editLimitsCheck.valid) return

    setSavingKey(true)
    try {
      const payload: Record<string, unknown> = {
        is_active: editKeyActive,
        permissions: {
          read: Boolean(editPerms.read),
          write: Boolean(editPerms.write),
          delete: Boolean(editPerms.delete),
          create_variants: Boolean(editPerms.create_variants),
        },
      }
      if (editPerms.create_variants && editLimitsCheck.limits) {
        payload.variant_limits = editLimitsCheck.limits
      }
      await api.patch(`/projects/${selectedProject.id}/keys/${editingKey.id}`, payload)
      toast({
        title: 'API Key Updated',
        description: `Updated permissions for "${editingKey.name}".`,
        variant: 'success',
      })
      setEditingKey(null)
      await loadProjectKeys(selectedProject.id)
    } catch (err: unknown) {
      let msg = 'Failed to update API key.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Update Failed', description: msg, variant: 'destructive' })
    } finally {
      setSavingKey(false)
    }
  }

  const handleConfirmDeleteKey = async () => {
    if (!selectedProject || !keyToDelete) return
    setDeletingKey(true)
    try {
      await api.delete(`/projects/${selectedProject.id}/keys/${keyToDelete.id}`)
      toast({
        title: 'API Key Revoked',
        description: `Key "${keyToDelete.name}" has been permanently deleted.`,
        variant: 'success',
      })
      setKeyToDelete(null)
      await loadProjectKeys(selectedProject.id)
    } catch {
      toast({ title: 'Deletion Failed', description: 'Unable to delete API key.', variant: 'destructive' })
    } finally {
      setDeletingKey(false)
    }
  }

  const handleCopyNewSecret = () => {
    if (!createdKeySecret) return
    navigator.clipboard.writeText(createdKeySecret)
    setCopiedKey(true)
    toast({ title: 'API Key Copied', description: 'Secret key copied to clipboard.', variant: 'success' })
    setTimeout(() => setCopiedKey(false), 3000)
  }

  const loadReconAndMigrations = async (projectId: string) => {
    try {
      const [rRes, mRes] = await Promise.all([
        api.get<ReconciliationStatusResponse>(`/projects/${projectId}/reconciliation`),
        api.get<ProjectMigration[]>(`/projects/${projectId}/migrations`),
      ])
      setReconStatus(rRes.data)
      setMigrations(mRes.data)
    } catch (e) {
      console.error(e)
    }
  }

  const handleOpenSettings = (project: Project, tab: 'general' | 'storage' | 'migrate' = 'general') => {
    setSelectedProject(project)
    setSettingsTab(tab)
    setEditVariants({ ...(project.settings.variants || {}) })
    setEditKeepOriginal(project.settings.keep_original !== false)
    setEditUrlMode(project.url_mode || 'direct')
    setEditAccessPolicy(project.url_mode === 'direct' ? 'public' : (project.access_policy || 'public'))
    setEditTransformsLimit(project.transforms_limit !== undefined ? project.transforms_limit : 10000)
    const initialStorageBytes = project.storage_limit_bytes !== undefined ? project.storage_limit_bytes : 5368709120
    setEditStorageLimit(initialStorageBytes)
    const converted = bytesToUnitValue(initialStorageBytes)
    setStorageLimitInput(converted.value)
    setStorageLimitUnit(converted.unit)
    setDestBucketId('')
    setIsSettingsOpen(true)
    setShowPresetsDropdown(false)
    setCustomVariantName('')
    loadReconAndMigrations(project.id)
  }

  const handleUpdateVariant = (name: string, config: VariantConfig) => {
    setEditVariants((prev) => ({ ...prev, [name]: config }))
  }

  const handleRenameVariant = (oldName: string, newName: string) => {
    if (oldName === newName || !newName.trim()) return
    setEditVariants((prev) => {
      if (prev[newName]) return prev
      const updated = { ...prev }
      const config = updated[oldName]
      delete updated[oldName]
      updated[newName] = config
      return updated
    })
  }

  const handleRemoveVariant = (name: string) => {
    setEditVariants((prev) => {
      const updated = { ...prev }
      delete updated[name]
      return updated
    })
  }

  const handleAddPreset = (preset: typeof VARIANT_PRESETS[number]) => {
    let name = preset.name
    let counter = 1
    while (editVariants[name]) {
      name = `${preset.name}-${counter}`
      counter++
    }
    setEditVariants((prev) => ({ ...prev, [name]: { ...preset.config } }))
    setShowPresetsDropdown(false)
  }

  const handleAddCustomVariant = () => {
    const name = customVariantName.trim().toLowerCase().replace(/[^a-z0-9_-]/g, '-')
    if (!name || editVariants[name]) return
    setEditVariants((prev) => ({
      ...prev,
      [name]: { format: 'webp', quality: 80, fit: 'contain' },
    }))
    setCustomVariantName('')
  }

  const handleSaveSettings = async () => {
    if (!selectedProject) return
    setSavingSettings(true)
    try {
      await api.put(`/projects/${selectedProject.id}`, {
        url_mode: editUrlMode,
        access_policy: editAccessPolicy,
        settings: {
          variants: editVariants,
          keep_original: editKeepOriginal,
        },
        storage_limit_bytes: editStorageLimit,
        transforms_limit: editTransformsLimit,
      })
      toast({
        title: 'Settings Updated',
        description: `Updated settings for "${selectedProject.name}".`,
        variant: 'success',
      })
      setIsSettingsOpen(false)
      fetchProjects()
    } catch (err: unknown) {
      let msg = 'Failed to update project settings.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Save Failed', description: msg, variant: 'destructive' })
    } finally {
      setSavingSettings(false)
    }
  }

  const handleRecalculateStorage = async () => {
    if (!selectedProject) return
    setRecalculating(true)
    try {
      await api.post(`/projects/${selectedProject.id}/recalculate-storage`)
      toast({
        title: 'Recalculation Queued',
        description: 'Verifying stored objects against S3 and recomputing project totals.',
        variant: 'success',
      })
      await loadReconAndMigrations(selectedProject.id)
      fetchProjects()
    } catch {
      toast({ title: 'Failed', description: 'Could not start storage recalculation.', variant: 'destructive' })
    } finally {
      setRecalculating(false)
    }
  }

  const handleStartMigration = async () => {
    if (!selectedProject || !destBucketId) return
    setStartingMigration(true)
    try {
      await api.post(`/projects/${selectedProject.id}/migrations`, {
        destination_bucket_id: destBucketId,
      })
      toast({
        title: 'Storage Migration Started',
        description: 'Project writes are paused while objects are copied and verified.',
        variant: 'success',
      })
      await loadReconAndMigrations(selectedProject.id)
      fetchProjects()
    } catch (err: unknown) {
      let msg = 'Failed to start migration.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Migration Blocked', description: msg, variant: 'destructive' })
    } finally {
      setStartingMigration(false)
    }
  }

  const handleResumeMigration = async (migId: string) => {
    if (!selectedProject) return
    try {
      await api.post(`/projects/${selectedProject.id}/migrations/${migId}/resume`)
      toast({ title: 'Migration Resumed', description: 'Continuing verification and copy.', variant: 'success' })
      await loadReconAndMigrations(selectedProject.id)
      fetchProjects()
    } catch {
      toast({ title: 'Resume Failed', description: 'Could not resume migration.', variant: 'destructive' })
    }
  }

  const handleCleanupSource = async (migId: string) => {
    if (!selectedProject) return
    try {
      await api.post(`/projects/${selectedProject.id}/migrations/${migId}/cleanup-source`)
      toast({ title: 'Source Copies Cleaned Up', description: 'Verified migration copies deleted from old bucket.', variant: 'success' })
      await loadReconAndMigrations(selectedProject.id)
    } catch {
      toast({ title: 'Cleanup Failed', description: 'Could not clean up source copies.', variant: 'destructive' })
    }
  }

  const handleDeleteOriginals = async () => {
    if (!selectedProject) return
    setIsDeletingOriginals(true)
    try {
      const res = await api.post<{ deleted_count: number; freed_bytes: number }>(
        `/projects/${selectedProject.id}/delete-originals`
      )
      toast({
        title: 'Originals Purged',
        description: `Deleted ${res.data.deleted_count} original(s), freed ${formatBytes(res.data.freed_bytes)}.`,
        variant: 'success',
      })
      setShowDeleteOriginalsConfirm(false)
      fetchProjects()
    } catch (err: unknown) {
      let msg = 'Failed to delete originals.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Delete Failed', description: msg, variant: 'destructive' })
    } finally {
      setIsDeletingOriginals(false)
    }
  }

  const handleSyncVariants = async (projectId: string) => {
    try {
      await api.post(`/projects/${projectId}/sync-variants`)
      toast({
        title: 'Variant Sync Triggered',
        description: 'Dispatched background jobs to regenerate configured preset variants.',
        variant: 'success',
      })
    } catch {
      toast({ title: 'Sync Failed', description: 'Failed to trigger background variant pipeline.', variant: 'destructive' })
    }
  }

  const handleConfirmDeleteProject = async () => {
    if (!projectToDelete) return
    setDeletingProject(true)
    try {
      const queryParam = isSoftDelete ? '' : '?permanent=true'
      await api.delete(`/projects/${projectToDelete.id}${queryParam}`)
      toast({
        title: isSoftDelete ? 'Project Soft Deleted' : 'Project Permanently Deleted',
        description: `Project "${projectToDelete.name}" has been removed.`,
        variant: 'success',
      })
      if (selectedProject?.id === projectToDelete.id) {
        setIsSettingsOpen(false)
        setSelectedProject(null)
      }
      setProjectToDelete(null)
      fetchProjects()
    } catch {
      toast({ title: 'Deletion Failed', description: 'Failed to delete project.', variant: 'destructive' })
    } finally {
      setDeletingProject(false)
    }
  }

  const settingsBucket = buckets.find((b) => b.id === selectedProject?.bucket_id)
  const destinationOptions = buckets.filter((b) => b.id !== selectedProject?.bucket_id)
  const totalStorageUsed = projects.reduce((sum, p) => sum + (p.storage_used_bytes || 0), 0)
  const totalTransformsMonth = projects.reduce((sum, p) => sum + (p.transforms_used || 0), 0)

  return (
    <div className="mbk-page-enter flex-1 flex flex-col gap-6">
      <div className="flex flex-wrap items-center justify-between gap-4 pb-4 border-b border-border">
        <div>
          <h1 className="font-display text-3xl sm:text-[34px] font-medium tracking-tight text-foreground">
            Projects
          </h1>
          <p className="text-sm text-muted-foreground mt-1">
            Manage multi-tenant storage bindings, scoped API keys, delivery policies, and image presets.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-4 sm:gap-6">
          {!loading && !loadFailed && projects.length > 0 && (
            <div className="flex flex-wrap items-center gap-4 sm:gap-5 text-sm">
              <div className="flex items-baseline gap-2">
                <span className="text-muted-foreground">Active</span>
                <span className="font-mono text-base font-semibold tabular-nums text-foreground">
                  {totalItems}
                </span>
              </div>
              <span aria-hidden="true" className="hidden sm:block h-4 w-px bg-border" />
              <div className="flex items-baseline gap-2">
                <span className="text-muted-foreground">Storage</span>
                <span className="font-mono text-base font-semibold tabular-nums text-foreground">
                  {formatBytes(totalStorageUsed)}
                </span>
              </div>
              <span aria-hidden="true" className="hidden sm:block h-4 w-px bg-border" />
              <div className="flex items-baseline gap-2">
                <span className="text-muted-foreground">Transforms</span>
                <span className="font-mono text-base font-semibold tabular-nums text-foreground">
                  {totalTransformsMonth.toLocaleString()}
                </span>
              </div>
            </div>
          )}

          <ActionTooltip label="New Project" side="bottom">
            <Button
              onClick={() => setIsCreateOpen(true)}
              size="icon-lg"
              aria-label="New Project"
            >
              <RiAddLine className="h-4 w-4" />
            </Button>
          </ActionTooltip>
        </div>
      </div>

      {loading ? (
        <div className="grid gap-4 md:grid-cols-2 lg:grid-cols-3">
          {[1, 2, 3].map((i) => (
            <Skeleton key={i} className="h-64 w-full rounded-lg" />
          ))}
        </div>
      ) : loadFailed ? (
        <Card className="space-y-3 p-12 text-center shadow-none">
          <p role="alert" className="text-sm text-destructive">Couldn’t load projects.</p>
          <Button onClick={fetchProjects} size="sm" variant="outline">Retry</Button>
        </Card>
      ) : projects.length === 0 ? (
        <Card className="p-12 text-center border-dashed shadow-none">
          <div className="h-10 w-10 rounded-md bg-muted text-foreground flex items-center justify-center mx-auto mb-3 border border-border">
            <RiFolder3Line className="h-5 w-5" />
          </div>
          <h3 className="text-sm font-semibold text-foreground">No Projects Configured</h3>
          <p className="text-xs text-muted-foreground mt-1 mb-4 max-w-sm mx-auto">
            Create a project bound to a storage bucket to obtain scoped API keys and configure delivery.
          </p>
          <Button onClick={() => setIsCreateOpen(true)} size="sm">Create First Project</Button>
        </Card>
      ) : (
        <div className="flex-1 flex flex-col gap-4">
          <div className="grid gap-4 md:grid-cols-2 lg:grid-cols-3">
            {projects.map((project) => {
              const usedBytes = project.storage_used_bytes || 0
              const limitBytes = project.storage_limit_bytes || 5 * 1024 * 1024 * 1024
              const storagePercent = limitBytes === -1 ? 0 : Math.min(100, Math.round((usedBytes / limitBytes) * 100))
              const usedTransforms = project.transforms_used || 0
              const transformsTotal = project.transforms_total || 0
              const limitTransforms = project.transforms_limit || 10000
              const transformPercent = limitTransforms === -1 ? 0 : Math.min(100, Math.round((usedTransforms / limitTransforms) * 100))

              return (
                <Card key={project.id} className="mbk-card-interactive hover:border-foreground/30">
                  <CardHeader>
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0 flex-1">
                        <CardTitle className="truncate text-lg font-semibold tracking-tight">
                          {project.name}
                        </CardTitle>
                        {project.description && (
                          <CardDescription className="line-clamp-1 mt-1 text-sm">
                            {project.description}
                          </CardDescription>
                        )}
                      </div>
                      <div className="flex items-center gap-1 shrink-0">
                        <ActionTooltip label="API Keys" side="top">
                          <Button
                            variant="ghost"
                            size="icon-sm"
                            onClick={() => handleOpenKeys(project)}
                            aria-label={`API Keys for ${project.name}`}
                            className="group/key text-muted-foreground hover:text-foreground"
                          >
                            <RiKey2Fill className="h-4 w-4 transition-transform duration-200 motion-safe:group-hover/key:-rotate-12 motion-safe:group-hover/key:scale-110" />
                          </Button>
                        </ActionTooltip>
                        <ActionTooltip label="Settings" side="top">
                          <Button
                            variant="ghost"
                            size="icon-sm"
                            onClick={() => handleOpenSettings(project, 'general')}
                            aria-label={`Settings for ${project.name}`}
                            className="group/settings text-muted-foreground hover:text-foreground"
                          >
                            <RiSettings3Fill className="h-4 w-4 transition-transform duration-300 ease-out motion-safe:group-hover/settings:rotate-45 motion-safe:group-hover/settings:scale-105" />
                          </Button>
                        </ActionTooltip>
                      </div>
                    </div>

                    <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5 pt-2 text-[13px] font-mono text-muted-foreground">
                      <span className="inline-flex items-center gap-1.5 text-foreground">
                        <RiDatabase2Fill className="h-3.5 w-3.5 text-muted-foreground" />
                        {project.bucket_name || 'Unassigned'}
                      </span>
                      <span>{project.url_mode} / {project.access_policy}</span>
                      {project.reconciliation_status && project.reconciliation_status !== 'completed' && (
                        <span className="text-xs text-amber-600 dark:text-amber-400">
                          Scan: {project.reconciliation_status}
                          {(project.unresolved_objects_count || 0) > 0 && ` (${project.unresolved_objects_count})`}
                        </span>
                      )}
                      {project.active_migration_id && (
                        <span className="text-xs text-amber-600 dark:text-amber-400">
                          Migrating
                        </span>
                      )}
                    </div>
                  </CardHeader>

                  <CardContent className="mt-auto">
                    <div className="flex flex-wrap gap-4 border-t border-border pt-3.5 text-sm">
                      <div className="min-w-0 flex-[1_1_max-content] space-y-1.5">
                        <div className="flex flex-col gap-1 text-muted-foreground">
                          <span className="font-medium">Storage</span>
                          <span className="font-mono text-[13px] tabular-nums text-foreground [overflow-wrap:anywhere]">
                            {limitBytes === -1 ? `${formatBytes(usedBytes)} / ∞` : `${formatBytes(usedBytes)} / ${formatBytes(limitBytes)}`}
                          </span>
                        </div>
                        {limitBytes !== -1 && (
                          <div className="h-1.5 w-full bg-secondary rounded-full overflow-hidden">
                            <div
                              className={`h-full rounded-full transition-[width] duration-500 ease-out ${storagePercent > 90 ? 'bg-destructive' : 'bg-foreground'}`}
                              style={{ width: `${storagePercent}%` }}
                            />
                          </div>
                        )}
                      </div>

                      <div className="min-w-0 flex-[1_1_max-content] space-y-1.5">
                        <div className="flex flex-col gap-1 text-muted-foreground">
                          <ActionTooltip label={`Lifetime transforms: ${transformsTotal.toLocaleString()}`} side="top">
                            <span className="font-medium w-fit cursor-help decoration-border/80 underline-offset-4 hover:underline">
                              Monthly transforms
                            </span>
                          </ActionTooltip>
                          <span className="font-mono text-[13px] tabular-nums text-foreground [overflow-wrap:anywhere]">
                            {usedTransforms.toLocaleString()} / {limitTransforms === -1 ? '∞' : limitTransforms.toLocaleString()}
                          </span>
                        </div>
                        {limitTransforms !== -1 && (
                          <div className="h-1.5 w-full bg-secondary rounded-full overflow-hidden">
                            <div
                              className={`h-full rounded-full transition-[width] duration-500 ease-out ${transformPercent > 90 ? 'bg-destructive' : 'bg-foreground'}`}
                              style={{ width: `${transformPercent}%` }}
                            />
                          </div>
                        )}
                      </div>
                    </div>
                  </CardContent>
                </Card>
              )
            })}
          </div>

          <Pagination
            compact
            className="mt-auto"
            currentPage={page}
            totalPages={totalPages}
            totalItems={totalItems}
            pageSize={pageSize}
            onPageChange={(newPage) => setPage(newPage)}
            onPageSizeChange={(newSize) => {
              setPageSize(newSize)
              setPage(1)
            }}
          />
        </div>
      )}

      {/* Delete Project Confirmation */}
      <ConfirmAlertDialog
        open={!!projectToDelete}
        onClose={() => setProjectToDelete(null)}
        onConfirm={handleConfirmDeleteProject}
        loading={deletingProject}
        variant="destructive"
        title="Delete Project"
        description={`You are about to delete "${projectToDelete?.name}".`}
        confirmText={deletingProject ? 'Deleting...' : isSoftDelete ? 'Soft Delete Project' : 'Permanently Delete'}
      >
        <div
          onClick={() => setIsSoftDelete(!isSoftDelete)}
          className="flex items-start gap-2.5 p-3 rounded-md border border-border bg-muted/40 cursor-pointer select-none hover:bg-muted/70 transition-colors"
        >
          <div className="mt-0.5">
            {isSoftDelete ? <RiCheckboxFill className="h-4 w-4 text-foreground" /> : <RiCheckboxBlankLine className="h-4 w-4 text-muted-foreground" />}
          </div>
          <div className="text-xs space-y-0.5">
            <span className="font-medium text-foreground">Soft Delete (Safe Mode - 30 Day Recovery)</span>
            <p className="text-[11px] text-muted-foreground leading-relaxed">
              Retains records and S3 files for 30 days before purge. Uncheck for immediate permanent destruction.
            </p>
          </div>
        </div>
      </ConfirmAlertDialog>

      <ConfirmAlertDialog
        open={!!keyToDelete}
        onClose={() => setKeyToDelete(null)}
        onConfirm={handleConfirmDeleteKey}
        loading={deletingKey}
        variant="destructive"
        title="Revoke API Key"
        description={`Are you sure you want to delete scoped key "${keyToDelete?.name}"?`}
        confirmText="Revoke Key"
      />

      <ConfirmAlertDialog
        open={showDeleteOriginalsConfirm}
        onClose={() => setShowDeleteOriginalsConfirm(false)}
        onConfirm={handleDeleteOriginals}
        loading={isDeletingOriginals}
        variant="destructive"
        title="Purge Original Images"
        description={`This will permanently delete ALL original source images from S3 for "${selectedProject?.name}". Future dynamic transforms require an available original.`}
        confirmText={isDeletingOriginals ? 'Purging...' : 'Delete All Originals'}
      />

      {/* Create Project Sheet */}
      <Sheet open={isCreateOpen} onOpenChange={(nextOpen) => !nextOpen && !creatingProject && setIsCreateOpen(false)}>
        <SheetContent side="right" className="w-full sm:max-w-lg p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight">Create New Project</SheetTitle>
            <SheetDescription className="text-xs">
              Bind a project to a storage bucket and choose how media URLs are served.
            </SheetDescription>
          </SheetHeader>

          <form onSubmit={handleCreateProject} className="flex flex-1 flex-col min-h-0">
            <div className="flex-1 overflow-y-auto px-6 py-5 space-y-4">
              <div className="space-y-1.5">
                <Label htmlFor="create-project-name" className="text-xs">Project Name</Label>
                <Input
                  id="create-project-name"
                  type="text"
                  placeholder="E-Commerce Store"
                  value={newProjectName}
                  onChange={(e) => setNewProjectName(e.target.value)}
                  required
                  className="h-9 text-xs"
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="create-project-desc" className="text-xs">Description (Optional)</Label>
                <Input
                  id="create-project-desc"
                  type="text"
                  placeholder="Brief summary of project scope"
                  value={newProjectDesc}
                  onChange={(e) => setNewProjectDesc(e.target.value)}
                  className="h-9 text-xs"
                />
              </div>

              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <Label htmlFor="create-project-bucket" className="text-xs">Storage Bucket (Required)</Label>
                  <Button
                    type="button"
                    variant="outline"
                    size="xs"
                    onClick={() => setIsQuickAddBucketOpen(true)}
                    className="gap-1"
                  >
                    <RiAddLine className="h-3 w-3" />
                    Quick add bucket
                  </Button>
                </div>
                <select
                  id="create-project-bucket"
                  value={newBucketId}
                  onChange={(e) => handleSelectCreateBucket(e.target.value)}
                  required
                  className="w-full h-9 text-xs bg-background border border-input rounded-lg px-2.5 text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <option value="">Select a storage bucket...</option>
                  {buckets.map((b) => (
                    <option key={b.id} value={b.id}>
                      {b.name} ({b.provider} · {b.bucket_name} · {b.access_mode})
                    </option>
                  ))}
                </select>
              </div>

              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
                <div className="space-y-1.5">
                  <Label htmlFor="create-url-type" className="text-xs">URL Type</Label>
                  <select
                    id="create-url-type"
                    value={newUrlMode}
                    onChange={(e) => {
                      const mode = e.target.value as 'direct' | 'managed'
                      setNewUrlMode(mode)
                      if (mode === 'direct') {
                        setNewAccessPolicy('public')
                      }
                    }}
                    className="w-full h-9 text-xs bg-background border border-input rounded-lg px-2.5 text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    <option value="managed">Managed media (/m/id)</option>
                    <option value="direct" disabled={selectedCreateBucket?.access_mode === 'private'}>
                      Direct storage {selectedCreateBucket?.access_mode === 'private' ? '(Public buckets only)' : ''}
                    </option>
                  </select>
                </div>

                <div className="space-y-1.5">
                  <Label htmlFor="create-access-policy" className="text-xs">Delivery Policy</Label>
                  <select
                    id="create-access-policy"
                    value={newUrlMode === 'direct' ? 'public' : newAccessPolicy}
                    disabled={newUrlMode === 'direct'}
                    onChange={(e) => setNewAccessPolicy(e.target.value as 'public' | 'signed' | 'authenticated')}
                    className="w-full h-9 text-xs bg-background border border-input rounded-lg px-2.5 text-foreground disabled:opacity-60 disabled:cursor-not-allowed focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    <option value="signed" disabled={newUrlMode === 'direct'}>Signed</option>
                    <option value="authenticated" disabled={newUrlMode === 'direct'}>Authenticated</option>
                    <option value="public">Public</option>
                  </select>
                </div>
              </div>

              {selectedCreateBucket?.access_mode === 'public' && newAccessPolicy !== 'public' && (
                <div className="p-3 rounded-md bg-amber-500/10 border border-amber-500/30 text-xs text-amber-700 dark:text-amber-300 flex items-start gap-2">
                  <RiAlertFill className="h-4 w-4 shrink-0 mt-0.5" />
                  <span>A public bucket can bypass protected delivery if objects or bucket policies allow direct anonymous reads.</span>
                </div>
              )}
            </div>

            <SheetFooter className="border-t border-border bg-muted/30 px-6 py-3.5 flex-row justify-end gap-2">
              <Button variant="outline" size="sm" type="button" onClick={() => setIsCreateOpen(false)} disabled={creatingProject}>
                Cancel
              </Button>
              <Button size="sm" type="submit" disabled={creatingProject || !newProjectName.trim() || !newBucketId}>
                {creatingProject ? 'Creating...' : 'Create Project'}
              </Button>
            </SheetFooter>
          </form>
        </SheetContent>
      </Sheet>

      {/* Reusable Quick Add Bucket Sheet (preserves project draft) */}
      <BucketFormSheet
        open={isQuickAddBucketOpen}
        onClose={() => setIsQuickAddBucketOpen(false)}
        onSaved={async (savedBucket) => {
          await fetchBuckets()
          setNewBucketId(savedBucket.id)
          if (savedBucket.access_mode === 'private') {
            setNewUrlMode('managed')
            setNewAccessPolicy('signed')
          }
        }}
      />

      {/* API Keys Sheet */}
      <Sheet
        open={isKeySheetOpen}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) {
            setIsKeySheetOpen(false)
            setCreatedKeySecret('')
            setEditingKey(null)
          }
        }}
      >
        <SheetContent side="right" className="w-full sm:max-w-2xl p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight">
              API Keys
            </SheetTitle>
            <SheetDescription className="text-sm">
              Scoped credentials for {selectedProject?.name}.
            </SheetDescription>
          </SheetHeader>

          <div className="flex-1 overflow-y-auto px-6 py-5 space-y-5">
            {createdKeySecret && (
              <div className="p-4 rounded-md bg-emerald-500/10 border border-emerald-500/30 space-y-3">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-semibold text-emerald-700 dark:text-emerald-400">
                    New Secret Key Generated
                  </span>
                  <Badge variant="success" className="font-mono text-[10px]">
                    Shown Once
                  </Badge>
                </div>
                <div className="flex items-center gap-2">
                  <Input
                    type="text"
                    readOnly
                    value={createdKeySecret}
                    className="font-mono text-xs bg-background select-all"
                  />
                  <ActionTooltip label={copiedKey ? 'Copied' : 'Copy API Key'} side="top">
                    <Button size="icon-sm" onClick={handleCopyNewSecret} aria-label="Copy API Key" className="shrink-0">
                      {copiedKey ? <RiCheckLine className="h-3.5 w-3.5" /> : <RiFileCopyLine className="h-3.5 w-3.5" />}
                    </Button>
                  </ActionTooltip>
                </div>
              </div>
            )}

            {editingKey ? (
              <form onSubmit={handleSaveEditKey} className="space-y-3 p-4 rounded-md border border-border bg-card">
                <div className="flex items-center justify-between">
                  <h4 className="text-xs font-semibold">Edit Key: {editingKey.name}</h4>
                  <label className="flex items-center gap-2 text-xs cursor-pointer">
                    <Switch checked={editKeyActive} onCheckedChange={setEditKeyActive} />
                    <span>Active</span>
                  </label>
                </div>
                <KeyPermissionsForm
                  perms={editPerms}
                  onChangePerms={setEditPerms}
                  maxWidth={editMaxWidth}
                  setMaxWidth={setEditMaxWidth}
                  maxHeight={editMaxHeight}
                  setMaxHeight={setEditMaxHeight}
                  maxVariantsPerImage={editMaxPerImg}
                  setMaxVariantsPerImage={setEditMaxPerImg}
                  maxDailyTransforms={editMaxDaily}
                  setMaxDailyTransforms={setEditMaxDaily}
                  allowedFormats={editFormats}
                  setAllowedFormats={setEditFormats}
                />
                <div className="flex justify-end gap-2">
                  <Button type="button" variant="outline" size="sm" onClick={() => setEditingKey(null)}>
                    Cancel
                  </Button>
                  <Button type="submit" size="sm" disabled={savingKey || !isPermDraftComplete(editPerms) || !editLimitsCheck.valid}>
                    {savingKey ? 'Saving...' : 'Save Key'}
                  </Button>
                </div>
              </form>
            ) : (
              <form onSubmit={handleCreateKey} className="space-y-3">
                <div className="flex gap-2">
                  <Input
                    type="text"
                    placeholder="Key label (e.g. Application backend)"
                    value={newKeyName}
                    onChange={(e) => setNewKeyName(e.target.value)}
                    required
                    className="h-9 text-xs"
                  />
                  <Button type="submit" size="sm" disabled={creatingKey || !canSubmitCreateKey} className="shrink-0 h-9">
                    {creatingKey ? 'Creating...' : 'Create Key'}
                  </Button>
                </div>
                <KeyPermissionsForm
                  perms={createPerms}
                  onChangePerms={setCreatePerms}
                  maxWidth={createMaxWidth}
                  setMaxWidth={setCreateMaxWidth}
                  maxHeight={createMaxHeight}
                  setMaxHeight={setCreateMaxHeight}
                  maxVariantsPerImage={createMaxPerImg}
                  setMaxVariantsPerImage={setCreateMaxPerImg}
                  maxDailyTransforms={createMaxDaily}
                  setMaxDailyTransforms={setCreateMaxDaily}
                  allowedFormats={createFormats}
                  setAllowedFormats={setCreateFormats}
                />
              </form>
            )}

            <Separator />

            <div className="space-y-2.5">
              <h4 className="text-[11px] font-medium uppercase text-muted-foreground tracking-wider">
                Project API Keys ({apiKeys.length})
              </h4>
              {apiKeys.length === 0 ? (
                <div className="p-6 text-center rounded-md border border-dashed border-border text-xs text-muted-foreground">
                  No API keys created yet.
                </div>
              ) : (
                <div className="rounded-md border border-border divide-y divide-border">
                  {apiKeys.map((k) => (
                    <div key={k.id} className="p-3 flex items-center justify-between gap-3">
                      <div className="min-w-0 flex-1 space-y-1.5">
                        <div className="flex items-center gap-2">
                          <p className="font-medium text-xs text-foreground truncate">{k.name}</p>
                          <Badge variant={k.is_active ? 'success' : 'secondary'} className="text-[10px]">
                            {k.is_active ? 'Active' : 'Inactive'}
                          </Badge>
                        </div>
                        <div className="flex flex-wrap gap-1 text-[10px] font-mono">
                          {(['read', 'write', 'delete', 'create_variants'] as const).map((perm) => (
                            <span
                              key={perm}
                              className={`px-1.5 py-0.5 rounded border ${
                                k.permissions[perm]
                                  ? 'bg-muted text-foreground border-border'
                                  : 'bg-background text-muted-foreground/60 border-border/50 line-through'
                              }`}
                            >
                              {perm}
                            </span>
                          ))}
                        </div>
                        <div className="text-[11px] font-mono text-muted-foreground">
                          Created {formatDate(k.created_at)}
                        </div>
                      </div>

                      <div className="flex items-center gap-1 shrink-0">
                        <ActionTooltip label="Edit Key Permissions" side="top">
                          <Button variant="ghost" size="icon-sm" onClick={() => handleOpenEditKey(k)} aria-label={`Edit ${k.name}`}>
                            <RiPencilLine className="h-3.5 w-3.5" />
                          </Button>
                        </ActionTooltip>
                        <ActionTooltip label="Delete Key" side="top">
                          <Button variant="ghost" size="icon-sm" onClick={() => setKeyToDelete(k)} className="text-muted-foreground hover:text-destructive" aria-label={`Delete ${k.name}`}>
                            <RiDeleteBin6Line className="h-3.5 w-3.5" />
                          </Button>
                        </ActionTooltip>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </SheetContent>
      </Sheet>

      {/* Project Settings / Storage / Migration Sheet */}
      <Sheet open={isSettingsOpen} onOpenChange={(nextOpen) => !nextOpen && !savingSettings && setIsSettingsOpen(false)}>
        <SheetContent side="right" className="w-full sm:max-w-2xl p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight">
              Project Settings
            </SheetTitle>
            <SheetDescription className="text-sm">
              Configure delivery policy, quotas, image presets, and storage for {selectedProject?.name}.
            </SheetDescription>
          </SheetHeader>

          <Tabs
            value={settingsTab}
            onValueChange={(val) => setSettingsTab(val as 'general' | 'storage' | 'migrate')}
            className="flex flex-1 flex-col min-h-0"
          >
            <div className="border-b border-border px-6 py-2.5 bg-muted/20">
              <TabsList className="w-full sm:w-auto">
                <TabsTrigger value="general" className="text-xs">Delivery &amp; Presets</TabsTrigger>
                <TabsTrigger value="storage" className="text-xs">Storage &amp; Sync</TabsTrigger>
                <TabsTrigger value="migrate" className="text-xs">Migrate Bucket</TabsTrigger>
              </TabsList>
            </div>

            <TabsContent value="general" className="flex-1 overflow-y-auto px-6 py-5 space-y-6 mt-0">
              {/* Delivery Settings */}
              <div className="space-y-3">
                <h4 className="text-sm font-medium text-foreground">
                  Media delivery &amp; access policy
                </h4>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
                  <div className="space-y-1.5">
                    <Label htmlFor="settings-url-type" className="text-xs">URL Type</Label>
                    <select
                      id="settings-url-type"
                      value={editUrlMode}
                      onChange={(e) => {
                        const mode = e.target.value as 'direct' | 'managed'
                        setEditUrlMode(mode)
                        if (mode === 'direct') {
                          setEditAccessPolicy('public')
                        }
                      }}
                      className="w-full h-9 text-xs bg-background border border-input rounded-lg px-2.5 text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <option value="managed">Managed media (/m/id)</option>
                      <option value="direct" disabled={settingsBucket?.access_mode === 'private' && selectedProject?.url_mode !== 'direct'}>
                        Direct storage
                      </option>
                    </select>
                  </div>
                  <div className="space-y-1.5">
                    <Label htmlFor="settings-access-policy" className="text-xs">Managed Access Policy</Label>
                    <select
                      id="settings-access-policy"
                      value={editUrlMode === 'direct' ? 'public' : editAccessPolicy}
                      disabled={editUrlMode === 'direct'}
                      onChange={(e) => setEditAccessPolicy(e.target.value as 'public' | 'signed' | 'authenticated')}
                      className="w-full h-9 text-xs bg-background border border-input rounded-lg px-2.5 text-foreground disabled:opacity-60 disabled:cursor-not-allowed focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <option value="public">Public</option>
                      <option value="signed" disabled={editUrlMode === 'direct'}>Signed</option>
                      <option value="authenticated" disabled={editUrlMode === 'direct'}>Authenticated</option>
                    </select>
                  </div>
                </div>
                {settingsBucket?.access_mode === 'public' && editAccessPolicy !== 'public' && (
                  <div className="p-2.5 rounded-md bg-amber-500/10 border border-amber-500/30 text-xs text-amber-700 dark:text-amber-300 flex items-start gap-2">
                    <RiAlertFill className="h-4 w-4 shrink-0 mt-0.5" />
                    <span>Warning: this project uses a public bucket, which can bypass protected delivery.</span>
                  </div>
                )}
              </div>

              <Separator />

              {/* Quotas & Limits */}
              <div className="space-y-3">
                <h4 className="text-sm font-medium text-foreground">
                  Quotas &amp; limits
                </h4>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                  <div className="space-y-1.5">
                    <Label htmlFor="settings-storage-limit" className="text-xs">Storage Limit</Label>
                    <div className="flex bg-background border border-input rounded-md focus-within:ring-1 focus-within:ring-ring overflow-hidden">
                      <Input
                        id="settings-storage-limit"
                        type="number"
                        min={0}
                        step="any"
                        disabled={storageLimitUnit === 'unlimited'}
                        value={storageLimitUnit === 'unlimited' ? '' : storageLimitInput}
                        placeholder={storageLimitUnit === 'unlimited' ? '∞' : '0'}
                        onChange={(e) => {
                          const raw = e.target.value
                          setStorageLimitInput(raw)
                          if (storageLimitUnit !== 'unlimited') {
                            const num = Number(raw)
                            setEditStorageLimit(Number.isFinite(num) && num >= 0 ? Math.round(num * STORAGE_UNIT_BYTES[storageLimitUnit]) : 0)
                          }
                        }}
                        className="flex-1 h-9 text-xs font-mono border-none focus-visible:ring-0 px-2.5"
                      />
                      <select
                        aria-label="Storage Limit Unit"
                        value={storageLimitUnit}
                        onChange={(e) => {
                          const nextUnit = e.target.value as StorageUnit
                          setStorageLimitUnit(nextUnit)
                          if (nextUnit === 'unlimited') {
                            setStorageLimitInput('')
                            setEditStorageLimit(-1)
                          } else {
                            const currentBytes =
                              editStorageLimit !== null && editStorageLimit >= 0
                                ? editStorageLimit
                                : 5 * STORAGE_UNIT_BYTES.GB
                            const convertedVal = Number((currentBytes / STORAGE_UNIT_BYTES[nextUnit]).toFixed(2))
                            setStorageLimitInput(String(convertedVal))
                            setEditStorageLimit(currentBytes)
                          }
                        }}
                        className="h-9 text-xs font-mono bg-muted border-l border-input px-2.5 text-foreground cursor-pointer focus:outline-none"
                      >
                        <option value="KB">KB</option>
                        <option value="MB">MB</option>
                        <option value="GB">GB</option>
                        <option value="unlimited">Unlimited</option>
                      </select>
                    </div>
                    <p className="text-xs font-mono text-muted-foreground tabular-nums">
                      {storageLimitUnit === 'unlimited'
                        ? 'Unlimited storage (-1)'
                        : `${(editStorageLimit ?? 0).toLocaleString()} bytes`}
                    </p>
                  </div>
                  <div className="space-y-1.5">
                    <Label htmlFor="settings-transforms-limit" className="text-xs">Monthly Transforms Limit</Label>
                    <Input
                      id="settings-transforms-limit"
                      type="number"
                      value={editTransformsLimit ?? ''}
                      onChange={(e) => setEditTransformsLimit(e.target.value ? Number(e.target.value) : 0)}
                      className="h-9 text-xs font-mono tabular-nums"
                    />
                    <p className="text-xs font-mono text-muted-foreground">
                      {editTransformsLimit === -1 ? 'Unlimited transforms (-1)' : 'Use -1 for unlimited'}
                    </p>
                  </div>
                </div>
              </div>

              <Separator />

              {/* Keep Original */}
              <div className="space-y-3">
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <h4 className="text-sm font-medium text-foreground">
                      Keep original images
                    </h4>
                    <p className="text-xs text-muted-foreground mt-0.5">
                      Future dynamic transformations require an available original image.
                    </p>
                  </div>
                  <Switch
                    checked={editKeepOriginal}
                    onCheckedChange={setEditKeepOriginal}
                    aria-label="Keep original images"
                  />
                </div>
                {!editKeepOriginal && (
                  <ActionTooltip label="Delete Existing Originals" side="right">
                    <Button
                      variant="outline"
                      size="icon-sm"
                      className="border-amber-500/40 text-amber-700 dark:text-amber-300"
                      onClick={() => setShowDeleteOriginalsConfirm(true)}
                      aria-label="Delete Existing Originals"
                    >
                      <RiDeleteBin6Line className="h-3.5 w-3.5" />
                    </Button>
                  </ActionTooltip>
                )}
              </div>

              <Separator />

              {/* Presets */}
              <div className="space-y-3">
                <div className="flex items-center justify-between">
                  <h4 className="text-sm font-medium text-foreground">
                    Image presets ({Object.keys(editVariants).length})
                  </h4>
                  <div className="relative">
                    <ActionTooltip label="Add Variant" side="left">
                      <Button
                        variant="outline"
                        size="icon-sm"
                        onClick={() => setShowPresetsDropdown(!showPresetsDropdown)}
                        aria-label="Add Variant"
                      >
                        <RiAddLine className="h-3.5 w-3.5" />
                      </Button>
                    </ActionTooltip>
                    {showPresetsDropdown && (
                      <div className="absolute right-0 top-full mt-1 z-50 w-72 max-h-80 overflow-y-auto rounded-md border border-border bg-popover shadow-md p-1">
                        {VARIANT_PRESETS.map((preset) => (
                          <button
                            type="button"
                            key={preset.name}
                            onClick={() => handleAddPreset(preset)}
                            className="w-full text-left px-2.5 py-1.5 rounded text-xs hover:bg-muted flex items-center justify-between gap-2"
                          >
                            <span className="font-medium text-foreground">{preset.label}</span>
                            <span className="text-[10px] font-mono text-muted-foreground">{preset.config.format?.toUpperCase()}</span>
                          </button>
                        ))}
                        <div className="my-1 border-t border-border" />
                        <div className="p-1.5 flex items-center gap-1.5">
                          <Input
                            type="text"
                            placeholder="Custom preset name"
                            value={customVariantName}
                            onChange={(e) => setCustomVariantName(e.target.value)}
                            className="h-7 text-xs flex-1"
                          />
                          <Button type="button" size="xs" onClick={() => { handleAddCustomVariant(); setShowPresetsDropdown(false) }} disabled={!customVariantName.trim()}>
                            Add
                          </Button>
                        </div>
                      </div>
                    )}
                  </div>
                </div>

                <div className="grid gap-3 sm:grid-cols-2">
                  {Object.entries(editVariants).map(([name, config]) => (
                    <VariantEditorCard
                      key={name}
                      name={name}
                      config={config}
                      onUpdate={handleUpdateVariant}
                      onRename={handleRenameVariant}
                      onRemove={handleRemoveVariant}
                    />
                  ))}
                </div>
              </div>

              <Separator />

              {/* Delete Project */}
              <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
                <div>
                  <h4 className="text-sm font-medium text-destructive">
                    Delete project
                  </h4>
                  <p className="text-xs text-muted-foreground mt-0.5">
                    Soft-delete with 30-day recovery or permanently purge project assets.
                  </p>
                </div>
                <ActionTooltip label="Delete Project" side="left">
                  <Button
                    type="button"
                    variant="destructive"
                    size="icon"
                    className="shrink-0 self-start sm:self-auto"
                    aria-label="Delete Project"
                    onClick={() => {
                      if (!selectedProject) return
                      setProjectToDelete(selectedProject)
                      setIsSoftDelete(true)
                    }}
                  >
                    <RiDeleteBin6Line className="h-4 w-4" />
                  </Button>
                </ActionTooltip>
              </div>
            </TabsContent>

            <TabsContent value="storage" className="flex-1 overflow-y-auto px-6 py-5 space-y-4 mt-0">
              <div className="pb-4 border-b border-border flex flex-col sm:flex-row sm:items-center justify-between gap-4">
                <div>
                  <p className="text-sm font-medium text-foreground">Verified project storage</p>
                  <p className="text-xs text-muted-foreground font-mono mt-1 tabular-nums">
                    Used: {formatBytes(selectedProject?.storage_used_bytes || 0)} · Reserved: {formatBytes(selectedProject?.storage_reserved_bytes || 0)}
                  </p>
                  {reconStatus?.task && (
                    <p className="text-xs text-muted-foreground mt-1 font-mono tabular-nums">
                      Last scan: {reconStatus.task.status} ({reconStatus.task.scanned_files}/{reconStatus.task.total_files} files · missing: {reconStatus.task.missing_count} · unresolved: {reconStatus.task.unresolved_count})
                    </p>
                  )}
                </div>
                <ActionTooltip label="Recalculate Storage" side="left">
                  <Button
                    size="icon"
                    variant="outline"
                    onClick={handleRecalculateStorage}
                    disabled={recalculating}
                    aria-label="Recalculate Storage"
                    className="shrink-0 self-start sm:self-auto"
                  >
                    <RiRefreshLine className={`h-4 w-4 ${recalculating ? 'motion-safe:animate-spin' : ''}`} />
                  </Button>
                </ActionTooltip>
              </div>

              <div className="pb-4 border-b border-border flex flex-col sm:flex-row sm:items-center justify-between gap-4">
                <div>
                  <p className="text-sm font-medium text-foreground">Regenerate variants</p>
                  <p className="text-xs text-muted-foreground mt-1">
                    Dispatch background jobs to sync configured preset variants across existing images.
                  </p>
                </div>
                <ActionTooltip label="Regenerate Variants" side="left">
                  <Button
                    size="icon"
                    variant="outline"
                    onClick={() => selectedProject && handleSyncVariants(selectedProject.id)}
                    disabled={!selectedProject}
                    aria-label="Regenerate Variants"
                    className="shrink-0 self-start sm:self-auto"
                  >
                    <RiRefreshLine className="h-4 w-4" />
                  </Button>
                </ActionTooltip>
              </div>

              {reconStatus && reconStatus.unresolved_objects.length > 0 && (
                <div className="space-y-2">
                  <h4 className="text-xs font-semibold text-amber-600 dark:text-amber-400">
                    Missing or Unresolved Objects ({reconStatus.unresolved_objects.length})
                  </h4>
                  <div className="rounded-md border border-border divide-y divide-border">
                    {reconStatus.unresolved_objects.map((u, idx) => (
                      <div key={idx} className="p-2.5 text-xs font-mono flex items-center justify-between gap-2">
                        <div className="truncate">
                          <span className="text-foreground">{u.filename}</span>
                          <span className="text-muted-foreground ml-2">({u.kind}{u.variant_name ? `:${u.variant_name}` : ''})</span>
                        </div>
                        <Badge variant={u.status === 'missing' ? 'destructive' : 'warning'} className="text-[10px]">
                          {u.status}
                        </Badge>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </TabsContent>

            <TabsContent value="migrate" className="flex-1 overflow-y-auto px-6 py-5 space-y-5 mt-0">
              <div className="space-y-4">
                <div className="grid grid-cols-2 gap-4 text-xs">
                  <div>
                    <span className="text-xs text-muted-foreground font-medium block">Source bucket</span>
                    <span className="font-mono text-sm text-foreground mt-0.5 block">{selectedProject?.bucket_name || 'Unknown'}</span>
                  </div>
                  <div>
                    <span className="text-xs text-muted-foreground font-medium block">Estimated temp usage</span>
                    <span className="font-mono text-sm text-foreground tabular-nums mt-0.5 block">{formatBytes(selectedProject?.storage_used_bytes || 0)}</span>
                  </div>
                </div>

                <div className="p-3 rounded-md bg-amber-500/10 border border-amber-500/30 text-xs text-amber-700 dark:text-amber-300 flex items-start gap-2">
                  <RiAlertFill className="h-4 w-4 shrink-0 mt-0.5" />
                  <span>
                    Managed URLs (/m/file_id) remain stable across the move. Previously distributed direct provider URLs cannot follow the move.
                  </span>
                </div>

                <div className="flex items-end gap-2">
                  <div className="flex-1 space-y-1.5">
                    <Label htmlFor="migrate-dest-bucket" className="text-xs">Destination Bucket</Label>
                    <select
                      id="migrate-dest-bucket"
                      value={destBucketId}
                      onChange={(e) => setDestBucketId(e.target.value)}
                      className="w-full h-9 text-xs bg-background border border-input rounded-lg px-2.5 text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <option value="">Select destination bucket...</option>
                      {destinationOptions.map((b) => (
                        <option key={b.id} value={b.id}>
                          {b.name} ({b.provider} · {b.bucket_name})
                        </option>
                      ))}
                    </select>
                  </div>
                  <Button size="sm" className="h-9" onClick={handleStartMigration} disabled={startingMigration || !destBucketId}>
                    {startingMigration ? 'Starting...' : 'Start Migration'}
                  </Button>
                </div>
              </div>

              {migrations.length > 0 && (
                <div className="space-y-2.5">
                  <h4 className="text-[11px] font-medium uppercase text-muted-foreground tracking-wider">
                    Migration History
                  </h4>
                  <div className="space-y-2">
                    {migrations.map((m) => {
                      const pct = m.total_objects > 0 ? Math.round((m.verified_objects / m.total_objects) * 100) : 0
                      return (
                        <div key={m.id} className="p-3 rounded-md border border-border bg-card space-y-2 text-xs">
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-mono font-medium tabular-nums">
                              {m.verified_objects}/{m.total_objects} objects verified ({formatBytes(m.copied_bytes)} / {formatBytes(m.total_bytes)})
                            </span>
                            <Badge variant={m.status === 'completed' ? 'success' : m.status === 'failed' ? 'destructive' : 'warning'}>
                              {m.status}
                            </Badge>
                          </div>
                          <div className="h-1.5 w-full bg-secondary rounded-full overflow-hidden">
                            <div className="h-full bg-emerald-500 transition-all" style={{ width: `${pct}%` }} />
                          </div>
                          {m.last_error && <p className="text-xs text-destructive">{m.last_error}</p>}
                          <div className="flex items-center justify-between text-[11px] text-muted-foreground">
                            <span>
                              {m.retained_source_bytes > 0
                                ? `Retained source copies: ${formatBytes(m.retained_source_bytes)}`
                                : m.source_cleaned_at
                                ? 'Source copies cleaned up'
                                : ''}
                            </span>
                            <div className="flex gap-2">
                              {(m.status === 'failed' || m.status === 'paused_copying') && (
                                <Button size="xs" variant="outline" onClick={() => handleResumeMigration(m.id)}>
                                  Resume
                                </Button>
                              )}
                              {m.status === 'completed' && !m.source_cleaned_at && m.retained_source_bytes > 0 && (
                                <Button size="xs" variant="outline" onClick={() => handleCleanupSource(m.id)}>
                                  Clean Up Source Copies
                                </Button>
                              )}
                            </div>
                          </div>
                        </div>
                      )
                    })}
                  </div>
                </div>
              )}
            </TabsContent>

            {settingsTab === 'general' && (
              <SheetFooter className="border-t border-border bg-muted/30 px-6 py-3.5 flex-row justify-end gap-2">
                <Button variant="outline" size="sm" onClick={() => setIsSettingsOpen(false)} disabled={savingSettings}>
                  Cancel
                </Button>
                <Button size="sm" onClick={handleSaveSettings} disabled={savingSettings}>
                  {savingSettings ? 'Saving...' : 'Save Settings'}
                </Button>
              </SheetFooter>
            )}
          </Tabs>
        </SheetContent>
      </Sheet>
    </div>
  )
}
