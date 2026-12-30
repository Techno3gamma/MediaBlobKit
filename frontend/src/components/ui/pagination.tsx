import React from 'react'
import { RiArrowLeftSLine, RiArrowRightSLine } from '@remixicon/react'
import { Button } from '@/components/ui/button'
import { ActionTooltip } from '@/components/ui/tooltip'

interface PaginationProps {
  currentPage: number
  totalPages: number
  totalItems: number
  pageSize: number
  onPageChange: (page: number) => void
  onPageSizeChange?: (size: number) => void
  compact?: boolean
  className?: string
}

export const Pagination: React.FC<PaginationProps> = ({
  currentPage,
  totalPages,
  totalItems,
  pageSize,
  onPageChange,
  onPageSizeChange,
  compact = false,
  className = '',
}) => {
  if (totalItems <= 0) return null

  const start = (currentPage - 1) * pageSize + 1
  const end = Math.min(currentPage * pageSize, totalItems)

  return (
    <nav
      aria-label="Pagination"
      className={`flex items-center gap-3 pt-4 border-t border-border/60 text-sm text-muted-foreground select-none ${compact ? 'flex-wrap justify-end' : 'flex-col sm:flex-row justify-between'} ${className}`}
    >
      <div className="flex items-center gap-3">
        {!compact && (
          <span>
            Showing <strong className="text-foreground font-mono">{start}</strong> to{' '}
            <strong className="text-foreground font-mono">{end}</strong> of{' '}
            <strong className="text-foreground font-mono">{totalItems}</strong>
          </span>
        )}

        {onPageSizeChange && (
          <div className={`flex items-center gap-2 ${compact ? '' : 'ml-1 pl-3 border-l border-border/60'}`}>
            <span className="text-xs text-muted-foreground">Per page</span>
            <select
              aria-label="Entries per page"
              value={pageSize}
              onChange={(e) => onPageSizeChange(Number(e.target.value))}
              className="h-8 rounded-lg bg-background border border-input text-foreground text-xs font-mono px-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              <option value="10">10</option>
              <option value="20">20</option>
              <option value="50">50</option>
            </select>
          </div>
        )}
      </div>

      <div className="flex items-center gap-2">
        <span className="font-mono text-xs mr-1">
          Page {currentPage} of {Math.max(1, totalPages)}
        </span>

        <ActionTooltip label="Previous Page" side="top">
          <Button
            variant="outline"
            size="sm"
            onClick={() => onPageChange(currentPage - 1)}
            disabled={currentPage <= 1}
            className="h-8 w-8 p-0"
            aria-label="Previous Page"
          >
            <RiArrowLeftSLine className="h-4 w-4" />
          </Button>
        </ActionTooltip>

        <ActionTooltip label="Next Page" side="top">
          <Button
            variant="outline"
            size="sm"
            onClick={() => onPageChange(currentPage + 1)}
            disabled={currentPage >= totalPages}
            className="h-8 w-8 p-0"
            aria-label="Next Page"
          >
            <RiArrowRightSLine className="h-4 w-4" />
          </Button>
        </ActionTooltip>
      </div>
    </nav>
  )
}
