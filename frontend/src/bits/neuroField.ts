// Cache Paper's 15-layer field before pointer deformation and colour mapping.
// Interpolate in noise space, so highlights, fine edges and the cursor stroke
// are resolved at full screen resolution on every animation frame.
import { neuroNoiseFragmentShader } from "@paper-design/shaders"

const vertex = `#version 300 es
uniform vec2 size;
out vec2 v_patternUV;
void main(){
  vec2 p = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.);
  gl_Position = vec4(p, 0., 1.);
  v_patternUV = p * size * .005;
}`

const fieldSource = neuroNoiseFragmentShader.split("void main()")[0]
  .replace("mediump float", "highp float")
  .replace("out vec4 fragColor;", "out float fieldValue;") + `
void main(){
  fieldValue = neuroShape(v_patternUV * .13, .5 * u_time);
}`

function program(gl: WebGL2RenderingContext, fragment: string) {
  const result = gl.createProgram()!
  for (const [type, source] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]] as const) {
    const shader = gl.createShader(type)!
    gl.shaderSource(shader, source)
    gl.compileShader(shader)
    gl.attachShader(result, shader)
    gl.deleteShader(shader)
  }
  gl.linkProgram(result)
  if (!gl.getProgramParameter(result, gl.LINK_STATUS)) {
    gl.deleteProgram(result)
    throw new Error("Cannot link Neuro Noise shader")
  }
  return result
}

export function createField(element: HTMLElement, fragment: string, speed: number) {
  const canvas = document.createElement("canvas")
  const context = canvas.getContext("webgl2", { antialias: false, depth: false, alpha: false })
  if (!context) throw new Error("WebGL2 unavailable")
  const gl = context
  const cache = speed > 0 && !!gl.getExtension("EXT_color_buffer_float")
  const generate = cache ? program(gl, fieldSource) : null
  const screen = program(gl, cache ? fragment
    .replace("uniform float u_clock;", `
      uniform highp sampler2D firstField, secondField;
      uniform float phase;
      uniform vec2 size;
    `)
    .replace("float t = .5 * u_clock;", "")
    .replace("float noise = neuroShape(shape_uv, t);", `
      vec2 uv = (v_patternUV - split.xy * .55) * 100. / size + .5;
      float noise = mix(texture(firstField, uv).r, texture(secondField, uv).r, phase);
    `)
    : fragment)
  const at = (name: string) => gl.getUniformLocation(screen, name)
  const size = at("size"), clock = at("u_clock"), phase = at("phase")
  const strength = at("u_strength"), bounds = at("u_bounds"), path = at("u_path")
  const time = generate && gl.getUniformLocation(generate, "u_time")
  const fieldSize = generate && gl.getUniformLocation(generate, "size")
  gl.useProgram(screen)
  gl.uniform4f(at("u_colorFront"), 104 / 255, 133 / 255, 206 / 255, 1)
  gl.uniform4f(at("u_colorMid"), 186 / 255, 181 / 255, 237 / 255, 1)
  gl.uniform4f(at("u_colorBack"), 250 / 255, 252 / 255, 1, 1)
  gl.uniform1f(at("u_brightness"), .05)
  gl.uniform1i(at("secondField"), 1)

  const frames = generate ? Array.from({ length: 3 }, () => {
    const texture = gl.createTexture()!
    gl.bindTexture(gl.TEXTURE_2D, texture)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
    return { texture, buffer: gl.createFramebuffer()! }
  }) : []
  // Seconds in Paper’s shader clock. At normal speed we evaluate 6.8 fields/s.
  const interval = .1
  let initialized = false
  let index = 0, row = 0, elapsed = 0

  function paint(slot: number, start: number, end: number) {
    if (!generate || end <= start) return
    gl.useProgram(generate)
    gl.bindFramebuffer(gl.FRAMEBUFFER, frames[slot].buffer)
    gl.enable(gl.SCISSOR_TEST)
    gl.scissor(0, start, canvas.width, end - start)
    gl.uniform1f(time, (index + slot) * interval)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    gl.disable(gl.SCISSOR_TEST)
  }

  function draw(seconds: number, power = 0, trail?: Float32Array, box?: number[]) {
    if (!initialized) return
    elapsed = seconds
    if (generate) {
      // Fill the next texture in strips across frames, avoiding periodic GPU spikes.
      const current = Math.floor(seconds / interval)
      while (index < current) {
        paint(2, row, canvas.height)
        frames.push(frames.shift()!)
        row = 0
        index++
      }
      const fraction = seconds / interval - index
      const end = Math.ceil(canvas.height * fraction)
      paint(2, row, end)
      row = end
      gl.bindFramebuffer(gl.FRAMEBUFFER, null)
      gl.useProgram(screen)
      for (let i = 0; i < 2; i++) {
        gl.activeTexture(gl.TEXTURE0 + i)
        gl.bindTexture(gl.TEXTURE_2D, frames[i].texture)
      }
      gl.uniform1f(phase, fraction)
    } else gl.uniform1f(clock, elapsed)
    gl.uniform1f(strength, power)
    if (trail && box) {
      gl.uniform2fv(path, trail)
      gl.uniform4fv(bounds, box)
    }
    gl.drawArrays(gl.TRIANGLES, 0, 3)
  }

  function resize() {
    const w = element.clientWidth, h = element.clientHeight
    if (!w || !h) return
    const ratio = Math.min(Math.max(1, devicePixelRatio), Math.sqrt(8294400 / (w * h)))
    const width = Math.round(w * ratio), height = Math.round(h * ratio)
    if (initialized && canvas.width === width && canvas.height === height) return
    canvas.width = width
    canvas.height = height
    gl.viewport(0, 0, canvas.width, canvas.height)
    gl.useProgram(screen)
    gl.uniform2f(size, w, h)
    if (generate) {
      gl.useProgram(generate)
      gl.uniform2f(fieldSize, w, h)
      for (const { texture, buffer } of frames) {
        gl.bindTexture(gl.TEXTURE_2D, texture)
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.R16F, canvas.width, canvas.height, 0, gl.RED, gl.HALF_FLOAT, null)
        gl.bindFramebuffer(gl.FRAMEBUFFER, buffer)
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0)
      }
      index = Math.floor(elapsed / interval)
      row = 0
      paint(0, 0, canvas.height)
      paint(1, 0, canvas.height)
    }
    initialized = true
    draw(elapsed)
  }
  element.appendChild(canvas)
  const observer = new ResizeObserver(resize)
  observer.observe(element)
  return { draw, dispose() {
    observer.disconnect()
    for (const { texture, buffer } of frames) {
      gl.deleteTexture(texture)
      gl.deleteFramebuffer(buffer)
    }
    gl.deleteProgram(screen)
    gl.deleteProgram(generate)
    canvas.remove()
    gl.getExtension("WEBGL_lose_context")?.loseContext()
  } }
}
