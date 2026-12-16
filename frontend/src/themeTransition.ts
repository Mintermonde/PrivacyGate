import { flushSync } from "react-dom"

let active: ViewTransition | undefined
let timer: number | undefined

function finish() {
  const root = document.documentElement
  window.clearTimeout(timer)
  delete root.dataset.themeChange
  root.style.removeProperty("--theme-origin")
  root.style.removeProperty("--theme-radius")
  active = undefined
}

export function switchTheme(button: HTMLElement | undefined, apply: () => void, motion: boolean) {
  active?.skipTransition()
  finish()
  if (!motion || document.hidden || window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
    apply()
    return
  }

  const root = document.documentElement
  function commit(mode: "fade" | "reveal") {
    // Animate the live UI independently of the optional browser snapshot.
    root.dataset.themeChange = mode
    flushSync(apply)
    timer = window.setTimeout(finish, 740)
  }
  // Firefox can report a running snapshot animation while already displaying the
  // final frame. Let the live surfaces handle the transition directly in Gecko.
  if (!document.startViewTransition || !window.CSS?.registerProperty ||
      CSS.supports("(-moz-appearance: none)")) return commit("fade")

  const rect = button?.getBoundingClientRect()
  const x = rect ? rect.left + rect.width / 2 : innerWidth / 2
  const y = rect ? rect.top + rect.height / 2 : innerHeight / 2
  const radius = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y))
  root.style.setProperty("--theme-origin", x + "px " + y + "px")
  root.style.setProperty("--theme-radius", Math.ceil(radius + 128) + "px")
  const transition = document.startViewTransition(() => {
    if (active === transition) commit("reveal")
  })
  active = transition
  // Skipping a still-pending transition is normal when the user clicks twice.
  transition.ready.catch(() => {})
}
