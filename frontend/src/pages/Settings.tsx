import React, { useState, useEffect, useCallback } from 'react'
import { api } from '@/api/client'
import type { StorageBucket, BucketGrant } from '@/types/api'
import { useToast } from '@/context/ToastContext'
import { Card, CardHeader, CardTitle, CardDescription, CardContent, CardFooter } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { ActionTooltip } from '@/components/ui/tooltip'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
} from '@/components/ui/sheet'
import { ConfirmAlertDialog } from '@/components/ConfirmAlertDialog'
import { BucketFormSheet } from '@/components/BucketFormSheet'
import {
  RiDatabase2Fill,
  RiAddLine,
  RiRefreshLine,
  RiDeleteBin6Line,
  RiPencilLine,
  RiGroupLine,
  RiCheckboxCircleFill,
  RiErrorWarningFill,
  RiLock2Fill,
  RiGlobalLine,
} from '@remixicon/react'

export const SettingsPage: React.FC = () => {
  const { toast } = useToast()
  const [buckets, setBuckets] = useState<StorageBucket[]>([])
  const [loading, setLoading] = useState(true)
  const [isFormOpen, setIsFormOpen] = useState(false)
  const [editingBucket, setEditingBucket] = useState<StorageBucket | null>(null)
  const [checkingId, setCheckingId] = useState<string | null>(null)
  const [bucketToDelete, setBucketToDelete] = useState<StorageBucket | null>(null)
  const [deleting, setDeleting] = useState(false)

  // Grants Sheet
  const [grantsBucket, setGrantsBucket] = useState<StorageBucket | null>(null)
  const [grants, setGrants] = useState<BucketGrant[]>([])
  const [grantUsername, setGrantUsername] = useState('')
  const [addingGrant, setAddingGrant] = useState(false)

  const fetchBuckets = useCallback(async () => {
    setLoading(true)
    try {
      const res = await api.get<StorageBucket[]>('/buckets')
      setBuckets(res.data)
    } catch {
      toast({
        title: 'Load Failed',
        description: 'Could not load storage buckets.',
        variant: 'destructive',
      })
    } finally {
      setLoading(false)
    }
  }, [toast])

  useEffect(() => {
    fetchBuckets()
  }, [fetchBuckets])

  const handleCheckConnection = async (bucket: StorageBucket) => {
    setCheckingId(bucket.id)
    try {
      const res = await api.post<StorageBucket>(`/buckets/${bucket.id}/check`)
      setBuckets((prev) => prev.map((b) => (b.id === bucket.id ? res.data : b)))
      toast({
        title: res.data.connection_status === 'connected' ? 'Connection Healthy' : 'Connection Error',
        description:
          res.data.connection_status === 'connected'
            ? `Bucket "${bucket.name}" responded successfully.`
            : res.data.last_error || 'Check failed.',
        variant: res.data.connection_status === 'connected' ? 'success' : 'destructive',
      })
    } catch {
      toast({
        title: 'Check Failed',
        description: 'Could not verify bucket connection.',
        variant: 'destructive',
      })
    } finally {
      setCheckingId(null)
    }
  }

  const handleDeleteBucket = async () => {
    if (!bucketToDelete) return
    setDeleting(true)
    try {
      await api.delete(`/buckets/${bucketToDelete.id}`)
      toast({
        title: 'Bucket Removed',
        description: `Storage bucket "${bucketToDelete.name}" has been deleted.`,
        variant: 'success',
      })
      setBucketToDelete(null)
      fetchBuckets()
    } catch (err: unknown) {
      let msg = 'Failed to delete storage bucket.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Delete Blocked', description: msg, variant: 'destructive' })
    } finally {
      setDeleting(false)
    }
  }

  const openGrants = async (bucket: StorageBucket) => {
    setGrantsBucket(bucket)
    setGrantUsername('')
    try {
      const res = await api.get<BucketGrant[]>(`/buckets/${bucket.id}/grants`)
      setGrants(res.data)
    } catch {
      setGrants([])
    }
  }

  const handleAddGrant = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!grantsBucket || !grantUsername.trim()) return
    setAddingGrant(true)
    try {
      await api.post(`/buckets/${grantsBucket.id}/grants`, {
        username: grantUsername.trim(),
      })
      setGrantUsername('')
      const res = await api.get<BucketGrant[]>(`/buckets/${grantsBucket.id}/grants`)
      setGrants(res.data)
      toast({
        title: 'Access Granted',
        description: `Granted bucket access to "${grantUsername.trim()}".`,
        variant: 'success',
      })
    } catch (err: unknown) {
      let msg = 'Failed to grant access.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({ title: 'Grant Failed', description: msg, variant: 'destructive' })
    } finally {
      setAddingGrant(false)
    }
  }

  const handleRevokeGrant = async (userId: string) => {
    if (!grantsBucket) return
    try {
      await api.delete(`/buckets/${grantsBucket.id}/grants/${userId}`)
      setGrants((prev) => prev.filter((g) => g.user_id !== userId))
    } catch {
      toast({ title: 'Revoke Failed', description: 'Could not revoke grant.', variant: 'destructive' })
    }
  }

  return (
    <div className="mbk-page-enter space-y-6">
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-4 border-b border-border">
        <div>
          <h1 className="font-display text-3xl sm:text-[34px] font-medium tracking-tight text-foreground">
            Storage Buckets
          </h1>
          <p className="text-sm text-muted-foreground mt-1">
            Register and verify AWS S3, MinIO, Oracle Object Storage, and S3-compatible connections.
          </p>
        </div>

        <ActionTooltip label="Add Storage Bucket" side="bottom">
          <Button
            size="icon-lg"
            className="self-start sm:self-auto"
            onClick={() => {
              setEditingBucket(null)
              setIsFormOpen(true)
            }}
            aria-label="Add Storage Bucket"
          >
            <RiAddLine className="h-4 w-4" />
          </Button>
        </ActionTooltip>
      </div>

      {loading ? (
        <div className="grid gap-4 md:grid-cols-2 lg:grid-cols-3">
          {[1, 2, 3].map((i) => (
            <Skeleton key={i} className="h-56 w-full rounded-lg" />
          ))}
        </div>
      ) : buckets.length === 0 ? (
        <Card className="p-12 text-center border-dashed shadow-none">
          <div className="h-10 w-10 rounded-md bg-muted text-foreground flex items-center justify-center mx-auto mb-3 border border-border">
            <RiDatabase2Fill className="h-5 w-5" />
          </div>
          <h3 className="text-sm font-semibold text-foreground">No Storage Buckets Registered</h3>
          <p className="text-xs text-muted-foreground mt-1 mb-4 max-w-sm mx-auto">
            Register an existing S3-compatible bucket before creating projects.
          </p>
          <Button
            size="sm"
            onClick={() => {
              setEditingBucket(null)
              setIsFormOpen(true)
            }}
          >
            Register First Bucket
          </Button>
        </Card>
      ) : (
        <div className="grid gap-4 md:grid-cols-2 lg:grid-cols-3">
          {buckets.map((bucket) => (
            <Card key={bucket.id} className="mbk-card-interactive flex flex-col justify-between hover:border-foreground/20">
              <CardHeader className="pb-3">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <CardTitle className="truncate flex items-center gap-2 text-lg font-semibold tracking-tight">
                      <span>{bucket.name}</span>
                      {bucket.is_legacy_default && (
                        <span className="text-xs font-mono font-normal text-muted-foreground">
                          Legacy
                        </span>
                      )}
                    </CardTitle>
                    <CardDescription className="font-mono text-xs truncate mt-1">
                      {bucket.provider.toUpperCase()} / {bucket.bucket_name}
                    </CardDescription>
                  </div>

                  {bucket.connection_status === 'connected' ? (
                    <span className="inline-flex items-center gap-1.5 text-xs font-medium text-emerald-600 dark:text-emerald-400 shrink-0">
                      <RiCheckboxCircleFill className="h-3.5 w-3.5" />
                      Connected
                    </span>
                  ) : bucket.connection_status === 'error' ? (
                    <span className="inline-flex items-center gap-1.5 text-xs font-medium text-destructive shrink-0">
                      <RiErrorWarningFill className="h-3.5 w-3.5" />
                      Error
                    </span>
                  ) : (
                    <span className="text-xs text-muted-foreground shrink-0">
                      Unknown
                    </span>
                  )}
                </div>
              </CardHeader>

              <CardContent className="pt-0 space-y-2.5 text-sm">
                <div className="border-t border-border divide-y divide-border font-mono text-[13px]">
                  <div className="flex justify-between gap-3 py-2.5">
                    <span className="text-muted-foreground shrink-0 font-sans">Endpoint</span>
                    <span className="truncate text-foreground">{bucket.endpoint || 'AWS Default'}</span>
                  </div>
                  <div className="flex justify-between gap-3 py-2.5">
                    <span className="text-muted-foreground shrink-0 font-sans">Region</span>
                    <span className="text-foreground">{bucket.region}</span>
                  </div>
                  <div className="flex justify-between gap-3 py-2.5">
                    <span className="text-muted-foreground shrink-0 font-sans">Access / visibility</span>
                    <span className="flex items-center gap-1.5 text-foreground">
                      {bucket.access_mode === 'private' ? (
                        <RiLock2Fill className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
                      ) : (
                        <RiGlobalLine className="h-3.5 w-3.5 text-amber-600 dark:text-amber-400" />
                      )}
                      {bucket.access_mode} / {bucket.visibility}
                    </span>
                  </div>
                  <div className="flex justify-between gap-3 py-2.5">
                    <span className="text-muted-foreground shrink-0 font-sans">Projects</span>
                    <span className="text-foreground font-semibold tabular-nums">
                      {bucket.assigned_project_count}
                    </span>
                  </div>
                </div>

                {bucket.last_error && (
                  <p className="text-sm text-destructive line-clamp-2">{bucket.last_error}</p>
                )}
              </CardContent>

              <CardFooter className="justify-between gap-1.5">
                <ActionTooltip label="Check Connection" side="top">
                  <Button
                    variant="outline"
                    size="icon-sm"
                    onClick={() => handleCheckConnection(bucket)}
                    disabled={checkingId === bucket.id}
                    aria-label={`Check connection for ${bucket.name}`}
                  >
                    <RiRefreshLine className={`h-3.5 w-3.5 ${checkingId === bucket.id ? 'motion-safe:animate-spin' : ''}`} />
                  </Button>
                </ActionTooltip>

                {bucket.can_manage && (
                  <div className="flex items-center gap-1">
                    <ActionTooltip label="Manage Access Grants" side="top">
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        onClick={() => openGrants(bucket)}
                        aria-label={`Manage Access Grants for ${bucket.name}`}
                      >
                        <RiGroupLine className="h-3.5 w-3.5" />
                      </Button>
                    </ActionTooltip>
                    <ActionTooltip label="Edit Bucket" side="top">
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        onClick={() => {
                          setEditingBucket(bucket)
                          setIsFormOpen(true)
                        }}
                        aria-label={`Edit ${bucket.name}`}
                      >
                        <RiPencilLine className="h-3.5 w-3.5" />
                      </Button>
                    </ActionTooltip>
                    <ActionTooltip
                      label={
                        bucket.assigned_project_count > 0
                          ? 'Cannot delete bucket with assigned projects'
                          : 'Delete Bucket'
                      }
                      side="top"
                    >
                      <span className="inline-flex">
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          disabled={bucket.assigned_project_count > 0}
                          onClick={() => setBucketToDelete(bucket)}
                          aria-label={`Delete ${bucket.name}`}
                          className="text-muted-foreground hover:text-destructive disabled:opacity-40"
                        >
                          <RiDeleteBin6Line className="h-3.5 w-3.5" />
                        </Button>
                      </span>
                    </ActionTooltip>
                  </div>
                )}
              </CardFooter>
            </Card>
          ))}
        </div>
      )}

      <BucketFormSheet
        open={isFormOpen}
        onClose={() => setIsFormOpen(false)}
        initialBucket={editingBucket}
        onSaved={() => fetchBuckets()}
      />

      <Sheet open={!!grantsBucket} onOpenChange={(nextOpen) => !nextOpen && setGrantsBucket(null)}>
        <SheetContent side="right" className="w-full sm:max-w-md p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight">
              Access Grants
            </SheetTitle>
            <SheetDescription className="text-sm">
              Share {grantsBucket?.name} with other dashboard users.
            </SheetDescription>
          </SheetHeader>

          <div className="flex-1 overflow-y-auto px-6 py-5 space-y-4">
            <form onSubmit={handleAddGrant} className="flex gap-2">
              <Input
                type="text"
                placeholder="Username to grant access"
                value={grantUsername}
                onChange={(e) => setGrantUsername(e.target.value)}
                className="h-9 text-xs"
                required
              />
              <Button type="submit" size="sm" className="h-9" disabled={addingGrant}>
                {addingGrant ? 'Adding...' : 'Grant'}
              </Button>
            </form>

            {grants.length === 0 ? (
              <div className="rounded-md border border-dashed border-border p-6 text-center text-xs text-muted-foreground">
                No explicit user grants configured.
              </div>
            ) : (
              <div className="rounded-md border border-border divide-y divide-border">
                {grants.map((g) => (
                  <div
                    key={g.id}
                    className="flex items-center justify-between px-3 py-2.5 text-xs"
                  >
                    <span className="font-medium text-foreground">{g.username}</span>
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() => handleRevokeGrant(g.user_id)}
                      className="text-destructive hover:text-destructive"
                    >
                      Revoke
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </SheetContent>
      </Sheet>

      <ConfirmAlertDialog
        open={!!bucketToDelete}
        onClose={() => setBucketToDelete(null)}
        onConfirm={handleDeleteBucket}
        loading={deleting}
        variant="destructive"
        title="Delete Storage Bucket"
        description={`Remove bucket connection "${bucketToDelete?.name}"? Underlying S3 objects are not deleted.`}
        confirmText="Delete Bucket"
      />
    </div>
  )
}
