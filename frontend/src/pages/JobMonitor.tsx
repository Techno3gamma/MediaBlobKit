import React, { useState, useEffect, useCallback } from 'react'
import { api, API_BASE_URL } from '@/api/client'
import type { JobItem } from '@/types/api'
import { formatDate } from '@/lib/utils'
import { useToast } from '@/context/ToastContext'
import { Card } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { ActionTooltip } from '@/components/ui/tooltip'
import { Skeleton } from '@/components/ui/skeleton'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
} from '@/components/ui/sheet'
import {
  RiHourglass2Fill,
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiLoader4Line,
  RiRefreshLine,
  RiCodeSSlashLine,
} from '@remixicon/react'

type SseConnectionStatus = 'connecting' | 'connected' | 'error'

export const JobMonitor: React.FC = () => {
  const { toast } = useToast()
  const [jobs, setJobs] = useState<JobItem[]>([])
  const [activeTab, setActiveTab] = useState<'all' | 'pending' | 'processing' | 'completed' | 'failed'>('all')
  const [loading, setLoading] = useState(true)
  const [refreshing, setRefreshing] = useState(false)
  const [selectedJob, setSelectedJob] = useState<JobItem | null>(null)
  const [sseStatus, setSseStatus] = useState<SseConnectionStatus>('connecting')

  const fetchJobs = useCallback(async (isManual = false) => {
    if (isManual) setRefreshing(true)
    try {
      const res = await api.get<Record<string, { jobs: JobItem[] }>>('/admin/jobs')
      const allJobs: JobItem[] = []
      Object.values(res.data).forEach((proj) => {
        if (proj.jobs) allJobs.push(...proj.jobs)
      })
      allJobs.sort((a, b) => new Date(b.created_at).getTime() - new Date(a.created_at).getTime())
      setJobs(allJobs)
      if (isManual) {
        toast({
          title: 'Queue Refreshed',
          description: `Loaded ${allJobs.length} total transformation jobs.`,
          variant: 'info',
        })
      }
    } catch (e) {
      console.error(e)
      if (isManual) {
        toast({
          title: 'Refresh Failed',
          description: 'Failed to fetch background jobs.',
          variant: 'destructive',
        })
      }
    } finally {
      setLoading(false)
      if (isManual) setRefreshing(false)
    }
  }, [toast])

  useEffect(() => {
    fetchJobs()

    const token = localStorage.getItem('access_token')
    const tokenQuery = token ? `?token=${encodeURIComponent(token)}` : ''
    const sseUrl = `${API_BASE_URL}/admin/jobs/events${tokenQuery}`
    const es = new EventSource(sseUrl)

    es.onopen = () => {
      setSseStatus('connected')
    }

    es.onerror = () => {
      setSseStatus('error')
    }

    es.addEventListener('job_update', (event) => {
      try {
        const updatedJob: JobItem = JSON.parse(event.data)
        setJobs((prev) => {
          const index = prev.findIndex((j) => j.id === updatedJob.id)
          if (index !== -1) {
            const next = [...prev]
            next[index] = updatedJob
            return next
          }
          return [updatedJob, ...prev]
        })
      } catch (err) {
        console.error('Failed to parse SSE job event:', err)
      }
    })

    return () => {
      es.close()
    }
  }, [fetchJobs])

  const filteredJobs = jobs.filter((j) => {
    if (activeTab === 'all') return true
    return j.status === activeTab
  })

  const pendingCount = jobs.filter((j) => j.status === 'pending').length
  const processingCount = jobs.filter((j) => j.status === 'processing').length
  const completedCount = jobs.filter((j) => j.status === 'completed').length
  const failedCount = jobs.filter((j) => j.status === 'failed').length

  return (
    <div className="mbk-page-enter space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4 pb-4 border-b border-border">
        <div>
          <h1 className="font-display text-3xl sm:text-[34px] font-medium tracking-tight text-foreground">
            Job Monitor
          </h1>
          <p className="text-sm text-muted-foreground mt-1">
            Real-time asynchronous image processing queue and background variant pipelines.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-4 sm:gap-5">
          <div className="flex items-center gap-1.5 text-sm" role="group" aria-label="Filter jobs by status">
            <ActionTooltip
              label={activeTab === 'pending' ? 'Pending (click to show all)' : 'Filter Pending'}
              side="bottom"
            >
              <button
                type="button"
                onClick={() => setActiveTab((prev) => (prev === 'pending' ? 'all' : 'pending'))}
                aria-pressed={activeTab === 'pending'}
                aria-label={`Pending: ${pendingCount}`}
                className={`flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 transition-[color,background-color,border-color,transform] duration-150 motion-safe:active:scale-[0.97] ${
                  activeTab === 'pending'
                    ? 'border-border bg-muted text-foreground'
                    : 'border-transparent text-muted-foreground hover:bg-muted/60 hover:text-foreground'
                }`}
              >
                <RiHourglass2Fill className="h-[18px] w-[18px] text-amber-500" aria-hidden="true" />
                <span className="font-mono text-base font-semibold tabular-nums text-foreground">
                  {pendingCount}
                </span>
              </button>
            </ActionTooltip>

            <ActionTooltip
              label={activeTab === 'processing' ? 'Processing (click to show all)' : 'Filter Processing'}
              side="bottom"
            >
              <button
                type="button"
                onClick={() => setActiveTab((prev) => (prev === 'processing' ? 'all' : 'processing'))}
                aria-pressed={activeTab === 'processing'}
                aria-label={`Processing: ${processingCount}`}
                className={`flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 transition-[color,background-color,border-color,transform] duration-150 motion-safe:active:scale-[0.97] ${
                  activeTab === 'processing'
                    ? 'border-border bg-muted text-foreground'
                    : 'border-transparent text-muted-foreground hover:bg-muted/60 hover:text-foreground'
                }`}
              >
                <RiLoader4Line
                  className={`h-[18px] w-[18px] text-sky-500 ${processingCount > 0 ? 'motion-safe:animate-spin' : ''}`}
                  aria-hidden="true"
                />
                <span className="font-mono text-base font-semibold tabular-nums text-foreground">
                  {processingCount}
                </span>
              </button>
            </ActionTooltip>

            <ActionTooltip
              label={activeTab === 'completed' ? 'Completed (click to show all)' : 'Filter Completed'}
              side="bottom"
            >
              <button
                type="button"
                onClick={() => setActiveTab((prev) => (prev === 'completed' ? 'all' : 'completed'))}
                aria-pressed={activeTab === 'completed'}
                aria-label={`Completed: ${completedCount}`}
                className={`flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 transition-[color,background-color,border-color,transform] duration-150 motion-safe:active:scale-[0.97] ${
                  activeTab === 'completed'
                    ? 'border-border bg-muted text-foreground'
                    : 'border-transparent text-muted-foreground hover:bg-muted/60 hover:text-foreground'
                }`}
              >
                <RiCheckboxCircleFill className="h-[18px] w-[18px] text-emerald-500" aria-hidden="true" />
                <span className="font-mono text-base font-semibold tabular-nums text-foreground">
                  {completedCount}
                </span>
              </button>
            </ActionTooltip>

            <ActionTooltip
              label={activeTab === 'failed' ? 'Failed (click to show all)' : 'Filter Failed'}
              side="bottom"
            >
              <button
                type="button"
                onClick={() => setActiveTab((prev) => (prev === 'failed' ? 'all' : 'failed'))}
                aria-pressed={activeTab === 'failed'}
                aria-label={`Failed: ${failedCount}`}
                className={`flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 transition-[color,background-color,border-color,transform] duration-150 motion-safe:active:scale-[0.97] ${
                  activeTab === 'failed'
                    ? 'border-border bg-muted text-foreground'
                    : 'border-transparent text-muted-foreground hover:bg-muted/60 hover:text-foreground'
                }`}
              >
                <RiCloseCircleFill className="h-[18px] w-[18px] text-destructive" aria-hidden="true" />
                <span className="font-mono text-base font-semibold tabular-nums text-foreground">
                  {failedCount}
                </span>
              </button>
            </ActionTooltip>
          </div>

          <span aria-hidden="true" className="hidden sm:block h-4 w-px bg-border" />

          <div className="flex items-center gap-3">
            <span className="font-mono text-xs text-muted-foreground">
              {sseStatus === 'connected'
                ? 'Stream live'
                : sseStatus === 'connecting'
                ? 'Connecting...'
                : 'Polling fallback'}
            </span>

            <ActionTooltip label={refreshing ? 'Refreshing queue...' : 'Refresh Queue'} side="bottom">
              <Button
                variant="outline"
                size="icon-lg"
                onClick={() => fetchJobs(true)}
                disabled={refreshing}
                aria-label={refreshing ? 'Refreshing queue' : 'Refresh Queue'}
              >
                <RiRefreshLine className={`h-4 w-4 ${refreshing ? 'motion-safe:animate-spin' : ''}`} />
              </Button>
            </ActionTooltip>
          </div>
        </div>
      </div>

      {loading ? (
        <div className="space-y-2">
          {[1, 2, 3, 4].map((i) => (
            <Skeleton key={i} className="h-12 w-full rounded-md" />
          ))}
        </div>
      ) : filteredJobs.length === 0 ? (
        <Card className="p-12 text-center border-dashed shadow-none text-muted-foreground text-xs">
          No tasks found matching filter: <span className="font-semibold uppercase text-foreground">{activeTab}</span>
        </Card>
      ) : (
        <div className="rounded-xl border border-border bg-card overflow-hidden">
          <Table>
            <TableHeader>
              <TableRow className="bg-muted/40">
                <TableHead className="text-xs pl-4">Job ID</TableHead>
                <TableHead className="text-xs">File ID</TableHead>
                <TableHead className="text-xs">Status</TableHead>
                <TableHead className="text-xs">Updated</TableHead>
                <TableHead className="text-right text-xs pr-4">Telemetry</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {filteredJobs.map((job) => (
                <TableRow
                  key={job.id}
                  onClick={() => setSelectedJob(job)}
                  className="cursor-pointer"
                >
                  <TableCell className="font-mono text-sm font-medium text-foreground pl-4">
                    <span>{job.id.slice(0, 8)}</span>
                    <span className="text-muted-foreground">{job.id.slice(8, 16)}…</span>
                  </TableCell>
                  <TableCell className="font-mono text-sm text-muted-foreground">
                    {job.file_id ? `${job.file_id.slice(0, 12)}…` : '-'}
                  </TableCell>
                  <TableCell>
                    {job.status === 'completed' && <Badge variant="success">Completed</Badge>}
                    {job.status === 'processing' && <Badge variant="info">Processing</Badge>}
                    {job.status === 'pending' && <Badge variant="secondary">Pending</Badge>}
                    {job.status === 'failed' && <Badge variant="destructive">Failed</Badge>}
                  </TableCell>
                  <TableCell className="text-sm text-muted-foreground tabular-nums">
                    {formatDate(job.updated_at)}
                  </TableCell>
                  <TableCell className="text-right pr-4">
                    <ActionTooltip label="Inspect Payload" side="left">
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        onClick={(e) => {
                          e.stopPropagation()
                          setSelectedJob(job)
                        }}
                        aria-label={`Inspect payload for job ${job.id}`}
                      >
                        <RiCodeSSlashLine className="h-4 w-4" />
                      </Button>
                    </ActionTooltip>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      )}

      {/* Job Telemetry Sheet */}
      <Sheet open={!!selectedJob} onOpenChange={(nextOpen) => !nextOpen && setSelectedJob(null)}>
        <SheetContent side="right" className="w-full sm:max-w-xl p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight font-mono truncate pr-6">
              Job {selectedJob?.id.slice(0, 14)}…
            </SheetTitle>
            <SheetDescription className="text-xs font-mono">
              {selectedJob?.id}
            </SheetDescription>
          </SheetHeader>

          {selectedJob && (
            <div className="flex-1 overflow-y-auto px-6 py-5 space-y-4">
              <div className="grid grid-cols-2 gap-3 rounded-md border border-border bg-card p-3.5 text-sm">
                <div>
                  <p className="text-xs font-medium text-muted-foreground">Status</p>
                  <div className="mt-1">
                    <Badge
                      variant={
                        selectedJob.status === 'completed'
                          ? 'success'
                          : selectedJob.status === 'failed'
                          ? 'destructive'
                          : selectedJob.status === 'processing'
                          ? 'info'
                          : 'secondary'
                      }
                    >
                      {selectedJob.status}
                    </Badge>
                  </div>
                </div>

                <div>
                  <p className="text-xs font-medium text-muted-foreground">Updated At</p>
                  <p className="text-sm text-foreground font-mono mt-1 tabular-nums">
                    {formatDate(selectedJob.updated_at)}
                  </p>
                </div>
              </div>

              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <p className="text-xs font-medium text-muted-foreground">
                    Payload Parameters
                  </p>
                  <span className="text-xs text-muted-foreground font-mono">JSON</span>
                </div>
                <pre className="p-3.5 rounded-md border border-border bg-muted/40 overflow-x-auto text-xs leading-relaxed text-foreground font-mono">
                  {JSON.stringify(selectedJob.payload, null, 2)}
                </pre>
              </div>
            </div>
          )}
        </SheetContent>
      </Sheet>
    </div>
  )
}
