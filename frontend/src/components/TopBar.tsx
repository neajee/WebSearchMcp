import { Radar } from 'lucide-react'
import type { ViewName } from '../types'
import { cx } from '../lib/dom'

const TABS: Array<{ id: ViewName; label: string }> = [
  { id: 'admin', label: '管理后台' },
  { id: 'cache', label: '缓存' },
  { id: 'fetches', label: '抓取记录' },
  { id: 'logs', label: '日志' },
  { id: 'settings', label: '设置' },
]

interface TopBarProps {
  view: ViewName
  onNavigate: (view: ViewName) => void
}

export function TopBar({ view, onNavigate }: TopBarProps) {
  return (
    <header className="sticky top-0 z-40 border-b border-line bg-bg/80 backdrop-blur-xl backdrop-saturate-150">
      <div className="mx-auto flex h-16 max-w-[1400px] items-stretch gap-7 px-7 max-md:h-auto max-md:min-h-14 max-md:flex-wrap max-md:gap-x-3 max-md:px-4 max-md:pt-2">
        <a
          className="flex shrink-0 items-center gap-2.5 text-fg no-underline max-md:h-10"
          href="#overview"
          aria-label="WebSearch 控制台"
          onClick={(event) => {
            event.preventDefault()
            onNavigate('overview')
          }}
        >
          <span
            className="grid size-[30px] place-items-center rounded-[9px] bg-gradient-to-b from-[#1f1f23] to-[#151518] text-accent shadow-[inset_0_0_0_1px_rgba(255,255,255,0.08),0_1px_2px_rgba(0,0,0,0.4)]"
            aria-hidden="true"
          >
            <Radar size={17} strokeWidth={2.1} />
          </span>
          <span className="text-[14.5px] font-semibold tracking-[-0.015em]">WebSearch</span>
        </a>

        <nav
          className="flex min-w-0 flex-1 items-stretch gap-0.5 overflow-x-auto [scrollbar-width:none] max-md:order-3 max-md:mx-[-4px] max-md:h-[42px] max-md:flex-[0_0_100%] max-md:px-1"
          aria-label="控制台导航"
        >
          {TABS.map((tab) => {
            const active = view === tab.id
            return (
              <button
                key={tab.id}
                type="button"
                className={cx(
                  'relative cursor-pointer px-3.5 text-[13.5px] font-medium whitespace-nowrap transition-colors duration-150 ease-smooth max-md:h-[42px] max-md:px-2.5 max-md:text-[13px]',
                  active
                    ? 'text-fg after:absolute after:-bottom-px after:right-3.5 after:left-3.5 after:h-0.5 after:rounded-t-sm after:bg-accent after:content-[""] max-md:after:right-2.5 max-md:after:left-2.5'
                    : 'text-fg-3 hover:text-fg-2',
                )}
                aria-current={active ? 'page' : undefined}
                onClick={() => onNavigate(tab.id)}
              >
                {tab.label}
              </button>
            )
          })}
        </nav>
      </div>
    </header>
  )
}
