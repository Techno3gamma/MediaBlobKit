import React, { useState, useEffect, useCallback } from 'react'
import { api, API_BASE_URL } from '@/api/client'
import type { FileItem, Project, PaginatedResponse, VariantConfig } from '@/types/api'
import { formatDate, formatBytes } from '@/lib/utils'
import { useToast } from '@/context/ToastContext'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Card, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { Skeleton } from '@/components/ui/skeleton'
import { Separator } from '@/components/ui/separator'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
  SheetFooter,
} from '@/components/ui/sheet'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { ConfirmAlertDialog } from '@/components/ConfirmAlertDialog'
import { Pagination } from '@/components/ui/pagination'
import { ActionTooltip } from '@/components/ui/tooltip'
import {
  RiUploadCloud2Line,
  RiFileTextLine,
  RiExternalLinkLine,
  RiDeleteBin6Line,
  RiFilter3Line,
  RiCheckboxFill,
  RiCheckboxBlankLine,
  RiImage2Line,
  RiExpandDiagonalLine,
  RiFileCopyLine,
  RiCheckLine,
  RiRefreshLine,
  RiHardDrive2Fill,
  RiAlertFill,
  RiAddLine,
  RiLayoutGridLine,
  RiListCheck2,
} from '@remixicon/react'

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
    return <RiImage2Line className="h-9 w-9 text-muted-foreground/50" aria-label={`Preview unavailable for ${alt}`} />
  }
  return <img src={urls[index]} alt={alt} className={className} loading="lazy" onClick={onClick} onError={() => setIndex((current) => current + 1)} />
}

