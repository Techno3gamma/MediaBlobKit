import React from 'react'

interface LoginBackgroundProps {
  paused?: boolean
}

export const LoginBackground: React.FC<LoginBackgroundProps> = ({ paused = false }) => {
  return (
    <div
      aria-hidden="true"
      data-paused={paused ? 'true' : 'false'}
      className="mbk-bg-stage pointer-events-none fixed inset-0 overflow-hidden select-none"
    >
      {/* Volumetric light planes (emerald, azure, amber) */}
      <div
        className="mbk-anim-drift-a absolute -left-[12%] -top-[18%] h-[58vmax] w-[58vmax] rounded-full opacity-[0.14] blur-[90px] dark:opacity-[0.16]"
        style={{
          background:
            'radial-gradient(circle at 40% 40%, var(--chart-2) 0%, transparent 65%)',
          willChange: 'transform',
        }}
      />
      <div
        className="mbk-anim-drift-b absolute -bottom-[22%] -right-[10%] h-[54vmax] w-[54vmax] rounded-full opacity-[0.13] blur-[95px] dark:opacity-[0.15]"
        style={{
          background:
            'radial-gradient(circle at 55% 55%, var(--chart-1) 0%, transparent 66%)',
          willChange: 'transform',
        }}
      />
      <div
        className="mbk-anim-drift-c absolute left-[28%] top-[24%] h-[38vmax] w-[38vmax] rounded-full opacity-[0.07] blur-[100px] dark:opacity-[0.09]"
        style={{
          background:
            'radial-gradient(circle at 50% 50%, var(--chart-3) 0%, transparent 68%)',
          willChange: 'transform',
        }}
      />

      {/* Architectural coordinate grid with radial vignette mask */}
      <div
        className="absolute inset-0"
        style={{
          backgroundImage:
            'linear-gradient(to right, color-mix(in oklab, var(--foreground) 6%, transparent) 1px, transparent 1px), linear-gradient(to bottom, color-mix(in oklab, var(--foreground) 6%, transparent) 1px, transparent 1px)',
          backgroundSize: '48px 48px',
          maskImage:
            'radial-gradient(ellipse 80% 75% at 50% 50%, black 35%, transparent 100%)',
          WebkitMaskImage:
            'radial-gradient(ellipse 80% 75% at 50% 50%, black 35%, transparent 100%)',
        }}
      />

      {/* Subtle optical scanline sweep */}
      <div
        className="mbk-anim-scan absolute inset-x-0 top-0 h-24"
        style={{
          background:
            'linear-gradient(to bottom, transparent, color-mix(in oklab, var(--chart-2) 10%, transparent) 50%, color-mix(in oklab, var(--foreground) 14%, transparent) 51%, transparent 54%)',
          willChange: 'transform, opacity',
        }}
      />

      {/* Fine matte grain texture */}
      <div
        className="absolute inset-0 opacity-[0.03] dark:opacity-[0.04]"
        style={{
          backgroundImage: `url("data:image/svg+xml,%3Csvg viewBox='0 0 200 200' xmlns='http://www.w3.org/2000/svg'%3E%3Cfilter id='n'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='0.8' numOctaves='3' stitchTiles='stitch'/%3E%3C/filter%3E%3Crect width='100%25' height='100%25' filter='url(%23n)'/%3E%3C/svg%3E")`,
        }}
      />
    </div>
  )
}
