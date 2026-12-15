import { createRoot } from "react-dom/client"
import "@fontsource-variable/manrope/wght.css"
import "./style.css"
import { App } from "./App"

const token = new URLSearchParams(location.hash.slice(1)).get("token")?.trim()
if (location.hash) history.replaceState(null, "", location.pathname + location.search)
createRoot(document.getElementById("root")!).render(<App initialToken={token} />)
