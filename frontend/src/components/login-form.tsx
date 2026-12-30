import React, { useState } from 'react'
import { cn } from '@/lib/utils'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import {
  Field,
  FieldGroup,
  FieldLabel,
} from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import {
  RiErrorWarningFill,
  RiArrowRightLine,
  RiEyeLine,
  RiEyeOffLine,
  RiLoader4Line,
} from '@remixicon/react'
import { BrandMark } from '@/components/BrandMark'

interface LoginFormProps extends React.ComponentProps<'div'> {
  username: string
  password: string
  loading: boolean
  error: string
  onUsernameChange: (value: string) => void
  onPasswordChange: (value: string) => void
  onFormSubmit: (e: React.FormEvent) => void
}

export function LoginForm({
  className,
  username,
  password,
  loading,
  error,
  onUsernameChange,
  onPasswordChange,
  onFormSubmit,
  ...props
}: LoginFormProps) {
  const [showPassword, setShowPassword] = useState(false)

  return (
    <div className={cn('flex flex-col', className)} {...props}>
      <Card className="relative overflow-hidden rounded-xl border-border/90 bg-card/90 p-0 backdrop-blur-xl shadow-[0_20px_50px_-18px_rgba(0,0,0,0.16)] dark:bg-card/85 dark:shadow-[0_24px_60px_-15px_rgba(0,0,0,0.75)]">
        <CardContent className="p-0">
          <form
            onSubmit={onFormSubmit}
            aria-labelledby="login-heading"
            className="flex flex-col justify-center p-6 sm:p-8"
          >
            <FieldGroup className="gap-5">
              <div className="flex flex-col gap-2">
                <div className="mb-1 flex items-center gap-2.5">
                  <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-foreground text-background">
                    <BrandMark className="h-4.5 w-4.5" />
                  </div>
                  <span className="text-[15px] font-semibold tracking-tight text-foreground">
                    MediaBlobKit
                  </span>
                </div>

                <h1
                  id="login-heading"
                  className="font-display text-3xl sm:text-[34px] font-medium tracking-tight text-foreground"
                >
                  Sign in
                </h1>
                <p className="text-sm text-muted-foreground">
                  Enter your workspace credentials to continue.
                </p>
              </div>

              {error && (
                <div
                  role="alert"
                  aria-live="assertive"
                  className="flex items-start gap-2.5 rounded-lg border border-destructive/30 bg-destructive/10 px-3.5 py-2.5 text-sm font-medium text-destructive"
                >
                  <RiErrorWarningFill className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
                  <span>{error}</span>
                </div>
              )}

              <Field>
                <FieldLabel htmlFor="username" className="text-sm font-medium">
                  Username
                </FieldLabel>
                <Input
                  id="username"
                  name="username"
                  type="text"
                  placeholder="admin"
                  value={username}
                  onChange={(e) => onUsernameChange(e.target.value)}
                  className="h-10 bg-background/70 md:text-sm"
                  required
                  autoComplete="username"
                  spellCheck={false}
                  autoCorrect="off"
                  autoCapitalize="none"
                  enterKeyHint="next"
                  aria-invalid={error ? true : undefined}
                  autoFocus
                />
              </Field>

              <Field>
                <FieldLabel htmlFor="password" className="text-sm font-medium">
                  Password
                </FieldLabel>
                <div className="relative">
                  <Input
                    id="password"
                    name="password"
                    type={showPassword ? 'text' : 'password'}
                    value={password}
                    onChange={(e) => onPasswordChange(e.target.value)}
                    className="h-10 bg-background/70 pr-10 md:text-sm"
                    required
                    autoComplete="current-password"
                    enterKeyHint="done"
                    aria-invalid={error ? true : undefined}
                  />
                  <button
                    type="button"
                    onClick={() => setShowPassword((prev) => !prev)}
                    className="absolute right-2 top-1/2 -translate-y-1/2 rounded-md p-1.5 text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    aria-pressed={showPassword}
                    aria-label={showPassword ? 'Hide password' : 'Show password'}
                  >
                    {showPassword ? (
                      <RiEyeOffLine className="h-4 w-4" aria-hidden="true" />
                    ) : (
                      <RiEyeLine className="h-4 w-4" aria-hidden="true" />
                    )}
                  </button>
                </div>
              </Field>

              <Field className="pt-1">
                <Button
                  type="submit"
                  className="group/submit h-10 w-full text-sm font-medium"
                  disabled={loading}
                >
                  {loading ? (
                    <>
                      <RiLoader4Line
                        className="h-4 w-4 motion-safe:animate-spin"
                        aria-hidden="true"
                      />
                      <span>Signing in...</span>
                    </>
                  ) : (
                    <>
                      <span>Sign in</span>
                      <RiArrowRightLine
                        className="h-4 w-4 transition-transform group-hover/submit:translate-x-0.5"
                        aria-hidden="true"
                      />
                    </>
                  )}
                </Button>
              </Field>
            </FieldGroup>
          </form>
        </CardContent>
      </Card>
    </div>
  )
}
