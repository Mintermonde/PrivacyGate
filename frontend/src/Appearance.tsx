import { useState, type CSSProperties } from "react"
import { Check, Moon, Pipette, RotateCcw, Sun } from "lucide-react"
import { switchTheme } from "./themeTransition"
import { Button } from "./components/ui"

const fonts = {
  Manrope: '"Manrope Variable", sans-serif',
  "Системный": 'system-ui, sans-serif',
  Georgia: 'Georgia, serif',
  Consolas: 'Consolas, monospace',
}
const themes = {
  black: ["Чёрная", "#000000", "#000000", "#151515"],
  light: ["Светлая", "#f7f8fb", "#eff0f5", "#ffffff"],
}
const colors = ["#ededed", "#bcaaff", "#84b8ff", "#6fdbce", "#a9d784", "#f4b77a", "#fe9dbb"]
const defaults = {
  theme: "black" as keyof typeof themes, accent: colors[0], font: "Manrope" as keyof typeof fonts,
  size: 15, spacing: 1.55, width: 740, brightness: 100, speed: 50, motion: true, galaxy: true, supersample: true,
}
export type Preferences = typeof defaults
const key = "pg-appearance-v2"

function load(): Preferences {
  try {
    const saved = localStorage.getItem(key)
    const v = JSON.parse(saved ?? localStorage.getItem("pg-appearance-v1") ?? "null")
    if (["graphite", "plum", "ocean"].includes(v?.theme)) {
      v.theme = "black"
      if (!saved && v.accent === "#bcaaff") v.accent = defaults.accent
    }
    if (!v || !Object.hasOwn(themes, v.theme) || !Object.hasOwn(fonts, v.font) ||
      !/^#[a-f0-9]{6}$/i.test(v.accent) || ![v.size, v.spacing, v.width, v.brightness, v.speed].every(Number.isFinite)) return defaults
    return { ...defaults, ...v }
  } catch { return defaults }
}

export function useAppearance() {
  const [prefs, setPrefs] = useState(load)
  const [failed, setFailed] = useState(false)
  const [, base, rail, panel] = themes[prefs.theme]
  function change(patch: Partial<Preferences>, button?: HTMLElement) {
    const next = { ...prefs, ...patch }
    function apply() {
      setPrefs(next)
      try { localStorage.setItem(key, JSON.stringify(next)); setFailed(false) }
      catch { setFailed(true) }
    }
    if (next.theme === prefs.theme) apply()
    else switchTheme(button, apply, prefs.motion && next.motion)
  }
  const style = {
    "--base": base, "--rail": rail, "--panel": panel, "--tint": prefs.accent,
    "--reading-font": fonts[prefs.font], "--reading-size": prefs.size + "px",
    "--leading": prefs.spacing, "--measure": prefs.width + "px",
  } as CSSProperties
  return { prefs, change, style, failed }
}

export function ThemeToggle({ prefs, change, className }: Pick<ReturnType<typeof useAppearance>, "prefs" | "change"> & { className: string }) {
  const light = prefs.theme === "light"
  const label = light ? "Включить чёрную тему" : "Включить светлую тему"
  return <button type="button" className={className} title={label} aria-label={label}
    onClick={event => change({ theme: light ? "black" : "light" }, event.currentTarget)}>
    {light ? <Moon /> : <Sun />}
  </button>
}

export function Appearance({ prefs, change, failed }: ReturnType<typeof useAppearance>) {
  function range(name: "size" | "spacing" | "width" | "brightness" | "speed",
    title: string, min: number, max: number, step: number, unit: string) {
    return <label className="setting-line">
      <span>{title}</span>
      <span className="range"><input type="range" min={min} max={max} step={step} value={prefs[name]}
        style={{ "--progress": (prefs[name] - min) / (max - min) * 100 + "%" } as CSSProperties}
        onChange={e => change({ [name]: e.target.valueAsNumber })} aria-label={title} />
        <output>{prefs[name].toLocaleString("ru-RU")}{unit}</output>
      </span>
    </label>
  }
  function toggle(key: "motion" | "galaxy" | "supersample", title: string, hint: string) {
    return <label className="setting-line">
      <span>{title}<small>{hint}</small></span>
      <input type="checkbox" className="switch" aria-label={title} checked={prefs[key]}
        onChange={e => change({ [key]: e.target.checked })} />
    </label>
  }
  return <div className="appearance">
    <section>
      <h2>Цвет</h2>
      <div className="setting-line">
        <span>Тема</span>
        <div className="modes" role="group" aria-label="Тема">
          {(["black", "light"] as const).map(theme => <button key={theme} aria-pressed={theme === prefs.theme}
            onClick={event => change({ theme }, event.currentTarget)}>
            {theme === "black" ? <Moon /> : <Sun />}{themes[theme][0]}
          </button>)}
        </div>
      </div>
      <div className="setting-line">
        <span>Акцентный цвет<small>Выделение и активные элементы</small></span>
        <div className="swatches">
          {colors.map((accent, i) => <button key={accent} style={{ background: accent }}
            aria-label={["Серебро", "Лаванда", "Голубой", "Мята", "Зелёный", "Персик", "Розовый"][i]}
            aria-pressed={prefs.accent === accent} onClick={() => change({ accent })}>
            {prefs.accent === accent && <Check size={14} />}</button>)}
          <label title="Свой цвет" style={!colors.includes(prefs.accent) ? { borderColor: prefs.accent } : undefined}>
            <Pipette size={14} /><input type="color" aria-label="Свой цвет" value={prefs.accent}
              onChange={e => change({ accent: e.target.value })} /></label>
        </div>
      </div>
    </section>
    <section>
      <h2>Переписка</h2>
      <label className="setting-line">Шрифт сообщений
        <select value={prefs.font} style={{ fontFamily: "var(--reading-font)" }}
          onChange={e => change({ font: e.target.value as Preferences["font"] })}>
          {Object.keys(fonts).map(font => <option key={font}>{font}</option>)}
        </select>
      </label>
      {range("size", "Размер текста", 13, 23, 1, " пкс")}
      {range("spacing", "Межстрочный интервал", 1.25, 2, .05, "")}
      {range("width", "Ширина переписки", 580, 1120, 20, " пкс")}
      <div className="reading sample">Сравни выручку за два месяца.<br />Покажи результат в виде графика.</div>
    </section>
    <section>
      <h2>Движение и фон</h2>
      {toggle("motion", "Плавные переходы и анимации", "Системная настройка уменьшения движения имеет приоритет")}
      {toggle("galaxy", "Фон нового чата", prefs.theme === "light" ? "Нейронные импульсы" : "Звёздное небо")}
      {prefs.galaxy && prefs.theme === "black" && toggle("supersample", "Повышенная чёткость звёзд (2×)", "Сглаживает мелкие детали и тонкие лучи")}
      {prefs.galaxy && range("brightness", "Яркость фона", 10, 100, 5, " %")}
      {prefs.galaxy && prefs.motion && range("speed", "Скорость движения", 0, 100, 5, " %")}
    </section>
    {failed && <p role="alert">Браузер заблокировал сохранение настроек.</p>}
    <Button variant="outline" onClick={event => change(defaults, event.currentTarget)}><RotateCcw />Восстановить стандартный вид</Button>
  </div>
}
