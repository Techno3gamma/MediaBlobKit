import React, { useState, useEffect, useCallback } from 'react'
import { api } from '@/api/client'
import type { StorageBucket, BucketGrant } from '@/types/api'
import { useToast } from '@/context/ToastContext'
import { Card, CardHeader, CardTitle, CardDescription, CardContent, CardFooter } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Badge } from '@/components/ui/badge'
import { Dialog } from '@/components/ui/dialog'
import { AlertDialog } from '@/components/ui/alert-dialog'
import { BucketFormModal } from '@/components/BucketFormModal'
import {
  Database,
  Plus,
  RefreshCw,
  Trash2,
  Pencil,
  Users,
  CheckCircle2,
  AlertCircle,
  Lock,
  Globe,
} from 'lucide-react'

export const SettingsPage: React.FC = () => {
  const { toast } = useToast()
  const [buckets, setBuckets] = useState<StorageBucket[]>([])
  const [loading, setLoading] = useState(true)
  const [isFormOpen, setIsFormOpen] = useState(false)
  const [editingBucket, setEditingBucket] = useState<StorageBucket | null>(null)
  const [checkingId, setCheckingId] = useState<string | null>(null)
  const [bucketToDelete, setBucketToDelete] = useState<StorageBucket | null>(null)
  const [deleting, setDeleting] = useState(false)

  // Grants Modal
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
    <div className="space-y-6">
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-1 border-b border-border/60">
        <div>
          <div className="flex items-center gap-2">
            <h2 className="text-lg font-semibold tracking-tight text-foreground">
              Settings → Storage Buckets
            </h2>
            {!loading && (
              <Badge variant="secondary" className="font-mono">
                {buckets.length}
              </Badge>
            )}
          </div>
          <p className="text-xs text-muted-foreground mt-0.5">
            Register and verify AWS S3, MinIO, Oracle Object Storage, and S3-compatible connections
          </p>
        </div>

        <Button
          size="sm"
          className="gap-1.5 self-start sm:self-auto"
          onClick={() => {
            setEditingBucket(null)
            setIsFormOpen(true)
          }}
        >
          <Plus className="h-3.5 w-3.5" />
          <span>Add Storage Bucket</span>
        </Button>
      </div>

      {loading ? (
        <div className="py-20 text-center text-xs text-muted-foreground font-mono">
          Loading storage connections...
        </div>
      ) : buckets.length === 0 ? (
        <Card className="p-12 text-center border-dashed border-border/80 bg-transparent">
          <div className="h-10 w-10 rounded-lg bg-primary/10 text-primary flex items-center justify-center mx-auto mb-3 border border-primary/20">
            <Database className="h-5 w-5" />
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
            <Card key={bucket.id} className="flex flex-col justify-between">
              <CardHeader className="pb-3">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <CardTitle className="truncate flex items-center gap-1.5 text-sm">
                      <span>{bucket.name}</span>
                      {bucket.is_legacy_default && (
                        <Badge variant="secondary" className="text-[9px] font-mono">
                          Legacy
                        </Badge>
                      )}
                    </CardTitle>
                    <CardDescription className="font-mono text-[11px] truncate mt-1">
                      {bucket.provider.toUpperCase()} • {bucket.bucket_name}
                    </CardDescription>
                  </div>

                  {bucket.connection_status === 'connected' ? (
                    <Badge variant="success" className="gap-1 text-[10px]">
                      <CheckCircle2 className="h-3 w-3" />
                      Connected
                    </Badge>
                  ) : bucket.connection_status === 'error' ? (
                    <Badge variant="destructive" className="gap-1 text-[10px]">
                      <AlertCircle className="h-3 w-3" />
                      Error
                    </Badge>
                  ) : (
                    <Badge variant="secondary" className="text-[10px]">
                      Unknown
                    </Badge>
                  )}
                </div>
              </CardHeader>

              <CardContent className="space-y-2 text-xs pt-0">
                <div className="p-2.5 rounded-md bg-background/50 border border-border/60 space-y-1.5 font-mono text-[11px]">
                  <div className="flex justify-between gap-2">
                    <span className="text-muted-foreground">Endpoint</span>
                    <span className="truncate text-foreground">{bucket.endpoint || 'AWS Default'}</span>
                  </div>
                  <div className="flex justify-between gap-2">
                    <span className="text-muted-foreground">Region</span>
                    <span className="text-foreground">{bucket.region}</span>
                  </div>
                  <div className="flex justify-between gap-2">
                    <span className="text-muted-foreground">Access / Visibility</span>
                    <span className="flex items-center gap-1 text-foreground">
                      {bucket.access_mode === 'private' ? (
                        <Lock className="h-3 w-3 text-emerald-400" />
                      ) : (
                        <Globe className="h-3 w-3 text-amber-400" />
                      )}
                      {bucket.access_mode} / {bucket.visibility}
                    </span>
                  </div>
                  <div className="flex justify-between gap-2">
                    <span className="text-muted-foreground">Assigned Projects</span>
                    <span className="text-foreground font-semibold">{bucket.assigned_project_count}</span>
                  </div>
                </div>

                {bucket.last_error && (
                  <p className="text-[11px] text-destructive line-clamp-2">{bucket.last_error}</p>
                )}
              </CardContent>

              <CardFooter className="pt-2 border-t border-border/40 flex items-center justify-between gap-1.5">
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => handleCheckConnection(bucket)}
                  disabled={checkingId === bucket.id}
                  className="text-[11px] gap-1"
                >
                  <RefreshCw className={`h-3 w-3 ${checkingId === bucket.id ? 'animate-spin' : ''}`} />
                  <span>Check</span>
                </Button>

                {bucket.can_manage && (
                  <div className="flex items-center gap-1">
                    <Button
                      variant="ghost"
                      size="icon"
                      onClick={() => openGrants(bucket)}
                      title="Manage Access Grants"
                      className="h-7 w-7"
                    >
                      <Users className="h-3.5 w-3.5" />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      onClick={() => {
                        setEditingBucket(bucket)
                        setIsFormOpen(true)
                      }}
                      title="Edit Bucket"
                      className="h-7 w-7"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      disabled={bucket.assigned_project_count > 0}
                      onClick={() => setBucketToDelete(bucket)}
                      title={
                        bucket.assigned_project_count > 0
                          ? 'Cannot delete bucket with assigned projects'
                          : 'Delete Bucket'
                      }
                      className="h-7 w-7 text-muted-foreground hover:text-destructive disabled:opacity-40"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </Button>
                  </div>
                )}
              </CardFooter>
            </Card>
          ))}
        </div>
      )}

      <BucketFormModal
        open={isFormOpen}
        onClose={() => setIsFormOpen(false)}
        initialBucket={editingBucket}
        onSaved={() => fetchBuckets()}
      />

      <Dialog
        open={!!grantsBucket}
        onClose={() => setGrantsBucket(null)}
        title={`Access Grants — ${grantsBucket?.name}`}
        description="Explicitly share this bucket with other dashboard users"
        className="max-w-md"
      >
        <div className="space-y-4">
          <form onSubmit={handleAddGrant} className="flex gap-2">
            <Input
              type="text"
              placeholder="Username to grant access"
              value={grantUsername}
              onChange={(e) => setGrantUsername(e.target.value)}
              className="h-8 text-xs"
              required
            />
            <Button type="submit" size="sm" disabled={addingGrant}>
              Grant
            </Button>
          </form>

          {grants.length === 0 ? (
            <p className="text-xs text-muted-foreground italic text-center py-4">
              No explicit user grants configured.
            </p>
          ) : (
            <div className="space-y-2">
              {grants.map((g) => (
                <div
                  key={g.id}
                  className="flex items-center justify-between p-2 rounded-md border border-border/70 text-xs"
                >
                  <span className="font-medium">{g.username}</span>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => handleRevokeGrant(g.user_id)}
                    className="h-6 text-[11px] text-destructive"
                  >
                    Revoke
                  </Button>
                </div>
              ))}
            </div>
          )}
        </div>
      </Dialog>

      <AlertDialog
        open={!!bucketToDelete}
        onClose={() => setBucketToDelete(null)}
        onConfirm={handleDeleteBucket}
        loading={deleting}
        variant="destructive"
        title="Delete Storage Bucket"
        description={`Remove bucket connection "${bucketToDelete?.name}"? Underlying S3 objects are not deleted.`}
        confirmLabel="Delete Bucket"
      />
    </div>
  )
}
