import React, { useState, useEffect, useCallback } from 'react'
import { api, API_BASE_URL } from '@/api/client'
import type { FileItem, Project, PaginatedResponse, VariantConfig } from '@/types/api'
import { formatDate, formatBytes } from '@/lib/utils'
import { useToast } from '@/context/ToastContext'
import { Input } from '@/components/ui/input'
import { Card, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { Dialog } from '@/components/ui/dialog'
import { AlertDialog } from '@/components/ui/alert-dialog'
import { Pagination } from '@/components/ui/pagination'
import {
  UploadCloud,
  FileText,
  ExternalLink,
  Trash2,
  Filter,
  CheckSquare,
  Square,
  ImageIcon,
  Maximize2,
  Copy,
  Check,
  RefreshCw,
  HardDrive,
  AlertTriangle,
  Plus,
} from 'lucide-react'

const absoluteUrl = (url: string) => {
  if (url.startsWith('http') || url.startsWith('/m/')) return url
  return `${API_BASE_URL}${url}`
}

const variantSize = (config?: VariantConfig | null) => {
  const width = config?.width ?? config?.max_width
  const height = config?.height ?? config?.max_height
  if (width && height) return width * height
  return width || height ? (width ?? height)! ** 2 : Infinity
}

const previewUrls = (file: FileItem, project?: Project) => {
  const variants = Object.entries(file.variants || {})
    .filter(([, url]) => Boolean(url))
    .sort(([a], [b]) => variantSize(project?.settings.variants?.[a]) - variantSize(project?.settings.variants?.[b]))
    .map(([, url]) => absoluteUrl(url))
  const list = [...variants]
  if (file.original_exists && file.url) {
    list.push(absoluteUrl(file.url))
  }
  return [...new Set(list)]
}

const ImagePreview: React.FC<{ urls: string[]; alt: string; className: string; onClick?: () => void }> = ({ urls, alt, className, onClick }) => {
  const [index, setIndex] = useState(0)
  if (urls.length === 0 || index >= urls.length) {
    return <ImageIcon className="h-10 w-10 text-muted-foreground/60" aria-label={`Preview unavailable for ${alt}`} />
  }
  return <img src={urls[index]} alt={alt} className={className} loading="lazy" onClick={onClick} onError={() => setIndex((current) => current + 1)} />
}

export const MediaManager: React.FC = () => {
  const { toast } = useToast()
  const [files, setFiles] = useState<FileItem[]>([])
  const [projects, setProjects] = useState<Project[]>([])
  const [selectedProjectId, setSelectedProjectId] = useState<string>('')
  const [loading, setLoading] = useState(true)

  const [page, setPage] = useState(1)
  const [pageSize, setPageSize] = useState(20)
  const [totalItems, setTotalItems] = useState(0)
  const [totalPages, setTotalPages] = useState(1)

  // Upload Modal State
  const [isUploadOpen, setIsUploadOpen] = useState(false)
  const [selectedFile, setSelectedFile] = useState<File | null>(null)
  const [selectedVariants, setSelectedVariants] = useState<Record<string, boolean>>({})
  const [customVariantsJson, setCustomVariantsJson] = useState('')
  const [uploading, setUploading] = useState(false)
  const [uploadProgress, setUploadProgress] = useState(0)

  // Multi-Select Batch Operations
  const [selectedFileIds, setSelectedFileIds] = useState<Set<string>>(new Set())
  const [isBatchDeleteOpen, setIsBatchDeleteOpen] = useState(false)
  const [batchDeleting, setBatchDeleting] = useState(false)

  // Lightbox / Inspector Modal
  const [lightboxFile, setLightboxFile] = useState<FileItem | null>(null)
  const [copiedUrlKey, setCopiedUrlKey] = useState<string | null>(null)
  const [dynName, setDynName] = useState('')
  const [dynWidth, setDynWidth] = useState('400')
  const [dynHeight, setDynHeight] = useState('400')
  const [dynFormat, setDynFormat] = useState('webp')
  const [addingDyn, setAddingDyn] = useState(false)

  // Delete & Recalculate
  const [fileToDelete, setFileToDelete] = useState<FileItem | null>(null)
  const [deletingFile, setDeletingFile] = useState(false)
  const [recalculating, setRecalculating] = useState(false)

  const fetchProjects = useCallback(async () => {
    try {
      const res = await api.get<PaginatedResponse<Project>>('/projects?limit=100')
      setProjects(res.data.data)
    } catch (e) {
      console.error(e)
    }
  }, [])

  const fetchFiles = useCallback(async () => {
    setLoading(true)
    try {
      const projectParam = selectedProjectId ? `&project_id=${selectedProjectId}` : ''
      const res = await api.get<PaginatedResponse<FileItem>>(`/files?page=${page}&limit=${pageSize}${projectParam}`)
      setFiles(res.data.data)
      setTotalItems(res.data.total_items)
      setTotalPages(res.data.total_pages)
    } catch (e) {
      console.error(e)
    } finally {
      setLoading(false)
    }
  }, [selectedProjectId, page, pageSize])

  useEffect(() => {
    fetchProjects()
  }, [fetchProjects])

  useEffect(() => {
    fetchFiles()
  }, [fetchFiles])

  useEffect(() => {
    setSelectedFileIds(new Set())
  }, [selectedProjectId, page])

  const activeProject = projects.find((p) => p.id === selectedProjectId)

  const handleRecalculateStorage = async () => {
    if (!activeProject) return
    setRecalculating(true)
    try {
      await api.post(`/projects/${activeProject.id}/recalculate-storage`)
      toast({
        title: 'Recalculation Queued',
        description: `Verifying stored objects for "${activeProject.name}".`,
        variant: 'success',
      })
      fetchProjects()
      fetchFiles()
    } catch {
      toast({ title: 'Failed', description: 'Could not queue storage recalculation.', variant: 'destructive' })
    } finally {
      setRecalculating(false)
    }
  }

  const handleOpenUpload = () => {
    if (!activeProject) return
    setIsUploadOpen(true)
    setSelectedFile(null)
    setCustomVariantsJson('')
    setUploadProgress(0)

    const initialVariants: Record<string, boolean> = {}
    Object.keys(activeProject.settings.variants || {}).forEach((v) => {
      initialVariants[v] = true
    })
    setSelectedVariants(initialVariants)
  }

  const handleUploadSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!selectedFile || !activeProject) return

    setUploading(true)
    setUploadProgress(5)
    try {
      const formData = new FormData()
      formData.append('file', selectedFile)

      const isImage = selectedFile.type.startsWith('image/') || /\.(svg|webp|avif|png|jpe?g|gif|bmp|tiff?)$/i.test(selectedFile.name)
      const endpoint = isImage ? '/upload/image' : '/upload/file'

      if (isImage && customVariantsJson.trim()) {
        formData.append('custom_variants', customVariantsJson.trim())
      }

      const selectedVariantNames = Object.entries(selectedVariants)
        .filter(([, checked]) => checked)
        .map(([name]) => name)
        .join(',')

      const queryParam = isImage && selectedVariantNames ? `?variants=${encodeURIComponent(selectedVariantNames)}` : ''

      const { data } = await api.post<{ duplicate: boolean; message?: string }>(`${endpoint}${queryParam}`, formData, {
        headers: {
          'x-project-id': activeProject.id,
          'Content-Type': 'multipart/form-data',
        },
        onUploadProgress: (progressEvent) => {
          if (progressEvent.total) {
            const percent = Math.round((progressEvent.loaded * 100) / progressEvent.total)
            setUploadProgress(percent)
          }
        },
      })

      toast({
        title: data.duplicate ? 'Asset Already Exists' : 'Asset Uploaded',
        description: data.duplicate
          ? data.message ?? 'Reused the existing asset without processing it again.'
          : `"${selectedFile.name}" stored in "${activeProject.name}".`,
        variant: 'success',
      })

      setIsUploadOpen(false)
      fetchFiles()
      fetchProjects()
    } catch (err: unknown) {
      let errMsg = 'Upload failed. Please verify file format and connectivity.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        errMsg = resp?.data?.error || errMsg
      }
      toast({ title: 'Upload Failed', description: errMsg, variant: 'destructive' })
    } finally {
      setUploading(false)
      setUploadProgress(0)
    }
  }

  const handleGenerateDynamicVariant = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!lightboxFile || !dynName.trim()) return
    setAddingDyn(true)
    try {
      await api.post(`/files/${lightboxFile.id}/variants`, {
        [dynName.trim()]: {
          width: dynWidth ? Number(dynWidth) : undefined,
          height: dynHeight ? Number(dynHeight) : undefined,
          fit: 'cover',
          format: dynFormat,
          quality: 80,
        },
      })
      toast({
        title: 'Variant Queued',
        description: `Queued dynamic variant "${dynName.trim()}" for processing.`,
        variant: 'success',
      })
      setDynName('')
      const refreshed = await api.get<FileItem>(`/files/${lightboxFile.id}`)
      setLightboxFile(refreshed.data)
      fetchFiles()
    } catch (err: unknown) {
      let msg = 'Failed to queue dynamic variant.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Variant Failed', description: msg, variant: 'destructive' })
    } finally {
      setAddingDyn(false)
    }
  }

  const toggleSelectFile = (fileId: string) => {
    setSelectedFileIds((prev) => {
      const next = new Set(prev)
      if (next.has(fileId)) next.delete(fileId)
      else next.add(fileId)
      return next
    })
  }

  const toggleSelectAll = () => {
    if (selectedFileIds.size === files.length) setSelectedFileIds(new Set())
    else setSelectedFileIds(new Set(files.map((f) => f.id)))
  }

  const handleBatchDelete = async () => {
    if (selectedFileIds.size === 0) return
    setBatchDeleting(true)
    try {
      const res = await api.post<{ deleted_count: number; freed_bytes: number }>('/files/batch-delete', {
        ids: Array.from(selectedFileIds),
      })
      toast({
        title: 'Batch Delete Completed',
        description: `Deleted ${res.data.deleted_count} asset(s), freed ${formatBytes(res.data.freed_bytes)}.`,
        variant: 'success',
      })
      setSelectedFileIds(new Set())
      setIsBatchDeleteOpen(false)
      fetchFiles()
      fetchProjects()
    } finally {
      setBatchDeleting(false)
    }
  }

  const handleConfirmDeleteFile = async () => {
    if (!fileToDelete) return
    setDeletingFile(true)
    try {
      await api.delete(`/files/${fileToDelete.id}`)
      toast({
        title: 'Object Deleted',
        description: `File "${fileToDelete.filename}" and its rendered variants were removed.`,
        variant: 'success',
      })
      setFileToDelete(null)
      fetchFiles()
      fetchProjects()
    } catch {
      toast({ title: 'Delete Failed', description: 'Unable to delete media object.', variant: 'destructive' })
    } finally {
      setDeletingFile(false)
    }
  }

  const copyUrlToClipboard = (key: string, url: string) => {
    navigator.clipboard.writeText(url)
    setCopiedUrlKey(key)
    toast({ title: 'URL Copied', description: 'Asset URL copied to clipboard.', variant: 'success' })
    setTimeout(() => setCopiedUrlKey(null), 2500)
  }

  return (
    <div className="space-y-6">
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-1 border-b border-border/60">
        <div>
          <div className="flex items-center gap-2">
            <h2 className="text-lg font-semibold tracking-tight text-foreground">Media Gallery</h2>
            <span className="text-[11px] font-mono px-2 py-0.5 rounded-full bg-secondary text-muted-foreground border border-border/60">
              {totalItems} objects
            </span>
          </div>
          <p className="text-xs text-muted-foreground mt-0.5">
            Inspect stored objects, per-variant sizes, and upload source files
          </p>
        </div>

        <div className="flex items-center gap-2 self-start sm:self-auto">
          <div className="flex items-center gap-1.5 border border-border/80 rounded-md px-2.5 py-1 bg-background/50 text-xs shadow-sm">
            <Filter className="h-3 w-3 text-muted-foreground" />
            <select
              value={selectedProjectId}
              onChange={(e) => {
                setSelectedProjectId(e.target.value)
                setPage(1)
              }}
              className="bg-transparent focus:outline-none font-medium text-foreground cursor-pointer text-xs pr-1"
            >
              <option value="" className="bg-card text-foreground font-semibold">All Projects</option>
              {projects.map((p) => (
                <option key={p.id} value={p.id} className="bg-card text-foreground">{p.name}</option>
              ))}
            </select>
          </div>

          <Button
            onClick={handleOpenUpload}
            className="gap-1.5"
            size="sm"
            disabled={!selectedProjectId}
            title={!selectedProjectId ? 'Select a specific project to upload assets' : undefined}
          >
            <UploadCloud className="h-3.5 w-3.5" />
            <span>Upload</span>
          </Button>
        </div>
      </div>

      {/* Selected Project Usage & Reconciliation Summary */}
      {activeProject && (
        <div className="p-3 rounded-lg border border-border/80 bg-card/60 flex flex-wrap items-center justify-between gap-3 text-xs">
          <div className="flex flex-wrap items-center gap-3">
            <span className="flex items-center gap-1.5 font-mono">
              <HardDrive className="h-3.5 w-3.5 text-primary" />
              <span>Used: <strong>{formatBytes(activeProject.storage_used_bytes || 0)}</strong></span>
              {activeProject.storage_limit_bytes && activeProject.storage_limit_bytes > 0 && (
                <span className="text-muted-foreground">/ {formatBytes(activeProject.storage_limit_bytes)}</span>
              )}
            </span>
            {activeProject.reconciliation_status && (
              <Badge variant={activeProject.reconciliation_status === 'completed' ? 'success' : 'warning'} className="text-[10px] font-mono">
                Reconciliation: {activeProject.reconciliation_status}
              </Badge>
            )}
            {(activeProject.unresolved_objects_count || 0) > 0 && (
              <span className="flex items-center gap-1 text-amber-400 font-mono text-[11px]">
                <AlertTriangle className="h-3.5 w-3.5" />
                {activeProject.unresolved_objects_count} unresolved object(s)
              </span>
            )}
          </div>
          <Button size="sm" variant="outline" onClick={handleRecalculateStorage} disabled={recalculating} className="h-7 text-[11px] gap-1">
            <RefreshCw className={`h-3 w-3 ${recalculating ? 'animate-spin' : ''}`} />
            <span>Recalculate Storage</span>
          </Button>
        </div>
      )}

      {selectedFileIds.size > 0 && (
        <div className="sticky top-16 z-20 p-3 rounded-xl bg-[#0f1011]/90 border border-primary/30 backdrop-blur-xl shadow-2xl flex items-center justify-between gap-4">
          <button onClick={toggleSelectAll} className="flex items-center gap-1.5 text-xs text-foreground font-medium">
            {selectedFileIds.size === files.length ? <CheckSquare className="h-4 w-4 text-primary" /> : <Square className="h-4 w-4 text-muted-foreground" />}
            <span>{selectedFileIds.size} selected</span>
          </button>
          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" onClick={() => setSelectedFileIds(new Set())} className="text-xs h-7">Deselect All</Button>
            <Button variant="destructive" size="sm" onClick={() => setIsBatchDeleteOpen(true)} className="text-xs h-7 gap-1">
              <Trash2 className="h-3.5 w-3.5" />
              <span>Delete Selected ({selectedFileIds.size})</span>
            </Button>
          </div>
        </div>
      )}

      {loading ? (
        <div className="py-20 text-center text-xs text-muted-foreground flex items-center justify-center gap-2 font-mono">
          <span className="h-2 w-2 rounded-full bg-primary animate-pulse" />
          Loading media gallery...
        </div>
      ) : files.length === 0 ? (
        <Card className="p-12 text-center border-dashed border-border/80 bg-transparent text-muted-foreground text-xs">
          <div className="h-10 w-10 rounded-lg bg-primary/10 text-primary flex items-center justify-center mx-auto mb-3 border border-primary/20">
            <ImageIcon className="h-5 w-5" />
          </div>
          <p className="font-semibold text-foreground text-sm">No files found</p>
          <p className="text-xs text-muted-foreground mt-1 mb-4">
            {selectedProjectId ? `Upload an asset to "${activeProject?.name}".` : 'Select a specific project from the filter to upload.'}
          </p>
          {selectedProjectId && <Button onClick={handleOpenUpload} size="sm">Upload Object</Button>}
        </Card>
      ) : (
        <div className="space-y-4">
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
            {files.map((file) => {
              const isImg = file.mime_type.startsWith('image/') || /\.(svg|webp|avif|png|jpe?g|gif|bmp|tiff?)$/i.test(file.filename)
              const fullUrl = file.url ? absoluteUrl(file.url) : null
              const urls = previewUrls(file, projects.find((project) => project.id === file.project_id))
              const isSelected = selectedFileIds.has(file.id)
              const totalBytes = file.storage?.total_bytes ?? file.size

              return (
                <Card
                  key={file.id}
                  className={`overflow-hidden flex flex-col justify-between group transition-all duration-200 ${
                    isSelected ? 'border-primary ring-1 ring-primary/40 bg-primary/5' : 'hover:border-border'
                  }`}
                >
                  <div className="aspect-video bg-muted/40 relative flex items-center justify-center border-b border-border/50 overflow-hidden">
                    <button
                      type="button"
                      onClick={() => toggleSelectFile(file.id)}
                      className="absolute top-2 left-2 z-10 p-1 rounded-md bg-black/60 backdrop-blur-md text-white hover:text-primary"
                    >
                      {isSelected ? <CheckSquare className="h-4 w-4 text-primary" /> : <Square className="h-4 w-4 text-white/70" />}
                    </button>

                    {isImg ? (
                      <ImagePreview
                        key={urls.join('|')}
                        urls={urls}
                        alt={file.filename}
                        className="w-full h-full object-contain p-2 transition-transform duration-200 group-hover:scale-105 cursor-pointer"
                        onClick={() => setLightboxFile(file)}
                      />
                    ) : (
                      <FileText className="h-10 w-10 text-muted-foreground/60" />
                    )}

                    <div className="absolute top-2 right-2 flex items-center gap-1 opacity-0 group-hover:opacity-100 transition-opacity bg-black/60 p-1 rounded-md backdrop-blur-md z-10">
                      <button onClick={() => setLightboxFile(file)} className="p-1 rounded text-white hover:bg-white/20" title="Inspect Details">
                        <Maximize2 className="h-3.5 w-3.5" />
                      </button>
                      {fullUrl && file.original_exists && (
                        <a href={fullUrl} target="_blank" rel="noreferrer" className="p-1 rounded text-white hover:bg-white/20" title="Open Original">
                          <ExternalLink className="h-3.5 w-3.5" />
                        </a>
                      )}
                      <button onClick={() => setFileToDelete(file)} className="p-1 rounded text-red-400 hover:bg-white/20" title="Delete Object">
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>

                  <CardContent className="p-3 space-y-2">
                    <div className="flex items-start justify-between gap-2">
                      <p className="font-medium text-xs truncate text-foreground flex-1" title={file.filename}>
                        {file.filename}
                      </p>
                      <span className="text-[10px] font-mono text-primary font-semibold shrink-0" title="Total stored bytes (original + variants)">
                        {formatBytes(totalBytes)}
                      </span>
                    </div>

                    <div className="flex items-center justify-between text-[11px] text-muted-foreground font-mono">
                      <span className="truncate max-w-[120px]">{file.mime_type}</span>
                      {!file.original_exists && (
                        <Badge variant="warning" className="text-[9px]">
                          orig: {file.original_status}
                        </Badge>
                      )}
                    </div>

                    {Object.keys(file.variants || {}).length > 0 && (
                      <div className="pt-2 border-t border-border/60">
                        <p className="text-[10px] uppercase font-semibold text-muted-foreground mb-1 tracking-wider">
                          Variants ({Object.keys(file.variants).length})
                        </p>
                        <div className="flex flex-wrap gap-1">
                          {Object.entries(file.variants).map(([vk, vUrl]) => (
                            <a
                              key={vk}
                              href={absoluteUrl(vUrl)}
                              target="_blank"
                              rel="noreferrer"
                              className="text-[10px] font-mono bg-primary/10 text-primary border border-primary/20 px-1.5 py-0.5 rounded hover:bg-primary/20"
                            >
                              {vk}
                            </a>
                          ))}
                        </div>
                      </div>
                    )}
                  </CardContent>

                  <div className="px-3 py-1.5 bg-background/40 border-t border-border/50 text-[10px] font-mono text-muted-foreground flex justify-between">
                    <span>{formatDate(file.created_at)}</span>
                    <span>{file.id.slice(0, 8)}</span>
                  </div>
                </Card>
              )
            })}
          </div>

          <Pagination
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

      {/* Lightbox & Storage Details Modal */}
      <Dialog
        open={!!lightboxFile}
        onClose={() => setLightboxFile(null)}
        title={lightboxFile?.filename || 'Asset Inspector'}
        description={`Total: ${formatBytes(lightboxFile?.storage?.total_bytes ?? lightboxFile?.size ?? 0)} • MIME: ${lightboxFile?.mime_type || ''}`}
        className="max-w-3xl"
      >
        {lightboxFile && (
          <div className="space-y-4 pt-1">
            <div className="h-64 bg-black/60 rounded-xl border border-border/80 flex items-center justify-center p-4 overflow-hidden">
              <ImagePreview
                key={previewUrls(lightboxFile, projects.find((project) => project.id === lightboxFile.project_id)).join('|')}
                urls={previewUrls(lightboxFile, projects.find((project) => project.id === lightboxFile.project_id))}
                alt={lightboxFile.filename}
                className="max-h-full max-w-full object-contain drop-shadow-md"
              />
            </div>

            {/* Original Storage Row */}
            <div className="p-3 rounded-lg bg-background/50 border border-border/70 space-y-2">
              <div className="flex items-center justify-between text-xs">
                <span className="font-semibold uppercase text-[10px] text-muted-foreground tracking-wider">
                  Original Object ({lightboxFile.original_status})
                </span>
                <span className="font-mono text-xs text-foreground">
                  {lightboxFile.original_exists
                    ? formatBytes(lightboxFile.storage?.original_bytes ?? lightboxFile.size)
                    : '0 B (Absent)'}
                </span>
              </div>
              {lightboxFile.original_exists && lightboxFile.url ? (
                <div className="flex items-center gap-1.5">
                  <Input type="text" readOnly value={absoluteUrl(lightboxFile.url)} className="font-mono text-xs h-8 bg-background/70" />
                  <Button size="sm" variant="outline" onClick={() => copyUrlToClipboard('original', absoluteUrl(lightboxFile.url!))} className="h-8 shrink-0 gap-1 text-xs">
                    {copiedUrlKey === 'original' ? <Check className="h-3.5 w-3.5 text-emerald-400" /> : <Copy className="h-3.5 w-3.5" />}
                    <span>{copiedUrlKey === 'original' ? 'Copied' : 'Copy'}</span>
                  </Button>
                </div>
              ) : (
                <p className="text-[11px] text-amber-400">
                  Original image is unavailable ({lightboxFile.original_status}). New dynamic transforms cannot be generated for this file.
                </p>
              )}
            </div>

            {/* Individual Variants & Sizes */}
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="font-semibold uppercase text-[10px] text-muted-foreground tracking-wider">
                  Variants ({lightboxFile.variant_details?.length ?? Object.keys(lightboxFile.variants || {}).length})
                </span>
                <span className="text-[11px] font-mono text-muted-foreground">
                  Variants Subtotal: {formatBytes(lightboxFile.storage?.variants_bytes ?? 0)}
                </span>
              </div>

              <div className="space-y-2 max-h-48 overflow-y-auto pr-1">
                {(lightboxFile.variant_details || []).map((vd) => (
                  <div key={vd.name} className="flex items-center justify-between gap-2 p-2 rounded-lg bg-background/50 border border-border/70 text-xs">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="font-mono font-medium text-primary text-[11px] px-1.5 py-0.5 rounded bg-primary/10 border border-primary/20">
                        {vd.name}
                      </span>
                      <Badge variant={vd.status === 'ready' ? 'success' : vd.status === 'pending' ? 'warning' : 'destructive'} className="text-[9px]">
                        {vd.status}
                      </Badge>
                      <span className="font-mono text-[11px] text-muted-foreground">
                        {vd.bytes != null ? formatBytes(vd.bytes) : '—'}
                        {vd.width && vd.height ? ` • ${vd.width}×${vd.height}` : ''}
                        {` • ${vd.source}`}
                      </span>
                    </div>
                    {vd.url && (
                      <Button size="sm" variant="ghost" onClick={() => copyUrlToClipboard(vd.name, absoluteUrl(vd.url!))} className="h-7 px-2 text-[11px] gap-1 shrink-0">
                        {copiedUrlKey === vd.name ? <Check className="h-3 w-3 text-emerald-400" /> : <Copy className="h-3 w-3" />}
                        <span>{copiedUrlKey === vd.name ? 'Copied' : 'Copy'}</span>
                      </Button>
                    )}
                  </div>
                ))}
              </div>
            </div>

            {/* Add Dynamic Variant Form */}
            {lightboxFile.original_exists && lightboxFile.mime_type.startsWith('image/') && lightboxFile.mime_type !== 'image/svg+xml' && (
              <form onSubmit={handleGenerateDynamicVariant} className="p-3 rounded-lg border border-border/80 bg-background/40 space-y-2">
                <p className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider flex items-center gap-1">
                  <Plus className="h-3 w-3 text-primary" />
                  Generate Dynamic Variant
                </p>
                <div className="grid grid-cols-5 gap-2">
                  <Input placeholder="name" value={dynName} onChange={(e) => setDynName(e.target.value)} required className="h-7 text-xs font-mono col-span-2" />
                  <Input type="number" placeholder="W" value={dynWidth} onChange={(e) => setDynWidth(e.target.value)} className="h-7 text-xs font-mono" />
                  <Input type="number" placeholder="H" value={dynHeight} onChange={(e) => setDynHeight(e.target.value)} className="h-7 text-xs font-mono" />
                  <select value={dynFormat} onChange={(e) => setDynFormat(e.target.value)} className="h-7 text-xs font-mono bg-background border border-border/80 rounded px-1">
                    <option value="webp">webp</option>
                    <option value="jpg">jpg</option>
                    <option value="png">png</option>
                    <option value="avif">avif</option>
                  </select>
                </div>
                <div className="flex justify-end">
                  <Button type="submit" size="sm" disabled={addingDyn || !dynName.trim()} className="h-7 text-[11px]">
                    {addingDyn ? 'Queueing...' : 'Generate Variant'}
                  </Button>
                </div>
              </form>
            )}
          </div>
        )}
      </Dialog>

      <AlertDialog
        open={!!fileToDelete}
        onClose={() => setFileToDelete(null)}
        onConfirm={handleConfirmDeleteFile}
        loading={deletingFile}
        variant="destructive"
        title="Delete Media Object"
        description={`Are you sure you want to delete "${fileToDelete?.filename}"?`}
        confirmLabel="Delete Object"
      />

      <AlertDialog
        open={isBatchDeleteOpen}
        onClose={() => setIsBatchDeleteOpen(false)}
        onConfirm={handleBatchDelete}
        loading={batchDeleting}
        variant="destructive"
        title="Batch Delete Assets"
        description={`Permanently delete ${selectedFileIds.size} selected assets and all their variants?`}
        confirmLabel={batchDeleting ? 'Deleting...' : `Delete ${selectedFileIds.size} Assets`}
      />

      <Dialog
        open={isUploadOpen}
        onClose={() => setIsUploadOpen(false)}
        title={`Upload Asset - ${activeProject?.name}`}
        description="Upload a source file and generate configured or custom variants"
        className="max-w-md"
      >
        <form onSubmit={handleUploadSubmit} className="space-y-4 pt-1">
          <div className="space-y-1.5">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider block">File Attachment</label>
            <Input
              type="file"
              onChange={(e) => {
                if (e.target.files && e.target.files[0]) setSelectedFile(e.target.files[0])
              }}
              required
              disabled={uploading}
              className="h-9 py-1.5"
            />
          </div>

          {uploading && (
            <div className="space-y-1.5 p-3 rounded-lg border border-primary/30 bg-primary/5">
              <div className="flex items-center justify-between text-xs">
                <span className="font-medium text-foreground">Uploading...</span>
                <span className="font-mono text-primary font-semibold">{uploadProgress}%</span>
              </div>
              <div className="w-full h-2 rounded-full bg-secondary/80 overflow-hidden">
                <div className="h-full bg-primary transition-all duration-150 rounded-full" style={{ width: `${uploadProgress}%` }} />
              </div>
            </div>
          )}

          {(selectedFile?.type.startsWith('image/') || (selectedFile && /\.(svg|webp|avif|png|jpe?g|gif|bmp|tiff?)$/i.test(selectedFile.name))) && activeProject?.settings.variants && (
            <div className="space-y-2 p-3 rounded-lg border border-border/80 bg-background/40">
              <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider block">Preset Variants</label>
              <div className="space-y-1.5 pt-0.5">
                {Object.keys(activeProject.settings.variants).map((vName) => (
                  <div
                    key={vName}
                    onClick={() => {
                      if (uploading) return
                      setSelectedVariants((prev) => ({ ...prev, [vName]: !prev[vName] }))
                    }}
                    className="flex items-center gap-2 text-xs font-mono cursor-pointer select-none"
                  >
                    {selectedVariants[vName] ? <CheckSquare className="h-3.5 w-3.5 text-primary" /> : <Square className="h-3.5 w-3.5 text-muted-foreground" />}
                    <span className="text-foreground">{vName}</span>
                  </div>
                ))}
              </div>
              <div className="pt-2 border-t border-border/50 space-y-1">
                <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider block">
                  Custom Variants JSON (Optional)
                </label>
                <textarea
                  value={customVariantsJson}
                  onChange={(e) => setCustomVariantsJson(e.target.value)}
                  placeholder='{"hero":{"width":800,"format":"webp","quality":80}}'
                  rows={2}
                  className="w-full text-xs font-mono bg-background border border-border/80 rounded-md p-2 text-foreground"
                />
              </div>
            </div>
          )}

          <div className="pt-2 flex justify-end gap-2 border-t border-border/40">
            <Button type="button" variant="outline" size="sm" onClick={() => setIsUploadOpen(false)} disabled={uploading}>Cancel</Button>
            <Button type="submit" size="sm" disabled={uploading || !selectedFile}>
              {uploading ? `Uploading (${uploadProgress}%)` : 'Upload Asset'}
            </Button>
          </div>
        </form>
      </Dialog>
    </div>
  )
}
