import { useEffect, useState, type MouseEvent } from "react"
import { isTauri } from "@tauri-apps/api/core"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { Copy, Minus, Square, X } from "lucide-react"

const desktop = isTauri() ? getCurrentWindow() : null

export function dragWindow(event: MouseEvent) {
  if (!desktop || event.button !== 0 || (event.target as Element).closest("button")) return
  event.preventDefault()
  if (event.detail === 2) void desktop.toggleMaximize()
  else void desktop.startDragging()
}

export function WindowControls() {
  const [maximized, setMaximized] = useState(false)
  useEffect(() => {
    if (!desktop) return
    const sync = () => desktop.isMaximized().then(setMaximized)
    void sync()
    window.addEventListener("resize", sync)
    return () => window.removeEventListener("resize", sync)
  }, [])
  if (!desktop) return null
  const toggle = maximized ? "Восстановить" : "Развернуть"
  return <div className="window-controls" role="group" aria-label="Управление окном">
    <button type="button" title="Свернуть" aria-label="Свернуть" onClick={() => desktop.minimize()}><Minus /></button>
    <button type="button" title={toggle} aria-label={toggle} onClick={() => desktop.toggleMaximize()}>
      {maximized ? <Copy /> : <Square />}
    </button>
    <button type="button" title="Закрыть окно" aria-label="Закрыть окно" onClick={() => desktop.close()}><X /></button>
  </div>
}
