import { useState } from "react"
import { ChevronDown, Eye, EyeOff, KeyRound, LockKeyhole } from "lucide-react"
import { useReducedMotion } from "motion/react"
import { ThemeToggle, useAppearance } from "./Appearance"
import { WindowControls } from "./WindowControls"
import { Backdrop } from "./Backdrop"
import { Loading } from "./components/ui"
import "./login.css"

function Gate() {
  return <svg className="gate" aria-hidden viewBox="0 0 64 64" fill="none" stroke="currentColor" strokeLinecap="round">
    <path pathLength="1" d="M7 46V29a25 25 0 0 1 50 0v17" />
    <path pathLength="1" d="M17 53V29a15 15 0 0 1 30 0v24" />
    <path pathLength="1" d="M27 58V29a5 5 0 0 1 10 0v29" />
  </svg>
}

export function Login({ enter, message }: { enter: (token: string) => void; message: string }) {
  const { prefs, style, change, failed } = useAppearance()
  const still = !!useReducedMotion() || !prefs.motion
  const [visible, setVisible] = useState(false)
  const [error, setError] = useState(message)

  return <main className="login" style={style} data-theme={prefs.theme} data-motion={!still}>
    {prefs.galaxy && <div className="access-sky" aria-hidden style={{ opacity: prefs.brightness / 100 }}>
      <Backdrop prefs={prefs} still={still} />
    </div>}
    <ThemeToggle className="access-theme" prefs={prefs} change={change} />
    <WindowControls />
    <section aria-labelledby="access-heading">
      <Gate />
      <h1 id="access-heading">Вход в PrivacyGate</h1>
      <form autoComplete="off" onSubmit={event => {
        event.preventDefault()
        const field = event.currentTarget.elements.namedItem("token") as HTMLInputElement
        if (field.value.trim()) enter(field.value.trim())
      }}>
        <label htmlFor="token">Токен доступа</label>
        <div className="access-input">
          <KeyRound size={17} aria-hidden />
          <input id="token" name="token" type={visible ? "text" : "password"} required pattern=".*\S.*"
            placeholder="Введите токен" autoCapitalize="none" autoComplete="off" spellCheck={false}
            aria-invalid={!!error} aria-describedby={error ? "access-error" : "access-note"}
            onChange={() => { if (error) setError("") }} />
          <button type="button" aria-label={visible ? "Скрыть токен" : "Показать токен"}
            onClick={() => setVisible(!visible)}>
            {visible ? <EyeOff /> : <Eye />}
          </button>
        </div>
        {error && <p className="access-error" id="access-error" role="alert">{error}</p>}
        <button className="access-submit" type="submit">Войти</button>
        <p id="access-note"><LockKeyhole size={14} aria-hidden />Токен хранится только в этой вкладке</p>
      </form>
      <details>
        <summary>Где взять токен? <ChevronDown size={15} /></summary>
          <p>Для автоматического входа перезапустите настольный <strong>PrivacyGate.exe</strong>. При запуске через <strong>PrivacyGate.cmd</strong> используйте токен из .private/access-token или заданный оператором.</p>
          <p>Для ручного входа нужен токен локального сервера. Это не API-ключ нейросети.</p>
      </details>
      {failed && <p className="access-error" role="status">Браузер не сохранил выбор темы.</p>}
    </section>
  </main>
}

export function AccessStatus({ error, retry, back }: { error?: Error; retry?: () => void; back?: () => void }) {
  const { prefs, style } = useAppearance()
  return <main className="login" style={style} data-theme={prefs.theme} data-motion={prefs.motion}>
    <WindowControls />
    <section>
      {error ? <>
        <Gate />
        <h1>Не удалось войти</h1>
        <p className="access-error" role="alert">{error.message}</p>
        <button className="access-submit" onClick={retry}>Повторить</button>
        <button className="access-back" onClick={back}>Вернуться ко входу</button>
      </> : <Loading>Проверяем доступ…</Loading>}
    </section>
  </main>
}
