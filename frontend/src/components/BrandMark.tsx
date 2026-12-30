import React from 'react'

interface BrandMarkProps {
  className?: string
}

export const BrandMark: React.FC<BrandMarkProps> = ({ className = 'h-4 w-4' }) => {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={className}
      aria-hidden="true"
    >
      {/* Precision crop brackets */}
      <path
        d="M3.5 8.5V5C3.5 4.17157 4.17157 3.5 5 3.5H8.5M15.5 3.5H19C19.8284 3.5 20.5 4.17157 20.5 5V8.5M20.5 15.5V19C20.5 19.8284 19.8284 20.5 19 20.5H15.5M8.5 20.5H5C4.17157 20.5 3.5 19.8284 3.5 19V15.5"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
      />
      {/* Nested transformation planes */}
      <rect
        x="7"
        y="7"
        width="7.5"
        height="7.5"
        rx="1.5"
        fill="currentColor"
        fillOpacity="0.28"
        stroke="currentColor"
        strokeWidth="1.6"
      />
      <rect
        x="10.5"
        y="10.5"
        width="6.5"
        height="6.5"
        rx="1.4"
        fill="currentColor"
      />
    </svg>
  )
}
