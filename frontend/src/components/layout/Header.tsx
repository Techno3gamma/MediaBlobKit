import React from 'react'
import { Link } from 'react-router-dom'
import { useTheme } from '@/context/ThemeContext'
import { Button } from '@/components/ui/button'
import { ActionTooltip } from '@/components/ui/tooltip'
import {
  RiMenuLine,
  RiSunFill,
  RiMoonClearFill,
} from '@remixicon/react'
import { BrandMark } from '@/components/BrandMark'

interface HeaderProps {
  isCollapsed: boolean
  setIsCollapsed: React.Dispatch<React.SetStateAction<boolean>>
  isOpenMobile: boolean
  setIsOpenMobile: (open: boolean) => void
}

export const Header: React.FC<HeaderProps> = ({
  setIsOpenMobile,
}) => {
  const { resolvedTheme, toggleTheme } = useTheme()

  return (
    <header className="md:hidden h-14 border-b border-border bg-background/85 backdrop-blur-md sticky top-0 z-30 px-4 flex items-center justify-between gap-4 select-none">
      <div className="flex items-center gap-3 min-w-0">
        <ActionTooltip label="Open Navigation" side="bottom">
          <Button
            variant="outline"
            size="icon-sm"
            onClick={() => setIsOpenMobile(true)}
            aria-label="Open Navigation"
          >
            <RiMenuLine className="h-4 w-4" />
          </Button>
        </ActionTooltip>

        <Link
          to="/projects"
          className="flex items-center gap-2 text-foreground min-w-0"
        >
          <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md bg-foreground text-background">
            <BrandMark className="h-4 w-4" />
          </div>
          <span className="text-sm font-semibold tracking-tight truncate">
            MediaBlobKit
          </span>
        </Link>
      </div>

      <ActionTooltip label={`Switch to ${resolvedTheme === 'dark' ? 'Light' : 'Dark'} Mode`} side="bottom">
        <Button
          variant="outline"
          size="icon-sm"
          onClick={toggleTheme}
          aria-label="Toggle theme"
        >
          {resolvedTheme === 'dark' ? (
            <RiSunFill className="h-4 w-4" />
          ) : (
            <RiMoonClearFill className="h-4 w-4" />
          )}
        </Button>
      </ActionTooltip>
    </header>
  )
}
