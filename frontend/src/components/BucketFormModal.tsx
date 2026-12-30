import React, { useState, useEffect } from 'react'
import { api } from '@/api/client'
import type { StorageBucket } from '@/types/api'
import { useToast } from '@/context/ToastContext'
import { Dialog } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { AlertTriangle } from 'lucide-react'

interface BucketFormModalProps {
  open: boolean
  onClose: () => void
  initialBucket?: StorageBucket | null
  onSaved: (bucket: StorageBucket) => void
}

export const BucketFormModal: React.FC<BucketFormModalProps> = ({
  open,
  onClose,
  initialBucket,
  onSaved,
}) => {
  const { toast } = useToast()
  const isEdit = !!initialBucket
  const hasAssignedProjects = (initialBucket?.assigned_project_count || 0) > 0

  const [name, setName] = useState('')
  const [provider, setProvider] = useState<'aws' | 'minio' | 'oracle' | 'compatible'>('minio')
  const [endpoint, setEndpoint] = useState('')
  const [region, setRegion] = useState('us-east-1')
  const [bucketName, setBucketName] = useState('')
  const [publicBaseUrl, setPublicBaseUrl] = useState('')
  const [accessMode, setAccessMode] = useState<'private' | 'public'>('private')
  const [visibility, setVisibility] = useState<'private' | 'shared'>('private')
  const [accessKeyId, setAccessKeyId] = useState('')
  const [secretAccessKey, setSecretAccessKey] = useState('')
  const [saving, setSaving] = useState(false)

  useEffect(() => {
    if (open) {
      if (initialBucket) {
        setName(initialBucket.name)
        setProvider(initialBucket.provider)
        setEndpoint(initialBucket.endpoint || '')
        setRegion(initialBucket.region)
        setBucketName(initialBucket.bucket_name)
        setPublicBaseUrl(initialBucket.public_base_url || '')
        setAccessMode(initialBucket.access_mode)
        setVisibility(initialBucket.visibility)
        setAccessKeyId('')
        setSecretAccessKey('')
      } else {
        setName('')
        setProvider('minio')
        setEndpoint('')
        setRegion('us-east-1')
        setBucketName('')
        setPublicBaseUrl('')
        setAccessMode('private')
        setVisibility('private')
        setAccessKeyId('')
        setSecretAccessKey('')
      }
    }
  }, [open, initialBucket])

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setSaving(true)
    try {
      let res: { data: StorageBucket }
      if (isEdit && initialBucket) {
        const payload: Record<string, unknown> = {
          name: name.trim(),
          public_base_url: publicBaseUrl.trim() || '',
          access_mode: accessMode,
          visibility,
        }
        if (!hasAssignedProjects) {
          payload.provider = provider
          payload.endpoint = endpoint.trim() || ''
          payload.region = region.trim()
          payload.bucket_name = bucketName.trim()
        }
        if (accessKeyId.trim()) payload.access_key_id = accessKeyId.trim()
        if (secretAccessKey.trim()) payload.secret_access_key = secretAccessKey.trim()

        res = await api.put<StorageBucket>(`/buckets/${initialBucket.id}`, payload)
        toast({
          title: 'Bucket Updated',
          description: `Updated storage bucket "${res.data.name}".`,
          variant: 'success',
        })
      } else {
        res = await api.post<StorageBucket>('/buckets', {
          name: name.trim(),
          provider,
          endpoint: endpoint.trim() || undefined,
          region: region.trim(),
          bucket_name: bucketName.trim(),
          public_base_url: publicBaseUrl.trim() || undefined,
          access_mode: accessMode,
          visibility,
          access_key_id: accessKeyId.trim(),
          secret_access_key: secretAccessKey.trim(),
        })
        toast({
          title: 'Bucket Connected',
          description: `Verified and saved storage bucket "${res.data.name}".`,
          variant: 'success',
        })
      }
      onSaved(res.data)
      onClose()
    } catch (err: unknown) {
      let msg = 'Failed to save bucket configuration.'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        msg = resp?.data?.error || msg
      }
      toast({
        title: 'Bucket Verification Failed',
        description: msg,
        variant: 'destructive',
      })
    } finally {
      setSaving(false)
    }
  }

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={isEdit ? `Edit Bucket — ${initialBucket?.name}` : 'Register Storage Bucket'}
      description="Connect an existing S3-compatible bucket. Credentials are encrypted at rest and verified before saving."
      className="max-w-lg"
    >
      <form onSubmit={handleSubmit} className="space-y-3.5">
        {isEdit && hasAssignedProjects && (
          <div className="p-2.5 rounded-md bg-amber-500/10 border border-amber-500/20 text-[11px] text-amber-300 flex items-start gap-2">
            <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5" />
            <span>
              {initialBucket?.assigned_project_count} project(s) are assigned to this bucket. Endpoint, region,
              provider, and bucket name are locked—use Project Settings → Migrate Storage to move projects.
            </span>
          </div>
        )}

        <div className="grid grid-cols-2 gap-3">
          <div className="space-y-1">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
              Display Name
            </label>
            <Input
              type="text"
              placeholder="e.g. Primary Media S3"
              value={name}
              onChange={(e) => setName(e.target.value)}
              required
              className="h-8 text-xs"
            />
          </div>

          <div className="space-y-1">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
              Provider
            </label>
            <select
              value={provider}
              disabled={isEdit && hasAssignedProjects}
              onChange={(e) => setProvider(e.target.value as 'aws' | 'minio' | 'oracle' | 'compatible')}
              className="w-full h-8 text-xs bg-background border border-border/80 rounded-md px-2 text-foreground disabled:opacity-60"
            >
              <option value="aws">AWS S3</option>
              <option value="minio">MinIO</option>
              <option value="oracle">Oracle Object Storage</option>
              <option value="compatible">S3 Compatible</option>
            </select>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-3">
          <div className="space-y-1">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
              Bucket Name
            </label>
            <Input
              type="text"
              placeholder="my-media-bucket"
              value={bucketName}
              disabled={isEdit && hasAssignedProjects}
              onChange={(e) => setBucketName(e.target.value)}
              required
              className="h-8 text-xs font-mono"
            />
          </div>

          <div className="space-y-1">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
              Region
            </label>
            <Input
              type="text"
              placeholder="us-east-1"
              value={region}
              disabled={isEdit && hasAssignedProjects}
              onChange={(e) => setRegion(e.target.value)}
              required
              className="h-8 text-xs font-mono"
            />
          </div>
        </div>

        <div className="space-y-1">
          <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
            Endpoint URL {provider === 'aws' ? '(Optional for AWS)' : '(Required)'}
          </label>
          <Input
            type="url"
            placeholder="https://minio.example.org"
            value={endpoint}
            disabled={isEdit && hasAssignedProjects}
            onChange={(e) => setEndpoint(e.target.value)}
            required={provider !== 'aws'}
            className="h-8 text-xs font-mono"
          />
        </div>

        <div className="space-y-1">
          <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
            Public Base URL (Optional)
          </label>
          <Input
            type="url"
            placeholder="https://cdn.example.org"
            value={publicBaseUrl}
            onChange={(e) => setPublicBaseUrl(e.target.value)}
            className="h-8 text-xs font-mono"
          />
        </div>

        <div className="grid grid-cols-2 gap-3">
          <div className="space-y-1">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
              Bucket Access Mode
            </label>
            <select
              value={accessMode}
              onChange={(e) => setAccessMode(e.target.value as 'private' | 'public')}
              className="w-full h-8 text-xs bg-background border border-border/80 rounded-md px-2 text-foreground"
            >
              <option value="private">Private (Recommended)</option>
              <option value="public">Public</option>
            </select>
          </div>

          <div className="space-y-1">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
              Dashboard Visibility
            </label>
            <select
              value={visibility}
              onChange={(e) => setVisibility(e.target.value as 'private' | 'shared')}
              className="w-full h-8 text-xs bg-background border border-border/80 rounded-md px-2 text-foreground"
            >
              <option value="private">Private (Owner & Grants)</option>
              <option value="shared">Shared (All Dashboard Users)</option>
            </select>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-3 pt-1 border-t border-border/40">
          <div className="space-y-1">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
              Access Key ID {isEdit && '(Leave blank to keep)'}
            </label>
            <Input
              type="text"
              placeholder={isEdit ? '••••••••' : 'Access Key ID'}
              value={accessKeyId}
              onChange={(e) => setAccessKeyId(e.target.value)}
              required={!isEdit}
              className="h-8 text-xs font-mono"
            />
          </div>

          <div className="space-y-1">
            <label className="text-[10px] font-semibold uppercase text-muted-foreground tracking-wider">
              Secret Access Key {isEdit && '(Leave blank to keep)'}
            </label>
            <Input
              type="password"
              placeholder={isEdit ? '••••••••' : 'Secret Access Key'}
              value={secretAccessKey}
              onChange={(e) => setSecretAccessKey(e.target.value)}
              required={!isEdit}
              className="h-8 text-xs font-mono"
            />
          </div>
        </div>

        <div className="flex justify-end gap-2 pt-2 border-t border-border/40">
          <Button type="button" variant="outline" size="sm" onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button type="submit" size="sm" disabled={saving}>
            {saving ? 'Verifying & Saving...' : isEdit ? 'Save Bucket' : 'Verify & Save Bucket'}
          </Button>
        </div>
      </form>
    </Dialog>
  )
}
