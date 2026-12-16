import { memo, useEffect, useRef, useState } from "react"
import ShinyText from "./bits/ShinyText"
import { cipherText } from "./cipherText"

export function greetingOptions(now: Date, connected: boolean) {
  const hour = now.getHours()
  const day = now.getDay()
  const morning = hour >= 5 && hour < 12
  const night = hour >= 23 || hour < 5
  const timely = night
    ? ["С чего начнём этой ночью?", "Над чем работаем этой ночью?", "Что проверим в тишине?"]
    : morning
      ? ["Доброе утро! С чего начнём?", "Что посмотрим за кофе?", "С каких цифр начнём день?"]
      : hour < 18
        ? ["Как идут дела с продажами?", "Что уже изменилось за день?", "Что важно узнать сегодня?"]
        : ["Подведём итоги дня?", "Добрый вечер! Что проверим?", "Что оставим на завтра?"]
  if (day === 1 && !night) timely.push("С чего начнём неделю?", "Что проверим в понедельник?")
  if (day === 5 && hour >= 12) timely.push("Как прошла неделя?", "Подведём итоги недели?")
  if (day === 0 || day === 6) timely.push("Что посмотрим на выходных?")
  if (connected) {
    if (now.getDate() <= 3) timely.push("Чем закончился прошлый месяц?")
    if (new Date(now.getFullYear(), now.getMonth() + 1, 0).getDate() - now.getDate() < 3)
      timely.push("Подведём итоги месяца?")
    return [...timely, "Что говорят данные?", "Какие периоды сравним?", "Что ищем в цифрах?", "Проверим гипотезу?"]
  }
  return [...timely, "Какие данные подключим?", "С какой базы начнём?", "Что исследуем сегодня?"]
}

// Keep the greeting stable while typing, even when the parent re-renders.
let previousGreeting = ""
function choose(connected: boolean, last = previousGreeting) {
  const options = greetingOptions(new Date(), connected).filter(value => value !== last)
  return options[Math.floor(Math.random() * options.length)]
}

export const Greeting = memo(function Greeting({ connected, light, still }: {
  connected: boolean; light: boolean; still: boolean
}) {
  const [text, setText] = useState(() => choose(connected))
  useEffect(() => { previousGreeting = text }, [text])
  const canvas = useRef<HTMLCanvasElement>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    let hour = new Date().getHours()
    const refresh = () => {
      const current = new Date().getHours()
      if (hour !== current && !document.hidden) {
        hour = current
        setText(last => choose(connected, last))
      }
    }
    const timer = setInterval(refresh, 60_000)
    document.addEventListener("visibilitychange", refresh)
    return () => {
      clearInterval(timer)
      document.removeEventListener("visibilitychange", refresh)
    }
  }, [connected])

  useEffect(() => {
    const node = heading.current?.querySelector<HTMLElement>(".shiny-text > .ink")
    if (!node || !canvas.current || still || !window.matchMedia?.("(any-hover: hover)").matches) return
    return cipherText(node, canvas.current, light)
  }, [still, text, light])

  return <h1 className="welcome" ref={heading} key={text}>
    <ShinyText color={light ? "#292743" : "#cecece"} shineColor={light ? "#8063df" : "#ffffff"}
      speed={3.5} delay={.15} angle={110} easing="linear" shineWidth={48} glow={.28} disabled={still}>
      <span className="ink">{text}</span>
    </ShinyText>
    {!still && <canvas className="cipher" ref={canvas} aria-hidden />}
  </h1>
})