export const MediaManager: React.FC = () => {
  const { toast } = useToast()
  const [files, setFiles] = useState<FileItem[]>([])
  const [projects, setProjects] = useState<Project[]>([])
  const [selectedProjectId, setSelectedProjectId] = useState<string>('')
  const [viewMode, setViewMode] = useState<'grid' | 'table'>('grid')
  const [loading, setLoading] = useState(true)

  const [page, setPage] = useState(1)
  const [pageSize, setPageSize] = useState(20)
  const [totalItems, setTotalItems] = useState(0)
  const [totalPages, setTotalPages] = useState(1)

  // Upload Sheet State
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

  // Inspector Sheet State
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
      if (lightboxFile?.id === fileToDelete.id) {
        setLightboxFile(null)
      }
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
    <div className="mbk-page-enter flex-1 flex flex-col gap-6">
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-4 border-b border-border">
        <div>
          <h1 className="font-display text-3xl sm:text-[34px] font-medium tracking-tight text-foreground">
            Media Gallery
          </h1>
          <p className="text-sm text-muted-foreground mt-1">
            Inspect stored objects, copy delivery URLs, and upload source files.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2 self-start sm:self-auto">
          <div className="flex items-center gap-2 border border-input rounded-lg px-3 h-9 bg-background text-sm">
            <RiFilter3Line className="h-3.5 w-3.5 text-muted-foreground" />
            <select
              aria-label="Filter by project"
              value={selectedProjectId}
              onChange={(e) => {
                setSelectedProjectId(e.target.value)
                setPage(1)
              }}
              className="bg-transparent focus:outline-none font-medium text-foreground cursor-pointer text-sm pr-1"
            >
              <option value="" className="bg-card text-foreground">All Projects</option>
              {projects.map((p) => (
                <option key={p.id} value={p.id} className="bg-card text-foreground">{p.name}</option>
              ))}
            </select>
          </div>

          <div className="inline-flex items-center rounded-lg border border-input bg-background p-0.5 h-9">
            <ActionTooltip label="Grid View" side="bottom">
              <Button
                variant={viewMode === 'grid' ? 'secondary' : 'ghost'}
                size="icon-sm"
                onClick={() => setViewMode('grid')}
                aria-label="Grid View"
              >
                <RiLayoutGridLine className="h-4 w-4" />
              </Button>
            </ActionTooltip>
            <ActionTooltip label="Table View" side="bottom">
              <Button
                variant={viewMode === 'table' ? 'secondary' : 'ghost'}
                size="icon-sm"
                onClick={() => setViewMode('table')}
                aria-label="Table View"
              >
                <RiListCheck2 className="h-4 w-4" />
              </Button>
            </ActionTooltip>
          </div>

          <ActionTooltip
            label={!selectedProjectId ? 'Select a specific project to upload assets' : 'Upload Asset'}
            side="bottom"
          >
            <span className="inline-flex">
              <Button
                onClick={handleOpenUpload}
                size="icon-lg"
                disabled={!selectedProjectId}
                aria-label="Upload Asset"
              >
                <RiUploadCloud2Line className="h-4 w-4" />
              </Button>
            </span>
          </ActionTooltip>
        </div>
      </div>

      {/* Selected Project Usage & Reconciliation Summary */}
      {activeProject && (
        <div className="px-4 py-3 rounded-xl border border-border bg-card flex flex-wrap items-center justify-between gap-3 text-sm">
          <div className="flex flex-wrap items-center gap-4">
            <span className="flex items-center gap-2 font-mono tabular-nums">
              <RiHardDrive2Fill className="h-4 w-4 text-muted-foreground" />
              <span>Used: <strong className="text-foreground">{formatBytes(activeProject.storage_used_bytes || 0)}</strong></span>
              {activeProject.storage_limit_bytes && activeProject.storage_limit_bytes > 0 && (
                <span className="text-muted-foreground">/ {formatBytes(activeProject.storage_limit_bytes)}</span>
              )}
            </span>
            {activeProject.reconciliation_status && activeProject.reconciliation_status !== 'completed' && (
              <span className="text-xs font-mono text-amber-600 dark:text-amber-400">
                Reconciliation: {activeProject.reconciliation_status}
              </span>
            )}
            {(activeProject.unresolved_objects_count || 0) > 0 && (
              <span className="flex items-center gap-1.5 text-amber-600 dark:text-amber-400 font-mono text-xs">
                <RiAlertFill className="h-3.5 w-3.5" />
                {activeProject.unresolved_objects_count} unresolved object(s)
              </span>
            )}
          </div>
          <ActionTooltip label="Recalculate Storage" side="left">
            <Button
              size="icon-sm"
              variant="outline"
              onClick={handleRecalculateStorage}
              disabled={recalculating}
              aria-label="Recalculate Storage"
            >
              <RiRefreshLine className={`h-3.5 w-3.5 ${recalculating ? 'motion-safe:animate-spin' : ''}`} />
            </Button>
          </ActionTooltip>
        </div>
      )}

      {selectedFileIds.size > 0 && (
        <div className="sticky top-2 z-20 px-4 py-2.5 rounded-lg bg-card border border-border shadow-sm flex items-center justify-between gap-4">
          <button onClick={toggleSelectAll} className="flex items-center gap-2 text-xs text-foreground font-medium">
            {selectedFileIds.size === files.length ? <RiCheckboxFill className="h-4 w-4 text-foreground" /> : <RiCheckboxBlankLine className="h-4 w-4 text-muted-foreground" />}
            <span className="font-mono tabular-nums">{selectedFileIds.size} selected</span>
          </button>
          <div className="flex items-center gap-2">
            <Button variant="outline" size="xs" onClick={() => setSelectedFileIds(new Set())}>Deselect All</Button>
            <Button variant="destructive" size="xs" onClick={() => setIsBatchDeleteOpen(true)} className="gap-1">
              <RiDeleteBin6Line className="h-3 w-3" />
              <span>Delete ({selectedFileIds.size})</span>
            </Button>
          </div>
        </div>
      )}

      {loading ? (
        <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
          {[1, 2, 3, 4].map((i) => (
            <Skeleton key={i} className="h-64 w-full rounded-lg" />
          ))}
        </div>
      ) : files.length === 0 ? (
        <Card className="p-12 text-center border-dashed shadow-none text-muted-foreground text-xs">
          <div className="h-10 w-10 rounded-md bg-muted text-foreground flex items-center justify-center mx-auto mb-3 border border-border">
            <RiImage2Line className="h-5 w-5" />
          </div>
          <p className="font-semibold text-foreground text-sm">No files found</p>
          <p className="text-xs text-muted-foreground mt-1 mb-4">
            {selectedProjectId ? `Upload an asset to "${activeProject?.name}".` : 'Select a specific project from the filter to upload.'}
          </p>
          {selectedProjectId && <Button onClick={handleOpenUpload} size="sm">Upload Object</Button>}
        </Card>
      ) : viewMode === 'grid' ? (
        <div className="flex-1 flex flex-col gap-4">
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
            {files.map((file) => {
              const isImg = file.mime_type.startsWith('image/') || /\.(svg|webp|avif|png|jpe?g|gif|bmp|tiff?)$/i.test(file.filename)
              const fullUrl = file.url ? absoluteUrl(file.url) : null
              const urls = previewUrls(file, projects.find((project) => project.id === file.project_id))
              const isSelected = selectedFileIds.has(file.id)
              const totalBytes = file.storage?.total_bytes ?? file.size

              const variantCount = Object.keys(file.variants || {}).length

              return (
                <Card
                  key={file.id}
                  className={`mbk-card-interactive p-0 gap-0 overflow-hidden flex flex-col justify-between group ${
                    isSelected ? 'border-foreground ring-1 ring-foreground/20' : 'hover:border-foreground/30'
                  }`}
                >
                  <div className="aspect-video bg-muted/40 relative flex items-center justify-center border-b border-border overflow-hidden">
                    <button
                      type="button"
                      onClick={() => toggleSelectFile(file.id)}
                      className={`absolute top-2 left-2 z-10 p-1 rounded-md border border-border/60 bg-background/90 text-foreground backdrop-blur-xs transition-opacity duration-150 ${
                        isSelected
                          ? 'opacity-100'
                          : 'opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100'
                      }`}
                      aria-label={`Select ${file.filename}`}
                    >
                      {isSelected ? <RiCheckboxFill className="h-3.5 w-3.5" /> : <RiCheckboxBlankLine className="h-3.5 w-3.5 text-muted-foreground" />}
                    </button>

                    {isImg ? (
                      <ImagePreview
                        key={urls.join('|')}
                        urls={urls}
                        alt={file.filename}
                        className="w-full h-full object-contain p-2 transition-transform duration-200 group-hover:scale-[1.02] cursor-pointer"
                        onClick={() => setLightboxFile(file)}
                      />
                    ) : (
                      <RiFileTextLine className="h-9 w-9 text-muted-foreground/60 cursor-pointer" onClick={() => setLightboxFile(file)} />
                    )}

                    <div className="absolute top-2 right-2 flex items-center gap-0.5 opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100 transition-opacity duration-150 bg-background/90 backdrop-blur-xs border border-border p-0.5 rounded-md z-10">
                      <ActionTooltip label="Inspect Details" side="top">
                        <Button variant="ghost" size="icon-xs" onClick={() => setLightboxFile(file)} aria-label={`Inspect ${file.filename}`}>
                          <RiExpandDiagonalLine className="h-3 w-3" />
                        </Button>
                      </ActionTooltip>
                      {fullUrl && file.original_exists && (
                        <ActionTooltip label="Open Original" side="top">
                          <Button variant="ghost" size="icon-xs" asChild aria-label={`Open original ${file.filename}`}>
                            <a href={fullUrl} target="_blank" rel="noreferrer">
                              <RiExternalLinkLine className="h-3 w-3" />
                            </a>
                          </Button>
                        </ActionTooltip>
                      )}
                      <ActionTooltip label="Delete Object" side="top">
                        <Button
                          variant="ghost"
                          size="icon-xs"
                          onClick={() => setFileToDelete(file)}
                          className="text-muted-foreground hover:text-destructive"
                          aria-label={`Delete ${file.filename}`}
                        >
                          <RiDeleteBin6Line className="h-3 w-3" />
                        </Button>
                      </ActionTooltip>
                    </div>
                  </div>

                  <CardContent className="p-3.5 space-y-1">
                    <div className="flex items-center justify-between gap-2">
                      <ActionTooltip label={file.filename} side="top">
                        <button
                          type="button"
                          onClick={() => setLightboxFile(file)}
                          className="font-medium text-sm truncate text-foreground flex-1 text-left hover:underline"
                        >
                          {file.filename}
                        </button>
                      </ActionTooltip>
                      <ActionTooltip label="Total stored bytes (original + variants)" side="top">
                        <span className="text-xs font-mono text-muted-foreground shrink-0 tabular-nums cursor-help">
                          {formatBytes(totalBytes)}
                        </span>
                      </ActionTooltip>
                    </div>

                    <div className="flex items-center justify-between gap-2 text-xs text-muted-foreground font-mono">
                      <span className="truncate">{file.mime_type}</span>
                      <span className="shrink-0 tabular-nums">
                        {!file.original_exists ? (
                          <span className="text-amber-600 dark:text-amber-400">
                            orig: {file.original_status}
                          </span>
                        ) : variantCount > 0 ? (
                          `${variantCount} ${variantCount === 1 ? 'variant' : 'variants'}`
                        ) : null}
                      </span>
                    </div>
                  </CardContent>
                </Card>
              )
            })}
          </div>

          <Pagination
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
      ) : (
        <div className="flex-1 flex flex-col gap-4">
          <div className="rounded-xl border border-border bg-card overflow-hidden">
            <Table>
              <TableHeader>
                <TableRow className="bg-muted/40">
                  <TableHead className="w-12 pl-4">
                    <button type="button" onClick={toggleSelectAll} aria-label="Select all files">
                      {selectedFileIds.size === files.length ? (
                        <RiCheckboxFill className="h-4 w-4 text-foreground" />
                      ) : (
                        <RiCheckboxBlankLine className="h-4 w-4 text-muted-foreground" />
                      )}
                    </button>
                  </TableHead>
                  <TableHead className="text-xs">Filename</TableHead>
                  <TableHead className="text-xs">MIME</TableHead>
                  <TableHead className="text-xs">Variants</TableHead>
                  <TableHead className="text-xs">Size</TableHead>
                  <TableHead className="text-xs">Created</TableHead>
                  <TableHead className="text-right text-xs pr-4">Actions</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {files.map((file) => {
                  const isSelected = selectedFileIds.has(file.id)
                  const totalBytes = file.storage?.total_bytes ?? file.size
                  return (
                    <TableRow key={file.id}>
                      <TableCell className="pl-4">
                        <button type="button" onClick={() => toggleSelectFile(file.id)} aria-label={`Select ${file.filename}`}>
                          {isSelected ? (
                            <RiCheckboxFill className="h-4 w-4 text-foreground" />
                          ) : (
                            <RiCheckboxBlankLine className="h-4 w-4 text-muted-foreground" />
                          )}
                        </button>
                      </TableCell>
                      <TableCell className="font-medium text-xs max-w-[220px] truncate">
                        <button type="button" onClick={() => setLightboxFile(file)} className="hover:underline text-left truncate">
                          {file.filename}
                        </button>
                      </TableCell>
                      <TableCell className="font-mono text-xs text-muted-foreground">{file.mime_type}</TableCell>
                      <TableCell className="font-mono text-xs tabular-nums">{Object.keys(file.variants || {}).length}</TableCell>
                      <TableCell className="font-mono text-xs tabular-nums">{formatBytes(totalBytes)}</TableCell>
                      <TableCell className="text-xs text-muted-foreground tabular-nums">{formatDate(file.created_at)}</TableCell>
                      <TableCell className="text-right pr-4">
                        <div className="flex items-center justify-end gap-1">
                          <ActionTooltip label="Inspect Details" side="top">
                            <Button
                              variant="ghost"
                              size="icon-xs"
                              onClick={() => setLightboxFile(file)}
                              aria-label={`Inspect ${file.filename}`}
                            >
                              <RiExpandDiagonalLine className="h-3.5 w-3.5" />
                            </Button>
                          </ActionTooltip>
                          <ActionTooltip label="Delete Object" side="top">
                            <Button
                              variant="ghost"
                              size="icon-xs"
                              onClick={() => setFileToDelete(file)}
                              className="text-muted-foreground hover:text-destructive"
                              aria-label={`Delete ${file.filename}`}
                            >
                              <RiDeleteBin6Line className="h-3.5 w-3.5" />
                            </Button>
                          </ActionTooltip>
                        </div>
                      </TableCell>
                    </TableRow>
                  )
                })}
              </TableBody>
            </Table>
          </div>

          <Pagination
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

      {/* Asset Inspector Sheet */}
      <Sheet open={!!lightboxFile} onOpenChange={(nextOpen) => !nextOpen && setLightboxFile(null)}>
        <SheetContent side="right" className="w-full sm:max-w-2xl p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight truncate pr-6">
              {lightboxFile?.filename || 'Asset Inspector'}
            </SheetTitle>
            <SheetDescription className="text-xs font-mono tabular-nums">
              Total: {formatBytes(lightboxFile?.storage?.total_bytes ?? lightboxFile?.size ?? 0)} · MIME: {lightboxFile?.mime_type || ''}
            </SheetDescription>
          </SheetHeader>

          {lightboxFile && (
            <div className="flex-1 overflow-y-auto px-6 py-5 space-y-5">
              <div className="h-64 bg-muted/40 rounded-md border border-border flex items-center justify-center p-4 overflow-hidden">
                <ImagePreview
                  key={previewUrls(lightboxFile, projects.find((project) => project.id === lightboxFile.project_id)).join('|')}
                  urls={previewUrls(lightboxFile, projects.find((project) => project.id === lightboxFile.project_id))}
                  alt={lightboxFile.filename}
                  className="max-h-full max-w-full object-contain"
                />
              </div>

              {/* Original Storage Row */}
              <div className="pb-4 border-b border-border space-y-2.5">
                <div className="flex items-center justify-between text-xs">
                  <span className="font-medium text-muted-foreground">
                    Original object ({lightboxFile.original_status})
                  </span>
                  <span className="font-mono text-xs text-foreground tabular-nums">
                    {lightboxFile.original_exists
                      ? formatBytes(lightboxFile.storage?.original_bytes ?? lightboxFile.size)
                      : '0 B (Absent)'}
                  </span>
                </div>
                {lightboxFile.original_exists && lightboxFile.url ? (
                  <div className="flex items-center gap-2">
                    <Input type="text" readOnly value={absoluteUrl(lightboxFile.url)} className="font-mono text-xs h-8" />
                    <ActionTooltip label={copiedUrlKey === 'original' ? 'Copied' : 'Copy Original URL'} side="top">
                      <Button
                        size="icon-sm"
                        variant="outline"
                        onClick={() => copyUrlToClipboard('original', absoluteUrl(lightboxFile.url!))}
                        aria-label="Copy Original URL"
                        className="h-8 w-8 shrink-0"
                      >
                        {copiedUrlKey === 'original' ? <RiCheckLine className="h-3.5 w-3.5 text-emerald-500" /> : <RiFileCopyLine className="h-3.5 w-3.5" />}
                      </Button>
                    </ActionTooltip>
                  </div>
                ) : (
                  <p className="text-xs text-amber-600 dark:text-amber-400">
                    Original image is unavailable ({lightboxFile.original_status}). New dynamic transforms cannot be generated for this file.
                  </p>
                )}
              </div>

              {/* Individual Variants & Sizes */}
              <div className="space-y-2.5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-medium text-muted-foreground">
                    Variants ({lightboxFile.variant_details?.length ?? Object.keys(lightboxFile.variants || {}).length})
                  </span>
                  <span className="text-xs font-mono text-muted-foreground tabular-nums">
                    Subtotal: {formatBytes(lightboxFile.storage?.variants_bytes ?? 0)}
                  </span>
                </div>

                <div className="rounded-md border border-border divide-y divide-border">
                  {(lightboxFile.variant_details || []).map((vd) => (
                    <div key={vd.name} className="flex items-center justify-between gap-2 px-3 py-2.5 text-xs">
                      <div className="flex items-center gap-2 min-w-0">
                        <span className="font-mono font-medium text-foreground text-[11px] px-1.5 py-0.5 rounded bg-muted border border-border">
                          {vd.name}
                        </span>
                        <Badge variant={vd.status === 'ready' ? 'success' : vd.status === 'pending' ? 'warning' : 'destructive'} className="text-[10px]">
                          {vd.status}
                        </Badge>
                        <span className="font-mono text-xs text-muted-foreground tabular-nums truncate">
                          {vd.bytes != null ? formatBytes(vd.bytes) : '-'}
                          {vd.width && vd.height ? ` / ${vd.width}×${vd.height}` : ''}
                          {` / ${vd.source}`}
                        </span>
                      </div>
                      {vd.url && (
                        <ActionTooltip label={copiedUrlKey === vd.name ? 'Copied' : `Copy ${vd.name} URL`} side="left">
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            onClick={() => copyUrlToClipboard(vd.name, absoluteUrl(vd.url!))}
                            aria-label={`Copy ${vd.name} URL`}
                            className="shrink-0"
                          >
                            {copiedUrlKey === vd.name ? <RiCheckLine className="h-3.5 w-3.5 text-emerald-500" /> : <RiFileCopyLine className="h-3.5 w-3.5" />}
                          </Button>
                        </ActionTooltip>
                      )}
                    </div>
                  ))}
                </div>
              </div>

              {/* Add Dynamic Variant Form */}
              {lightboxFile.original_exists && lightboxFile.mime_type.startsWith('image/') && lightboxFile.mime_type !== 'image/svg+xml' && (
                <>
                  <Separator />
                  <form onSubmit={handleGenerateDynamicVariant} className="p-3.5 rounded-md border border-border bg-muted/30 space-y-2.5">
                    <p className="text-[11px] font-medium uppercase text-muted-foreground tracking-wider flex items-center gap-1">
                      <RiAddLine className="h-3 w-3" />
                      Generate Dynamic Variant
                    </p>
                    <div className="grid grid-cols-5 gap-2">
                      <Input placeholder="name" value={dynName} onChange={(e) => setDynName(e.target.value)} required className="h-8 text-xs font-mono col-span-2" />
                      <Input type="number" placeholder="W" value={dynWidth} onChange={(e) => setDynWidth(e.target.value)} className="h-8 text-xs font-mono" />
                      <Input type="number" placeholder="H" value={dynHeight} onChange={(e) => setDynHeight(e.target.value)} className="h-8 text-xs font-mono" />
                      <select aria-label="Dynamic variant format" value={dynFormat} onChange={(e) => setDynFormat(e.target.value)} className="h-8 text-xs font-mono bg-background border border-input rounded-lg px-1.5">
                        <option value="webp">webp</option>
                        <option value="jpg">jpg</option>
                        <option value="png">png</option>
                        <option value="avif">avif</option>
                      </select>
                    </div>
                    <div className="flex justify-end">
                      <Button type="submit" size="xs" disabled={addingDyn || !dynName.trim()}>
                        {addingDyn ? 'Queueing...' : 'Generate Variant'}
                      </Button>
                    </div>
                  </form>
                </>
              )}
            </div>
          )}

          {lightboxFile && (
            <SheetFooter className="border-t border-border bg-muted/30 px-6 py-3.5 flex-row justify-between gap-2">
              <ActionTooltip label="Delete Object" side="top">
                <Button
                  variant="destructive"
                  size="icon-sm"
                  onClick={() => setFileToDelete(lightboxFile)}
                  aria-label={`Delete ${lightboxFile.filename}`}
                >
                  <RiDeleteBin6Line className="h-3.5 w-3.5" />
                </Button>
              </ActionTooltip>
              <Button variant="outline" size="sm" onClick={() => setLightboxFile(null)}>
                Close
              </Button>
            </SheetFooter>
          )}
        </SheetContent>
      </Sheet>

      <ConfirmAlertDialog
        open={!!fileToDelete}
        onClose={() => setFileToDelete(null)}
        onConfirm={handleConfirmDeleteFile}
        loading={deletingFile}
        variant="destructive"
        title="Delete Media Object"
        description={`Are you sure you want to delete "${fileToDelete?.filename}"?`}
        confirmText="Delete Object"
      />

      <ConfirmAlertDialog
        open={isBatchDeleteOpen}
        onClose={() => setIsBatchDeleteOpen(false)}
        onConfirm={handleBatchDelete}
        loading={batchDeleting}
        variant="destructive"
        title="Batch Delete Assets"
        description={`Permanently delete ${selectedFileIds.size} selected assets and all their variants?`}
        confirmText={batchDeleting ? 'Deleting...' : `Delete ${selectedFileIds.size} Assets`}
      />

      {/* Upload Asset Sheet */}
      <Sheet open={isUploadOpen} onOpenChange={(nextOpen) => !nextOpen && !uploading && setIsUploadOpen(false)}>
        <SheetContent side="right" className="w-full sm:max-w-md p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight">
              Upload Asset
            </SheetTitle>
            <SheetDescription className="text-sm">
              Upload a source file to {activeProject?.name} and generate configured or custom variants.
            </SheetDescription>
          </SheetHeader>

          <form onSubmit={handleUploadSubmit} className="flex flex-1 flex-col min-h-0">
            <div className="flex-1 overflow-y-auto px-6 py-5 space-y-4">
              <div className="space-y-1.5">
                <Label htmlFor="upload-file-input" className="text-xs">File Attachment</Label>
                <Input
                  id="upload-file-input"
                  type="file"
                  onChange={(e) => {
                    if (e.target.files && e.target.files[0]) setSelectedFile(e.target.files[0])
                  }}
                  required
                  disabled={uploading}
                  className="h-9 py-1.5 text-xs"
                />
              </div>

              {uploading && (
                <div className="space-y-1.5 p-3 rounded-md border border-border bg-muted/40">
                  <div className="flex items-center justify-between text-xs">
                    <span className="font-medium text-foreground">Uploading...</span>
                    <span className="font-mono text-foreground font-semibold tabular-nums">{uploadProgress}%</span>
                  </div>
                  <div className="w-full h-1.5 rounded-full bg-secondary overflow-hidden">
                    <div className="h-full bg-emerald-500 transition-all duration-150 rounded-full" style={{ width: `${uploadProgress}%` }} />
                  </div>
                </div>
              )}

              {(selectedFile?.type.startsWith('image/') || (selectedFile && /\.(svg|webp|avif|png|jpe?g|gif|bmp|tiff?)$/i.test(selectedFile.name))) && activeProject?.settings.variants && (
                <div className="space-y-3 p-3.5 rounded-md border border-border bg-card">
                  <Label className="text-xs">Preset Variants</Label>
                  <div className="space-y-1.5">
                    {Object.keys(activeProject.settings.variants).map((vName) => (
                      <div
                        key={vName}
                        onClick={() => {
                          if (uploading) return
                          setSelectedVariants((prev) => ({ ...prev, [vName]: !prev[vName] }))
                        }}
                        className="flex items-center gap-2 text-xs font-mono cursor-pointer select-none"
                      >
                        {selectedVariants[vName] ? <RiCheckboxFill className="h-3.5 w-3.5 text-foreground" /> : <RiCheckboxBlankLine className="h-3.5 w-3.5 text-muted-foreground" />}
                        <span className="text-foreground">{vName}</span>
                      </div>
                    ))}
                  </div>
                  <Separator />
                  <div className="space-y-1.5">
                    <Label htmlFor="upload-custom-variants" className="text-xs">
                      Custom Variants JSON (Optional)
                    </Label>
                    <textarea
                      id="upload-custom-variants"
                      value={customVariantsJson}
                      onChange={(e) => setCustomVariantsJson(e.target.value)}
                      placeholder='{"hero":{"width":800,"format":"webp","quality":80}}'
                      rows={3}
                      className="w-full text-xs font-mono bg-background border border-input rounded-md p-2.5 text-foreground focus:outline-none focus:ring-1 focus:ring-ring"
                    />
                  </div>
                </div>
              )}
            </div>

            <SheetFooter className="border-t border-border bg-muted/30 px-6 py-3.5 flex-row justify-end gap-2">
              <Button type="button" variant="outline" size="sm" onClick={() => setIsUploadOpen(false)} disabled={uploading}>
                Cancel
              </Button>
              <Button type="submit" size="sm" disabled={uploading || !selectedFile}>
                {uploading ? `Uploading (${uploadProgress}%)` : 'Upload Asset'}
              </Button>
            </SheetFooter>
          </form>
        </SheetContent>
      </Sheet>
    </div>
  )
}
