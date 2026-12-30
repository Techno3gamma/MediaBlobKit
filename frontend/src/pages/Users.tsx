import React, { useState, useEffect, useCallback } from 'react'
import { api } from '@/api/client'
import type { User, PaginatedResponse, Role } from '@/types/api'
import { formatDate } from '@/lib/utils'
import { useToast } from '@/context/ToastContext'
import { Button } from '@/components/ui/button'
import { ActionTooltip } from '@/components/ui/tooltip'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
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
  SheetFooter,
} from '@/components/ui/sheet'
import { ConfirmAlertDialog } from '@/components/ConfirmAlertDialog'
import { Pagination } from '@/components/ui/pagination'
import { RiAddLine, RiDeleteBin6Line, RiShieldStarFill, RiUser3Line, RiPencilLine } from '@remixicon/react'

export const UsersPage: React.FC = () => {
  const { toast } = useToast()
  const [users, setUsers] = useState<User[]>([])
  const [loading, setLoading] = useState(true)

  // Pagination State
  const [page, setPage] = useState(1)
  const [pageSize, setPageSize] = useState(10)
  const [totalItems, setTotalItems] = useState(0)
  const [totalPages, setTotalPages] = useState(1)

  // Create User Sheet
  const [isCreateOpen, setIsCreateOpen] = useState(false)
  const [newUsername, setNewUsername] = useState('')
  const [newPassword, setNewPassword] = useState('')
  const [newRole, setNewRole] = useState<Role>('user')
  const [createError, setCreateError] = useState('')
  const [creatingUser, setCreatingUser] = useState(false)

  // Edit User Sheet
  const [userToEdit, setUserToEdit] = useState<User | null>(null)
  const [editRole, setEditRole] = useState<Role>('user')
  const [editPassword, setEditPassword] = useState('')
  const [updatingUser, setUpdatingUser] = useState(false)
  const [editError, setEditError] = useState('')

  // User Delete State
  const [userToDelete, setUserToDelete] = useState<User | null>(null)
  const [deletingUser, setDeletingUser] = useState(false)

  const fetchUsers = useCallback(async () => {
    setLoading(true)
    try {
      const res = await api.get<PaginatedResponse<User>>(`/users?page=${page}&limit=${pageSize}`)
      setUsers(res.data.data)
      setTotalItems(res.data.total_items)
      setTotalPages(res.data.total_pages)
    } catch (e) {
      console.error(e)
    } finally {
      setLoading(false)
    }
  }, [page, pageSize])

  useEffect(() => {
    fetchUsers()
  }, [fetchUsers])

  const handleCreateUser = async (e: React.FormEvent) => {
    e.preventDefault()
    setCreateError('')
    setCreatingUser(true)
    try {
      await api.post('/users', {
        username: newUsername.trim(),
        password: newPassword,
        role: newRole,
      })
      toast({
        title: 'Account Provisioned',
        description: `User account "${newUsername}" created with role "${newRole}".`,
        variant: 'success',
      })
      setIsCreateOpen(false)
      setNewUsername('')
      setNewPassword('')
      fetchUsers()
    } catch (err: unknown) {
      let errMsg = 'Failed to create user'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        errMsg = resp?.data?.error || errMsg
      }
      setCreateError(errMsg)
      toast({
        title: 'Provisioning Failed',
        description: errMsg,
        variant: 'destructive',
      })
    } finally {
      setCreatingUser(false)
    }
  }

  const handleOpenEdit = (user: User) => {
    setUserToEdit(user)
    setEditRole(user.role)
    setEditPassword('')
    setEditError('')
  }

  const handleUpdateUser = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!userToEdit) return

    setUpdatingUser(true)
    setEditError('')
    try {
      const payload: { role?: Role; password?: string } = {
        role: editRole,
      }
      if (editPassword.trim()) {
        payload.password = editPassword.trim()
      }

      await api.patch(`/users/${userToEdit.id}`, payload)
      toast({
        title: 'Account Updated',
        description: `User account "${userToEdit.username}" updated successfully.`,
        variant: 'success',
      })
      setUserToEdit(null)
      fetchUsers()
    } catch (err: unknown) {
      let errMsg = 'Failed to update user'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        errMsg = resp?.data?.error || errMsg
      }
      setEditError(errMsg)
      toast({
        title: 'Update Error',
        description: errMsg,
        variant: 'destructive',
      })
    } finally {
      setUpdatingUser(false)
    }
  }

  const handleConfirmDeleteUser = async () => {
    if (!userToDelete) return
    setDeletingUser(true)
    try {
      await api.delete(`/users/${userToDelete.id}`)
      toast({
        title: 'User Deleted',
        description: `Account "${userToDelete.username}" has been removed.`,
        variant: 'success',
      })
      setUserToDelete(null)
      fetchUsers()
    } catch (err: unknown) {
      let errMsg = 'Failed to delete user'
      if (err && typeof err === 'object' && 'response' in err) {
        const resp = (err as { response?: { data?: { error?: string } } }).response
        errMsg = resp?.data?.error || errMsg
      }
      toast({
        title: 'Deletion Error',
        description: errMsg,
        variant: 'destructive',
      })
    } finally {
      setDeletingUser(false)
    }
  }

  return (
    <div className="mbk-page-enter flex-1 flex flex-col gap-6">
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-4 border-b border-border">
        <div>
          <h1 className="font-display text-3xl sm:text-[34px] font-medium tracking-tight text-foreground">
            User Management
          </h1>
          <p className="text-sm text-muted-foreground mt-1">
            Provision dashboard accounts, manage RBAC roles, and rotate passwords.
          </p>
        </div>

        <ActionTooltip label="Provision User" side="bottom">
          <Button
            onClick={() => setIsCreateOpen(true)}
            className="self-start sm:self-auto"
            size="icon-lg"
            aria-label="Provision User"
          >
            <RiAddLine className="h-4 w-4" />
          </Button>
        </ActionTooltip>
      </div>

      {loading ? (
        <div className="space-y-2">
          {[1, 2, 3].map((i) => (
            <Skeleton key={i} className="h-12 w-full rounded-md" />
          ))}
        </div>
      ) : (
        <div className="flex-1 flex flex-col gap-4">
          <div className="rounded-xl border border-border bg-card overflow-hidden">
            <Table>
              <TableHeader>
                <TableRow className="bg-muted/40">
                  <TableHead className="text-xs pl-4">Username</TableHead>
                  <TableHead className="text-xs">Role</TableHead>
                  <TableHead className="text-xs">User ID</TableHead>
                  <TableHead className="text-xs">Created</TableHead>
                  <TableHead className="text-right text-xs pr-4">Actions</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {users.map((u) => (
                  <TableRow key={u.id}>
                    <TableCell className="font-medium text-sm text-foreground pl-4">
                      <div className="flex items-center gap-2">
                        {u.role === 'su' ? (
                          <RiShieldStarFill className="h-4 w-4 text-amber-500" />
                        ) : (
                          <RiUser3Line className="h-4 w-4 text-muted-foreground" />
                        )}
                        <span>{u.username}</span>
                      </div>
                    </TableCell>
                    <TableCell>
                      <span className="text-xs uppercase font-mono font-medium text-foreground">
                        {u.role}
                      </span>
                    </TableCell>
                    <TableCell className="text-muted-foreground text-xs font-mono">{u.id}</TableCell>
                    <TableCell className="text-muted-foreground text-sm tabular-nums">{formatDate(u.created_at)}</TableCell>
                    <TableCell className="text-right pr-4">
                      <div className="flex items-center justify-end gap-1">
                        <ActionTooltip label="Edit Role / Password" side="top">
                          <Button
                            variant="ghost"
                            size="icon-xs"
                            onClick={() => handleOpenEdit(u)}
                            aria-label={`Edit ${u.username}`}
                          >
                            <RiPencilLine className="h-3.5 w-3.5" />
                          </Button>
                        </ActionTooltip>
                        {u.role !== 'su' && (
                          <ActionTooltip label="Delete User" side="top">
                            <Button
                              variant="ghost"
                              size="icon-xs"
                              onClick={() => setUserToDelete(u)}
                              className="text-muted-foreground hover:text-destructive"
                              aria-label={`Delete ${u.username}`}
                            >
                              <RiDeleteBin6Line className="h-3.5 w-3.5" />
                            </Button>
                          </ActionTooltip>
                        )}
                      </div>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>

          <Pagination
            className="mt-auto"
            currentPage={page}
            totalPages={totalPages}
            totalItems={totalItems}
            pageSize={pageSize}
            onPageChange={(newPage) => setPage(newPage)}
            onPageSizeChange={(newSize) => {
              setPageSize(newSize)
              setPage(1)
            }}
          />
        </div>
      )}

      <ConfirmAlertDialog
        open={!!userToDelete}
        onClose={() => setUserToDelete(null)}
        onConfirm={handleConfirmDeleteUser}
        loading={deletingUser}
        variant="destructive"
        title="Delete User Account"
        description={`Are you sure you want to delete user account "${userToDelete?.username}"? The user will immediately lose access to this workspace.`}
        confirmText="Delete User"
      />

      {/* Edit User Sheet */}
      <Sheet open={!!userToEdit} onOpenChange={(nextOpen) => !nextOpen && !updatingUser && setUserToEdit(null)}>
        <SheetContent side="right" className="w-full sm:max-w-md p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight">
              Edit User
            </SheetTitle>
            <SheetDescription className="text-sm">
              Update role assignment or reset password for {userToEdit?.username}.
            </SheetDescription>
          </SheetHeader>

          <form onSubmit={handleUpdateUser} className="flex flex-1 flex-col min-h-0">
            <div className="flex-1 overflow-y-auto px-6 py-5 space-y-4">
              {editError && (
                <div className="p-3 rounded-md bg-destructive/10 border border-destructive/30 text-destructive text-xs font-medium">
                  {editError}
                </div>
              )}

              <div className="space-y-1.5">
                <Label htmlFor="edit-user-role" className="text-xs">Role Permission</Label>
                <select
                  id="edit-user-role"
                  value={editRole}
                  onChange={(e) => setEditRole(e.target.value as Role)}
                  className="w-full h-9 rounded-lg border border-input bg-background px-3 text-xs text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <option value="user">User (Standard Access)</option>
                  <option value="admin">Admin (Project Owner &amp; Team Manager)</option>
                </select>
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="edit-user-password" className="text-xs">Reset Password (Optional)</Label>
                <Input
                  id="edit-user-password"
                  type="password"
                  placeholder="Leave blank to keep existing password"
                  value={editPassword}
                  onChange={(e) => setEditPassword(e.target.value)}
                  className="h-9 text-xs"
                />
              </div>
            </div>

            <SheetFooter className="border-t border-border bg-muted/30 px-6 py-3.5 flex-row justify-end gap-2">
              <Button type="button" variant="outline" size="sm" onClick={() => setUserToEdit(null)} disabled={updatingUser}>
                Cancel
              </Button>
              <Button type="submit" size="sm" disabled={updatingUser}>
                {updatingUser ? 'Updating...' : 'Save Changes'}
              </Button>
            </SheetFooter>
          </form>
        </SheetContent>
      </Sheet>

      {/* Create User Sheet */}
      <Sheet open={isCreateOpen} onOpenChange={(nextOpen) => !nextOpen && !creatingUser && setIsCreateOpen(false)}>
        <SheetContent side="right" className="w-full sm:max-w-md p-0 gap-0">
          <SheetHeader className="border-b border-border px-6 py-4">
            <SheetTitle className="text-base font-semibold tracking-tight">
              Provision New Account
            </SheetTitle>
            <SheetDescription className="text-xs">
              Create a dashboard operator or admin account.
            </SheetDescription>
          </SheetHeader>

          <form onSubmit={handleCreateUser} className="flex flex-1 flex-col min-h-0">
            <div className="flex-1 overflow-y-auto px-6 py-5 space-y-4">
              {createError && (
                <div className="p-3 rounded-md bg-destructive/10 border border-destructive/30 text-destructive text-xs font-medium">
                  {createError}
                </div>
              )}

              <div className="space-y-1.5">
                <Label htmlFor="create-username" className="text-xs">Username</Label>
                <Input
                  id="create-username"
                  type="text"
                  placeholder="backend_service"
                  value={newUsername}
                  onChange={(e) => setNewUsername(e.target.value)}
                  required
                  className="h-9 text-xs font-mono"
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="create-password" className="text-xs">Password</Label>
                <Input
                  id="create-password"
                  type="password"
                  placeholder="Enter secure password"
                  value={newPassword}
                  onChange={(e) => setNewPassword(e.target.value)}
                  required
                  className="h-9 text-xs"
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="create-role" className="text-xs">Role Permission</Label>
                <select
                  id="create-role"
                  value={newRole}
                  onChange={(e) => setNewRole(e.target.value as Role)}
                  className="w-full h-9 rounded-lg border border-input bg-background px-3 text-xs text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <option value="user">User (Standard Access)</option>
                  <option value="admin">Admin (Project Owner &amp; Team Manager)</option>
                </select>
              </div>
            </div>

            <SheetFooter className="border-t border-border bg-muted/30 px-6 py-3.5 flex-row justify-end gap-2">
              <Button type="button" variant="outline" size="sm" onClick={() => setIsCreateOpen(false)} disabled={creatingUser}>
                Cancel
              </Button>
              <Button type="submit" size="sm" disabled={creatingUser || !newUsername.trim() || !newPassword}>
                {creatingUser ? 'Provisioning...' : 'Create Account'}
              </Button>
            </SheetFooter>
          </form>
        </SheetContent>
      </Sheet>
    </div>
  )
}
