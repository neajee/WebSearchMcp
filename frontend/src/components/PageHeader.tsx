import type { ReactNode } from 'react'

interface PageHeaderProps {
  eyebrow: string
  title: string
  description?: string
  children?: ReactNode
}

export function PageHeader({ eyebrow, title, description, children }: PageHeaderProps) {
  return (
    <div className="mb-6 flex flex-wrap items-end justify-between gap-6 max-md:mb-5 max-md:items-start max-md:gap-4">
      <div className="min-w-0">
        <span className="eyebrow">{eyebrow}</span>
        <h1 className="mt-[7px] text-[29px] leading-[1.2] font-semibold tracking-[-0.035em] max-md:text-[26px]">
          {title}
        </h1>
        {description ? (
          <p className="mt-2 mb-0 max-w-[620px] text-sm leading-[1.6] text-fg-3">{description}</p>
        ) : null}
      </div>
      {children ? (
        <div className="flex flex-wrap items-center gap-2.5 max-md:w-full">{children}</div>
      ) : null}
    </div>
  )
}

interface SectionHeadingProps {
  eyebrow?: string
  title: string
  aside?: ReactNode
}

export function SectionHeading({ eyebrow, title, aside }: SectionHeadingProps) {
  return (
    <div className="mb-4 flex items-start justify-between gap-3">
      <div>
        {eyebrow ? <span className="eyebrow">{eyebrow}</span> : null}
        <h2 className="mt-1 mb-0 text-base leading-[1.35] font-semibold tracking-[-0.015em]">
          {title}
        </h2>
      </div>
      {aside ? <div className="flex shrink-0 items-center gap-2 pt-0.5">{aside}</div> : null}
    </div>
  )
}
