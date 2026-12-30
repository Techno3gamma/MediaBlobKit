import React, { useState } from 'react'
import { isAxiosError } from 'axios'
import { useAuth } from '@/context/AuthContext'
import { useTheme } from '@/context/ThemeContext'
import { LoginForm } from '@/components/login-form'
import { LoginBackground } from '@/components/LoginBackground'
import { Button } from '@/components/ui/button'
import { ActionTooltip } from '@/components/ui/tooltip'
import { RiMoonClearFill, RiPauseMiniFill, RiPlayMiniFill, RiSunFill } from '@remixicon/react'

export const Login: React.FC = () => {
  const { login } = useAuth()
  const { resolvedTheme, toggleTheme } = useTheme()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [motionPaused, setMotionPaused] = useState(false)

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setError('')
    setLoading(true)
    try {
      await login(username, password)
    } catch (err) {
      const invalidCredentials =
        isAxiosError(err) &&
        err.response?.status === 401 &&
        err.config?.url === '/auth/login'
      setError(
        invalidCredentials
          ? 'Invalid credentials. Please verify your username and password.'
          : 'Could not sign in. Please try again.'
      )
    } finally {
      setLoading(false)
    }
  }

  return (
    <div className="relative flex min-h-svh flex-col items-center justify-center overflow-hidden bg-background p-6 md:p-10">
      <LoginBackground paused={motionPaused} />

      <div className="fixed right-4 top-4 z-20 flex items-center gap-1.5 rounded-xl border border-border/70 bg-background/70 p-1 backdrop-blur-md md:right-6 md:top-6">
        <ActionTooltip
          label={motionPaused ? 'Play background animation' : 'Pause background animation'}
          side="bottom"
        >
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={() => setMotionPaused((prev) => !prev)}
            aria-label={motionPaused ? 'Play background animation' : 'Pause background animation'}
          >
            {motionPaused ? (
              <RiPlayMiniFill className="h-4 w-4" aria-hidden="true" />
            ) : (
              <RiPauseMiniFill className="h-4 w-4" aria-hidden="true" />
            )}
          </Button>
        </ActionTooltip>

        <ActionTooltip
          label={`Switch to ${resolvedTheme === 'dark' ? 'Light' : 'Dark'} Mode`}
          side="bottom"
        >
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={toggleTheme}
            aria-label="Toggle color theme"
          >
            {resolvedTheme === 'dark' ? (
              <RiSunFill className="h-4 w-4" aria-hidden="true" />
            ) : (
              <RiMoonClearFill className="h-4 w-4" aria-hidden="true" />
            )}
          </Button>
        </ActionTooltip>
      </div>

      <main className="relative z-10 w-full max-w-[400px] mbk-anim-enter">
        <LoginForm
          className="w-full"
          username={username}
          password={password}
          loading={loading}
          error={error}
          onUsernameChange={setUsername}
          onPasswordChange={setPassword}
          onFormSubmit={handleSubmit}
        />
      </main>
    </div>
  )
}
