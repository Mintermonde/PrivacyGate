import { lazy, Suspense, useEffect, useState } from "react"
import type { Preferences } from "./Appearance"

const Daylight = lazy(() => import("./bits/Daylight"))
const Galaxy = lazy(() => import("./bits/Galaxy.jsx"))

export function Backdrop({ prefs, still }: { prefs: Preferences; still: boolean }) {
  const [scene, setScene] = useState({ theme: prefs.theme, arriving: false })
  const leaving = !still && scene.theme !== prefs.theme
  useEffect(() => {
    if (scene.theme === prefs.theme) return
    const next = { theme: prefs.theme, arriving: !still }
    if (still) { setScene(next); return }
    // Compile the incoming shader after the color fade, outside the critical frames.
    const timer = window.setTimeout(() => setScene(next), 530)
    return () => window.clearTimeout(timer)
  }, [scene.theme, prefs.theme, still])

  const theme = still ? prefs.theme : scene.theme
  return <div key={theme} className="scene-layer" data-leaving={leaving || undefined}
    data-arriving={(!still && scene.arriving) || undefined}>
    <Suspense fallback={null}>
      {theme === "light" ? <Daylight speed={still ? 0 : prefs.speed / 50} /> :
        <Galaxy dpr={prefs.supersample ? 2 : undefined} density={1.12} starSize={.9} flareIntensity={.8}
          rotationSpeed={.045} speed={prefs.speed / 50} disableAnimation={still || prefs.speed === 0}
          intro={false} mouseInteraction={!still && prefs.speed > 0} clickWarp={false} />}
    </Suspense>
  </div>
}
