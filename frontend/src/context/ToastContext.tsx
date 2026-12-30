import React, { createContext, useContext, useState, useCallback } from 'react'
import { RiCheckboxCircleFill, RiErrorWarningFill, RiInformationFill, RiCloseLine } from '@remixicon/react'
import { cn } from '@/lib/utils'

export type ToastVariant = 'default' | 'success' | 'destructive' | 'info'

export interface ToastItem {
  id: string
  title?: string
  description?: React.ReactNode
  variant?: ToastVariant
  duration?: number
}

interface ToastContextType {
  toast: (options: Omit<ToastItem, 'id'>) => string
  dismiss: (id: string) => void
  toasts: ToastItem[]
}

const ToastContext = createContext<ToastContextType | undefined>(undefined)

export const ToastProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [toasts, setToasts] = useState<ToastItem[]>([])

  const dismiss = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id))
  }, [])

  const toast = useCallback(
    ({ title, description, variant = 'default', duration = 3500 }: Omit<ToastItem, 'id'>) => {
      const id = Math.random().toString(36).slice(2, 9)
      const newToast: ToastItem = { id, title, description, variant, duration }

      setToasts((prev) => [...prev, newToast])

      if (duration > 0) {
        setTimeout(() => {
          dismiss(id)
        }, duration)
      }

      return id
    },
    [dismiss]
  )

  return (
    <ToastContext.Provider value={{ toast, dismiss, toasts }}>
      {children}
      <Toaster toasts={toasts} dismiss={dismiss} />
    </ToastContext.Provider>
  )
}

export const useToast = () => {
  const context = useContext(ToastContext)
  if (!context) {
    throw new Error('useToast must be used within a ToastProvider')
  }
  return context
}

export const Toaster: React.FC<{ toasts: ToastItem[]; dismiss: (id: string) => void }> = ({
  toasts,
  dismiss,
}) => {
  if (toasts.length === 0) return null

  return (
    <div className="fixed bottom-4 right-4 z-[60] flex flex-col gap-2 max-w-sm w-full pointer-events-none p-4 sm:p-0">
      {toasts.map((t) => {
        const isSuccess = t.variant === 'success'
        const isDestructive = t.variant === 'destructive'
        const isInfo = t.variant === 'info'

        return (
          <div
            key={t.id}
            className={cn(
              'pointer-events-auto flex items-start gap-3 p-3.5 rounded-lg border bg-popover text-popover-foreground shadow-sm transition-all animate-in slide-in-from-bottom-4 duration-150 text-xs',
              isDestructive
                ? 'border-destructive/40'
                : isSuccess
                ? 'border-emerald-500/35'
                : isInfo
                ? 'border-sky-500/35'
                : 'border-border'
            )}
          >
            <div className="shrink-0 mt-0.5">
              {isSuccess && <RiCheckboxCircleFill className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />}
              {isDestructive && <RiErrorWarningFill className="h-4 w-4 text-destructive" />}
              {isInfo && <RiInformationFill className="h-4 w-4 text-sky-600 dark:text-sky-400" />}
              {!isSuccess && !isDestructive && !isInfo && (
                <RiInformationFill className="h-4 w-4 text-foreground" />
              )}
            </div>

            <div className="flex-1 min-w-0 space-y-0.5">
              {t.title && <p className="font-medium text-foreground leading-tight">{t.title}</p>}
              {t.description && (
                <div className="text-muted-foreground text-[11px] leading-relaxed break-words">
                  {t.description}
                </div>
              )}
            </div>

            <button
              onClick={() => dismiss(t.id)}
              className="shrink-0 text-muted-foreground hover:text-foreground transition-colors p-0.5 rounded"
              aria-label="Dismiss notification"
            >
              <RiCloseLine className="h-3.5 w-3.5" />
            </button>
          </div>
        )
      })}
    </div>
  )
}
