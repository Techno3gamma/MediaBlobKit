import React, { useState, useEffect } from 'react'
import { api } from '@/api/client'
import type { StorageBucket } from '@/types/api'
import { useToast } from '@/context/ToastContext'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
  SheetFooter,
} from '@/components/ui/sheet'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Separator } from '@/components/ui/separator'
import { RiAlertFill } from '@remixicon/react'

interface BucketFormSheetProps {
  open: boolean
  onClose: () => void
  initialBucket?: StorageBucket | null
  onSaved: (bucket: StorageBucket) => void
}

export const BucketFormSheet: React.FC<BucketFormSheetProps> = ({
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
    <Sheet open={open} onOpenChange={(nextOpen) => !nextOpen && !saving && onClose()}>
      <SheetContent side="right" className="w-full sm:max-w-xl gap-0 p-0">
        <SheetHeader className="border-b border-border px-6 py-4">
          <SheetTitle className="text-base font-semibold tracking-tight">
            {isEdit ? 'Edit Storage Bucket' : 'Register Storage Bucket'}
          </SheetTitle>
          <SheetDescription className="text-sm">
            {isEdit
              ? `Update configuration for ${initialBucket?.name}. Credentials are encrypted with AES-256-GCM.`
              : 'Connect an S3-compatible bucket. Credentials are encrypted with AES-256-GCM before saving.'}
          </SheetDescription>
        </SheetHeader>

        <form onSubmit={handleSubmit} className="flex flex-1 flex-col min-h-0">
          <div className="flex-1 overflow-y-auto px-6 py-5 space-y-4">
            {isEdit && hasAssignedProjects && (
              <div className="rounded-md border border-amber-500/30 bg-amber-500/10 p-3 text-xs text-amber-700 dark:text-amber-300 flex items-start gap-2.5">
                <RiAlertFill className="h-4 w-4 shrink-0 mt-0.5" />
                <span>
                  {initialBucket?.assigned_project_count} project(s) use this bucket. Provider, endpoint, region, and bucket name are locked. Use Project Settings to migrate projects.
                </span>
              </div>
            )}

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
              <div className="space-y-1.5">
                <Label htmlFor="bucket-display-name" className="text-xs">
                  Display Name
                </Label>
                <Input
                  id="bucket-display-name"
                  type="text"
                  placeholder="Primary Media S3"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  required
                  className="h-9 text-xs"
                />
              </div>

              <div className="space-y-1.5">
                <Label className="text-xs">Provider</Label>
                <Select
                  value={provider}
                  disabled={isEdit && hasAssignedProjects}
                  onValueChange={(v) =>
                    setProvider(v as 'aws' | 'minio' | 'oracle' | 'compatible')
                  }
                >
                  <SelectTrigger className="w-full h-9 text-xs">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="aws">AWS S3</SelectItem>
                    <SelectItem value="minio">MinIO</SelectItem>
                    <SelectItem value="oracle">Oracle Object Storage</SelectItem>
                    <SelectItem value="compatible">S3 Compatible (R2, B2, Spaces)</SelectItem>
                  </SelectContent>
                </Select>
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
              <div className="space-y-1.5">
                <Label htmlFor="bucket-name" className="text-xs">
                  Bucket Name
                </Label>
                <Input
                  id="bucket-name"
                  type="text"
                  placeholder="my-media-bucket"
                  value={bucketName}
                  disabled={isEdit && hasAssignedProjects}
                  onChange={(e) => setBucketName(e.target.value)}
                  required
                  className="h-9 text-xs font-mono"
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="bucket-region" className="text-xs">
                  Region
                </Label>
                <Input
                  id="bucket-region"
                  type="text"
                  placeholder="us-east-1"
                  value={region}
                  disabled={isEdit && hasAssignedProjects}
                  onChange={(e) => setRegion(e.target.value)}
                  required
                  className="h-9 text-xs font-mono"
                />
              </div>
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="bucket-endpoint" className="text-xs">
                Endpoint URL {provider === 'aws' ? '(Optional for AWS)' : '(Required)'}
              </Label>
              <Input
                id="bucket-endpoint"
                type="url"
                placeholder="https://minio.example.org"
                value={endpoint}
                disabled={isEdit && hasAssignedProjects}
                onChange={(e) => setEndpoint(e.target.value)}
                required={provider !== 'aws'}
                className="h-9 text-xs font-mono"
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="bucket-public-base" className="text-xs">
                Public Base URL (Optional)
              </Label>
              <Input
                id="bucket-public-base"
                type="url"
                placeholder="https://cdn.example.org"
                value={publicBaseUrl}
                onChange={(e) => setPublicBaseUrl(e.target.value)}
                className="h-9 text-xs font-mono"
              />
              <p className="text-xs text-muted-foreground">
                Custom CDN/domain used when projects return Direct storage links.
              </p>
            </div>

            <Separator />

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
              <div className="space-y-1.5">
                <Label className="text-xs">Bucket Access Mode</Label>
                <Select
                  value={accessMode}
                  onValueChange={(v) => setAccessMode(v as 'private' | 'public')}
                >
                  <SelectTrigger className="w-full h-9 text-xs">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="private">Private</SelectItem>
                    <SelectItem value="public">Public</SelectItem>
                  </SelectContent>
                </Select>
              </div>

              <div className="space-y-1.5">
                <Label className="text-xs">Dashboard Visibility</Label>
                <Select
                  value={visibility}
                  onValueChange={(v) => setVisibility(v as 'private' | 'shared')}
                >
                  <SelectTrigger className="w-full h-9 text-xs">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="private">Private (Owner &amp; Grants)</SelectItem>
                    <SelectItem value="shared">Shared (All Users)</SelectItem>
                  </SelectContent>
                </Select>
              </div>
            </div>

            <Separator />

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
              <div className="space-y-1.5">
                <Label htmlFor="bucket-ak" className="text-xs">
                  Access Key ID {isEdit && '(Optional)'}
                </Label>
                <Input
                  id="bucket-ak"
                  type="text"
                  placeholder={isEdit ? 'Leave blank to keep' : 'Access Key ID'}
                  value={accessKeyId}
                  onChange={(e) => setAccessKeyId(e.target.value)}
                  required={!isEdit}
                  className="h-9 text-xs font-mono"
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="bucket-sk" className="text-xs">
                  Secret Access Key {isEdit && '(Optional)'}
                </Label>
                <Input
                  id="bucket-sk"
                  type="password"
                  placeholder={isEdit ? 'Leave blank to keep' : 'Secret Access Key'}
                  value={secretAccessKey}
                  onChange={(e) => setSecretAccessKey(e.target.value)}
                  required={!isEdit}
                  className="h-9 text-xs font-mono"
                />
              </div>
            </div>
          </div>

          <SheetFooter className="border-t border-border bg-muted/30 px-6 py-3.5 flex-row justify-end gap-2">
            <Button type="button" variant="outline" size="sm" onClick={onClose} disabled={saving}>
              Cancel
            </Button>
            <Button type="submit" size="sm" disabled={saving}>
              {saving ? 'Verifying & Saving...' : isEdit ? 'Save Bucket' : 'Verify & Save Bucket'}
            </Button>
          </SheetFooter>
        </form>
      </SheetContent>
    </Sheet>
  )
}
