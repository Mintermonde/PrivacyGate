import { CircleAlert, X } from "lucide-react"

export type Notice = { id: string; after?: string; text: string }

type Props = {
  text: string
  dismiss?: () => void
  retry?: () => void
}

export function SystemMessage({ text, dismiss, retry }: Props) {
  return <section className="system-message" role="alert" aria-label="Системное сообщение">
    <CircleAlert size={18} />
    <div><strong>Система</strong><p>{text}</p>
      {retry && <button onClick={retry}>Повторить</button>}
    </div>
    {dismiss && <button className="icon" title="Скрыть сообщение" aria-label="Скрыть сообщение" onClick={dismiss}><X /></button>}
  </section>
}
