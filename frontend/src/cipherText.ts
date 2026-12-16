// Sample the glyphs once per layout. Use the same mask for hit testing and for the grid.
function inkMask(node: HTMLElement, width: number, height: number) {
  const canvas = document.createElement("canvas")
  canvas.width = width
  canvas.height = height
  const ctx = canvas.getContext("2d", { willReadFrequently: true })
  const text = node.firstChild
  if (!ctx || !text?.nodeValue) return
  const style = getComputedStyle(node)
  ctx.font = style.fontWeight + " " + style.fontSize + " " + style.fontFamily
  const metrics = ctx.measureText("Нд")
  const ascent = metrics.fontBoundingBoxAscent
  const descent = metrics.fontBoundingBoxDescent
  const bounds = node.getBoundingClientRect()
  const range = document.createRange()
  // DOM positions preserve the browser's kerning, alignment and line wraps.
  for (let i = 0; i < text.nodeValue.length; i++) {
    const letter = text.nodeValue[i]
    if (!letter.trim()) continue
    range.setStart(text, i)
    range.setEnd(text, i + 1)
    const box = range.getBoundingClientRect()
    const baseline = box.top - bounds.top + (box.height + ascent - descent) / 2
    ctx.fillText(letter, box.left - bounds.left, baseline)
  }
  return ctx.getImageData(0, 0, width, height).data
}

const smooth = (value: number) => {
  const t = Math.max(0, Math.min(1, value))
  return t * t * (3 - 2 * t)
}

type Dot = { x: number; y: number; seed: number }

function sample(node: HTMLElement) {
  const rect = node.getBoundingClientRect()
  const width = Math.ceil(rect.width), height = Math.ceil(rect.height)
  if (!width || !height) return
  const pixels = inkMask(node, width, height)
  if (!pixels) return
  const ink = (x: number, y: number) => x >= 0 && y >= 0 && x < width && y < height &&
    pixels[(Math.floor(y) * width + Math.floor(x)) * 4 + 3] > 92
  const style = getComputedStyle(node)
  const size = parseFloat(style.fontSize)
  const step = size / 15
  const dots: Dot[] = []
  for (let x = step / 2; x < width; x += step) {
    for (let y = step / 2; y < height; y += step) {
      if (ink(x, y)) dots.push({ x, y, seed: Math.abs(Math.sin(x * 13 + y * 79) * 317) % 1 })
    }
  }
  const lines = Math.max(1, Math.round(rect.height / parseFloat(style.lineHeight)))
  return { ink, dots, size, step, line: rect.height / lines }
}

const palette = {
  black: { dots: "#c5cfdf", glint: "#ffffff", glow: "#bbcfff24" },
  light: { dots: "#5549ae", glint: "#294d9b", glow: "#7a71eb20" },
}

