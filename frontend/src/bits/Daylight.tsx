import { memo, useEffect, useRef } from "react"
import { neuroNoiseFragmentShader } from "@paper-design/shaders"
import { createField } from "./neuroField"
import "./Daylight.css"

// Paper Neuro Noise (Apache-2.0), modified for PrivacyGate. Distort the original
// sampling coordinates near the pointer, then taper the severed ends. The rest
// of the field continues to use Paper's original noise and colour mapping.
const steps = 7
const interaction = `
uniform float u_clock;
uniform float u_strength;
uniform vec2 u_path[${steps}];
uniform vec4 u_bounds;

vec3 splitField(vec2 p) {
  if (u_strength <= 0. || any(lessThan(p, u_bounds.xy)) || any(greaterThan(p, u_bounds.zw)))
    return vec3(0.);

  // Nearest point on the moving, tapered stroke. One pattern unit = 100 CSS px.
  float best = 1.;
  vec2 shift = vec2(0.);
  for (int i = 1; i < ${steps}; ++i) {
    vec2 a = u_path[i - 1];
    vec2 segment = u_path[i] - a;
    float t = clamp(dot(p - a, segment) / max(dot(segment, segment), .00001), 0., 1.);
    float age = (float(i - 1) + t) / ${steps - 1}.;
    float radius = 1.12 * u_strength * (1. - .94 * smoothstep(0., 1., age));
    vec2 delta = p - (a + t * segment);
    float d = length(delta) / max(.001, radius);
    if (d < best) {
      best = d;
      shift = delta * (1. - smoothstep(.05, 1., d));
    }
  }
  return vec3(shift, 1. - best);
}
`
const shader = neuroNoiseFragmentShader
  .replace("precision mediump float;", "precision highp float;")
  .replace("uniform float u_time;", interaction)
  .replace(".5 * u_time", ".5 * u_clock")
  .replace("vec2 shape_uv = v_patternUV;", `
    vec3 split = splitField(v_patternUV);
    vec2 shape_uv = v_patternUV - split.xy * .55;
  `)
  // The chosen contrast gives an exact exponent of 2.5.
  .replace("pow(noise, .7 + 6. * u_contrast)", "noise * noise * sqrt(noise)")
  .replace("float blend = smoothstep", `
    if (split.z > 0.) {
      float strand = smoothstep(.14, .55, noise);
      float tip = smoothstep(.25, .48, split.z) * (1. - smoothstep(.48, .63, split.z));
      float cut = smoothstep(.44, .80, split.z);
      noise = mix(noise * (1. + .45 * strand * tip), min(noise, .09), cut);
    }
    float blend = smoothstep`)

function mount(element: HTMLDivElement, speed: number) {
  const path = Array.from({ length: steps }, () => [0, 0])
  const trail = new Float32Array(steps * 2)
  let field: ReturnType<typeof createField>
  try {
    field = createField(element, shader, speed)
  } catch {
    // WebGL2 may be disabled by browser policy. Keep the static backdrop.
    element.replaceChildren()
    return
  }
  if (!speed) return () => field.dispose()

  let x = 0, y = 0, strength = 0, active = false
  let frame = 0, previous = 0, elapsed = 0, next = 0
  function move(event: PointerEvent) {
    if (event.pointerType === "touch") return
    const box = element.getBoundingClientRect()
    x = (event.clientX - box.left - box.width / 2) / 100
    y = (box.top + box.height / 2 - event.clientY) / 100
    if (!active) {
      for (const point of path) { point[0] = x; point[1] = y }
    }
    active = true
  }
  function release() { active = false }

  function tick(now: number) {
    frame = requestAnimationFrame(tick)
    if (now + .5 < next) return
    next = Math.max(now, next + 1000 / 60)
    const dt = previous ? Math.min((now - previous) / 1000, .05) : 1 / 60
    previous = now
    elapsed += dt * speed * .68
    if (!active && !strength) {
      field.draw(elapsed)
      return
    }
    strength += ((active ? 1 : 0) - strength) * (1 - Math.exp(-dt / (active ? .06 : .17)))
    if (!active && strength < .006) strength = 0

    // Successive followers preserve the direction of a fast swipe. Their
    // positions converge when the mouse stops, closing the trail from its tail.
    let left = x, right = x, top = y, bottom = y
    for (let i = 0; i < steps; i++) {
      const follow = 1 - Math.exp(-dt / (i ? .061 : .019))
      const point = path[i]
      point[0] += ((i ? path[i - 1][0] : x) - point[0]) * follow
      point[1] += ((i ? path[i - 1][1] : y) - point[1]) * follow
      trail.set(point, 2 * i)
      left = Math.min(left, point[0])
      right = Math.max(right, point[0])
      top = Math.max(top, point[1])
      bottom = Math.min(bottom, point[1])
    }
    field.draw(elapsed, strength, trail, [left - 1.13, bottom - 1.13, right + 1.13, top + 1.13])
  }
  function visibility() {
    cancelAnimationFrame(frame)
    previous = next = 0
    active = false
    strength = 0
    if (!document.hidden) {
      field.draw(elapsed)
      frame = requestAnimationFrame(tick)
    }
  }
  window.addEventListener("pointermove", move, { passive: true })
  document.documentElement.addEventListener("pointerleave", release)
  window.addEventListener("pointercancel", release)
  window.addEventListener("blur", release)
  document.addEventListener("visibilitychange", visibility)
  visibility()
  return () => {
    cancelAnimationFrame(frame)
    window.removeEventListener("pointermove", move)
    document.documentElement.removeEventListener("pointerleave", release)
    window.removeEventListener("pointercancel", release)
    window.removeEventListener("blur", release)
    document.removeEventListener("visibilitychange", visibility)
    field.dispose()
  }
}

export default memo(function Daylight({ speed }: { speed: number }) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (ref.current) return mount(ref.current, speed)
  }, [speed])
  return <div ref={ref} className="daylight" data-paused={!speed} />
})
