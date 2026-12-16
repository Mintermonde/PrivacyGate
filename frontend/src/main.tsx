import { createRoot } from "react-dom/client"
import "@fontsource-variable/manrope/wght.css"
import "./style.css"
import { App } from "./App"

async function signIn() {
  const params = new URLSearchParams(location.hash.slice(1))
  if (location.hash) history.replaceState(null, "", location.pathname + location.search)
  const desktop = window as Window & { __pgLaunch?: string }
  const ticket = desktop.__pgLaunch ?? params.get("launch")
  delete desktop.__pgLaunch
  const token = params.get("token")?.trim()
  if (token) return token
  if (ticket) {
    const response = await fetch("/desktop/open", {
      method: "POST", headers: { "X-PrivacyGate-Launch": ticket },
      mode: "same-origin", redirect: "error", cache: "no-store",
    })
    if (!response.ok) return
    const tab = await response.text()
    sessionStorage.setItem("pg-tab", tab)
    return { tab }
  }
  const tab = sessionStorage.getItem("pg-tab")
  return tab ? { tab } : undefined
}

const root = createRoot(document.getElementById("root")!)
signIn().then(credential => root.render(<App initialToken={credential} />))
  .catch(() => root.render(<App />))
