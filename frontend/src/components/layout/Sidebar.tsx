import React from 'react'
import { NavLink, Link, useMatch } from 'react-router-dom'
import {
  RiFolder3Fill,
  RiFolder3Line,
  RiImage2Fill,
  RiImage2Line,
  RiPulseFill,
  RiPulseLine,
  RiSettings3Fill,
  RiSettings3Line,
  RiGroupFill,
  RiGroupLine,
  RiLogoutBoxRLine,
  RiMenuFoldLine,
  RiMenuUnfoldLine,
  RiSunFill,
  RiMoonClearFill,
  type RemixiconComponentType,
} from '@remixicon/react'
import { BrandMark } from '@/components/BrandMark'
import { useAuth } from '@/context/AuthContext'
import { useTheme } from '@/context/ThemeContext'
import { useToast } from '@/context/ToastContext'
import { cn } from '@/lib/utils'
import { Button } from '@/components/ui/button'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
} from '@/components/ui/sheet'
import {
  ActionTooltip,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from '@/components/ui/tooltip'

interface SidebarProps {
  isCollapsed: boolean
  setIsCollapsed: React.Dispatch<React.SetStateAction<boolean>>
  isOpenMobile: boolean
  setIsOpenMobile: (open: boolean) => void
}

interface NavItem {
  to: string
  label: string
  icon: RemixiconComponentType
  activeIcon: RemixiconComponentType
}

const SidebarNavItem: React.FC<{
  item: NavItem
  collapsed: boolean
  onNavigate: () => void
}> = ({ item, collapsed, onNavigate }) => {
  const match = useMatch({ path: item.to, end: false })
  const isActive = Boolean(match)
  const Icon = isActive ? item.activeIcon : item.icon

  const linkNode = (
    <NavLink
      to={item.to}
      onClick={onNavigate}
      aria-label={collapsed ? item.label : undefined}
      className={cn(
        'flex shrink-0 items-center rounded-lg text-sm transition-colors border',
        collapsed ? 'mx-auto h-10 w-10 justify-center' : 'w-full gap-2.5 px-3 py-2',
        isActive
          ? 'bg-background text-foreground border-border font-medium shadow-2xs'
          : 'text-muted-foreground border-transparent hover:bg-sidebar-accent hover:text-sidebar-accent-foreground'
      )}
    >
      <Icon
        className={cn(
          'h-[18px] w-[18px] shrink-0',
          isActive ? 'text-foreground' : 'text-muted-foreground'
        )}
      />
      {!collapsed && <span className="truncate">{item.label}</span>}
    </NavLink>
  )

  if (collapsed) {
    return (
      <Tooltip>
        <TooltipTrigger asChild>{linkNode}</TooltipTrigger>
        <TooltipContent side="right" sideOffset={8} className="text-xs">
          {item.label}
        </TooltipContent>
      </Tooltip>
    )
  }

  return linkNode
}

export const Sidebar: React.FC<SidebarProps> = ({
  isCollapsed,
  setIsCollapsed,
  isOpenMobile,
  setIsOpenMobile,
}) => {
  const { user, logout } = useAuth()
  const { resolvedTheme, toggleTheme } = useTheme()
  const { toast } = useToast()

  const mainNav: NavItem[] = [
    { to: '/projects', label: 'Projects', icon: RiFolder3Line, activeIcon: RiFolder3Fill },
    { to: '/media', label: 'Media Gallery', icon: RiImage2Line, activeIcon: RiImage2Fill },
    { to: '/jobs', label: 'Job Monitor', icon: RiPulseLine, activeIcon: RiPulseFill },
    { to: '/settings', label: 'Storage & Settings', icon: RiSettings3Line, activeIcon: RiSettings3Fill },
  ]

  const role = (user?.role || '').toLowerCase()
  if (role === 'su' || role === 'admin') {
    mainNav.push({ to: '/users', label: 'Users', icon: RiGroupLine, activeIcon: RiGroupFill })
  }

  const handleLogout = () => {
    logout()
    toast({
      title: 'Signed Out',
      description: 'You have been signed out of your workspace.',
      variant: 'default',
    })
  }

  const renderNavContent = (mobile = false) => {
    const collapsed = !mobile && isCollapsed
    return (
      <div className="flex h-full flex-col justify-between bg-sidebar text-sidebar-foreground overflow-hidden">
        <div className="min-w-0">
          <div
            className={cn(
              'flex h-14 items-center border-b border-sidebar-border',
              collapsed ? 'justify-center px-2' : 'justify-between px-4'
            )}
          >
            <Link
              to="/projects"
              onClick={() => setIsOpenMobile(false)}
              className="flex items-center gap-2.5 min-w-0"
              title="MediaBlobKit"
            >
              <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-foreground text-background">
                <BrandMark className="h-4.5 w-4.5" />
              </div>

              {!collapsed && (
                <span className="text-[15px] font-semibold tracking-tight truncate">
                  MediaBlobKit
                </span>
              )}
            </Link>

            {!mobile && !collapsed && (
              <ActionTooltip label="Collapse Sidebar" side="right">
                <Button
                  variant="ghost"
                  size="icon-sm"
                  onClick={() => setIsCollapsed(true)}
                  aria-label="Collapse Sidebar"
                  className="text-muted-foreground hover:text-foreground shrink-0"
                >
                  <RiMenuFoldLine className="h-4 w-4" />
                </Button>
              </ActionTooltip>
            )}
          </div>

          <nav aria-label="Workspace navigation" className="flex flex-col gap-1.5 p-2.5">
            {mainNav.map((item) => (
              <SidebarNavItem
                key={item.to}
                item={item}
                collapsed={collapsed}
                onNavigate={() => setIsOpenMobile(false)}
              />
            ))}
          </nav>
        </div>

        <div className="border-t border-sidebar-border p-3">
          {!collapsed ? (
            <div className="flex items-center justify-between gap-2 px-1">
              <div className="min-w-0">
                <p className="truncate text-sm font-medium text-foreground">
                  {user?.username}
                </p>
                <span className="inline-block font-mono text-xs uppercase text-muted-foreground">
                  {user?.role}
                </span>
              </div>
              <div className="flex items-center gap-1 shrink-0">
                <ActionTooltip
                  label={`Switch to ${resolvedTheme === 'dark' ? 'Light' : 'Dark'} Mode`}
                  side="top"
                >
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    onClick={toggleTheme}
                    aria-label="Toggle theme"
                    className="text-muted-foreground hover:text-foreground"
                  >
                    {resolvedTheme === 'dark' ? (
                      <RiSunFill className="h-4 w-4" />
                    ) : (
                      <RiMoonClearFill className="h-4 w-4" />
                    )}
                  </Button>
                </ActionTooltip>
                <ActionTooltip label="Sign Out" side="top">
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    onClick={handleLogout}
                    aria-label="Sign out"
                    className="text-muted-foreground hover:text-destructive"
                  >
                    <RiLogoutBoxRLine className="h-[18px] w-[18px]" />
                  </Button>
                </ActionTooltip>
              </div>
            </div>
          ) : (
            <div className="flex flex-col items-center gap-1.5">
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={() => setIsCollapsed(false)}
                    aria-label="Expand Sidebar"
                    className="h-10 w-10 text-muted-foreground hover:text-foreground"
                  >
                    <RiMenuUnfoldLine className="h-[18px] w-[18px]" />
                  </Button>
                </TooltipTrigger>
                <TooltipContent side="right" sideOffset={8} className="text-xs">
                  Expand Sidebar
                </TooltipContent>
              </Tooltip>

              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={toggleTheme}
                    aria-label="Toggle theme"
                    className="h-10 w-10 text-muted-foreground hover:text-foreground"
                  >
                    {resolvedTheme === 'dark' ? (
                      <RiSunFill className="h-[18px] w-[18px]" />
                    ) : (
                      <RiMoonClearFill className="h-[18px] w-[18px]" />
                    )}
                  </Button>
                </TooltipTrigger>
                <TooltipContent side="right" sideOffset={8} className="text-xs">
                  Switch to {resolvedTheme === 'dark' ? 'Light' : 'Dark'} Mode
                </TooltipContent>
              </Tooltip>

              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={handleLogout}
                    aria-label="Sign out"
                    className="h-10 w-10 text-muted-foreground hover:text-destructive"
                  >
                    <RiLogoutBoxRLine className="h-[18px] w-[18px]" />
                  </Button>
                </TooltipTrigger>
                <TooltipContent side="right" sideOffset={8} className="text-xs">
                  Sign out ({user?.username})
                </TooltipContent>
              </Tooltip>
            </div>
          )}
        </div>
      </div>
    )
  }

  return (
    <>
      <aside
        className={cn(
          'hidden md:flex flex-col border-r border-sidebar-border bg-sidebar shrink-0 h-screen sticky top-0 overflow-hidden transition-[width] duration-200 z-20',
          isCollapsed ? 'w-16' : 'w-60'
        )}
      >
        {renderNavContent(false)}
      </aside>

      <Sheet open={isOpenMobile} onOpenChange={setIsOpenMobile}>
        <SheetContent side="left" className="w-64 p-0 sm:max-w-64" showCloseButton>
          <SheetHeader className="sr-only">
            <SheetTitle>Workspace Navigation</SheetTitle>
          </SheetHeader>
          {renderNavContent(true)}
        </SheetContent>
      </Sheet>
    </>
  )
}
