import type { ComponentType, HTMLAttributes } from "react"

// Type boundary for the Galaxy-JS-CSS registry component.
declare const Galaxy: ComponentType<HTMLAttributes<HTMLDivElement> & {
  dpr?: number
  density?: number
  starSize?: number
  rotationSpeed?: number
  flareIntensity?: number
  speed?: number
  mouseInteraction?: boolean
  lightMode?: boolean
  disableAnimation?: boolean
  intro?: boolean
  clickWarp?: boolean
}>
export default Galaxy