// Keep the original text in place. A soft mask reveals the dot grid only within
// the moving lens. The extra canvas never exceeds the size of that lens.
export function cipherText(node: HTMLElement, canvas: HTMLCanvasElement, light: boolean) {
  const context = canvas.getContext("2d")
  const parent = node.parentElement
  if (!context || !parent) return
  const p = context, text = parent
  const color = light ? palette.light : palette.black
  let shape: ReturnType<typeof sample>
  let x = 0, y = 0, targetX = 0, targetY = 0
  let frame = 0, previous = 0, progress = 0, releaseAt = 0
  let phase = 0, left = 0, top = 0

  function clear() {
    cancelAnimationFrame(frame)
    frame = previous = progress = phase = 0
    text.style.removeProperty("mask-image")
    canvas.style.opacity = "0"
  }

  function paint(now: number) {
    if (!shape) return
    const dt = Math.min(48, Math.max(0, now - previous))
    previous = now
    // Reversing the pointer reverses this envelope at its current position.
    progress = Math.max(0, Math.min(1, progress + (now < releaseAt ? dt / 340 : -dt / 390)))
    if (!progress && now >= releaseAt) return clear()
    const amount = smooth(progress)
    const follow = 1 - Math.exp(-dt / 48)
    x += (targetX - x) * follow
    y += (targetY - y) * follow
    phase += dt / 1000

    const { dots, size, step } = shape
    const half = size * 2
    const center = size * 1.25
    const radius = size * (1.35 + amount * .42)
    const origin = x + "px " + y + "px"
    text.style.maskImage = "radial-gradient(ellipse " + radius + "px " + size * .85 +
      "px at " + origin + ", rgba(0,0,0," + (1 - .78 * amount) + ") 0% 28%, black 100%)"
    canvas.style.opacity = String(amount)
    canvas.style.transform = "translate(" + (left + x - half) +
      "px," + (top + y - center) + "px)"
    p.clearRect(0, 0, half * 2, center * 2)
    const halo = p.createRadialGradient(half, center, 0, half, center, size * 1.2)
    halo.addColorStop(0, color.glow)
    halo.addColorStop(1, "transparent")
    p.fillStyle = halo
    p.fillRect(0, 0, half * 2, center * 2)
    for (const dot of dots) {
      const dx = dot.x - x, dy = dot.y - y
      if (Math.abs(dx) >= radius) continue
      const fade = 1 - smooth((Math.hypot(dx / radius, dy / (size * .85)) - .27) / .73)
      if (!fade) continue
      const wave = Math.sin(phase * 5 + dot.x * .09 + dot.seed * 5)
      const lift = wave ** 7 * (1 - dot.seed) * step * 1.55 * fade
      p.globalAlpha = fade
      p.fillStyle = dot.seed > .66 ? color.glint : color.dots
      p.fillRect(half + dx - step * .39, center + dy - step * .39 + lift, step * .78, step * .78)
    }
    const pitch = size * .21
    p.font = "600 " + Math.max(7, size * .18) + "px monospace"
    p.textAlign = "center"
    p.textBaseline = "middle"
    p.fillStyle = color.dots
    for (let i = Math.floor(x / pitch) - 7; i <= Math.ceil(x / pitch) + 7; i++) {
      const dx = i * pitch - x
      const fade = 1 - smooth(Math.abs(dx) / (size * 1.52))
      for (const dir of [-1, 1]) {
        const cycle = Math.sin(i * 17 + dir * 11) * 33 + phase / 1.45
        const part = cycle - Math.floor(cycle)
        p.globalAlpha = fade * Math.sin(part * Math.PI) * .92
        const symbol = ((i * 19 + dir + Math.floor(phase / .21)) & 15).toString(16).toUpperCase()
        p.fillText(symbol, half + dx, center + dir * size * (.55 + .42 * part))
      }
    }
    p.globalAlpha = 1
    frame = requestAnimationFrame(paint)
  }

  function leave() { if (releaseAt === Infinity) releaseAt = performance.now() + 55 }
  function move(event: PointerEvent) {
    if (event.pointerType === "touch") return
    if (!shape) {
      shape = sample(node)
      if (!shape) return
      left = node.offsetLeft + text.offsetLeft
      top = node.offsetTop + text.offsetTop
      const w = shape.size * 4, h = shape.size * 2.5
      const dpr = Math.min(3, Math.max(2, devicePixelRatio))
      canvas.width = Math.ceil(w * dpr)
      canvas.height = Math.ceil(h * dpr)
      canvas.style.width = w + "px"
      canvas.style.height = h + "px"
      p.setTransform(canvas.width / w, 0, 0, canvas.height / h, 0, 0)
    }
    const rect = node.getBoundingClientRect()
    const px = event.clientX - rect.left, py = event.clientY - rect.top
    // Keep an active lens across gaps between glyphs, even at low frame rates.
    if (!shape.ink(px, py)) {
      if (frame && Math.hypot(px - targetX, py - targetY) < shape.size * .6) return
      return leave()
    }
    targetX = px
    targetY = shape.line * (Math.floor(py / shape.line) + .5)
    releaseAt = Infinity
    if (!frame) {
      x = targetX
      y = targetY
      previous = performance.now()
      frame = requestAnimationFrame(paint)
    }
  }

  function reset() { clear(); shape = undefined }
  const observer = new ResizeObserver(reset)
  observer.observe(node)
  document.fonts.addEventListener("loadingdone", reset)
  node.addEventListener("pointermove", move, { passive: true })
  node.addEventListener("pointerleave", leave)
  node.addEventListener("pointercancel", leave)
  window.addEventListener("blur", clear)
  document.addEventListener("visibilitychange", clear)
  return () => {
    clear()
    observer.disconnect()
    document.fonts.removeEventListener("loadingdone", reset)
    node.removeEventListener("pointermove", move)
    node.removeEventListener("pointerleave", leave)
    node.removeEventListener("pointercancel", leave)
    window.removeEventListener("blur", clear)
    document.removeEventListener("visibilitychange", clear)
  }
}
