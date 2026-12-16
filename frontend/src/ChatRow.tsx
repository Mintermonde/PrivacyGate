import { useEffect, useRef, useState } from "react"
import { Archive, ArchiveRestore, Ellipsis, Info, MessageSquare, Pin, PinOff, Trash2 } from "lucide-react"
import type { Chat, Change } from "./api"
import SwipeRow from "./bits/SwipeRow"

type Props = {
  chat: Chat
  active: boolean
  disabled: boolean
  still: boolean
  legacy: boolean
  open: (page: "chat" | "info", target: Chat) => void
  update: (chat: Chat, change: Change) => void
  confirm: (chat: Chat) => void
}

export function ChatRow({ chat, active, disabled, still, legacy, open, update, confirm }: Props) {
  const [revealed, reveal] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!revealed) return
    const outside = (e: Event) => {
      if (!root.current?.contains(e.target as Node)) reveal(false)
    }
    const escape = (e: KeyboardEvent) => { if (e.key === "Escape") reveal(false) }
    const close = () => reveal(false)
    document.addEventListener("pointerdown", outside, true)
    document.addEventListener("click", outside, true)
    document.addEventListener("focusin", outside)
    document.addEventListener("keydown", escape)
    window.addEventListener("blur", close)
    return () => {
      document.removeEventListener("pointerdown", outside, true)
      document.removeEventListener("click", outside, true)
      document.removeEventListener("focusin", outside)
      document.removeEventListener("keydown", escape)
      window.removeEventListener("blur", close)
    }
  }, [revealed])
  const title = chat.title || "Новый чат"
  const row = <div className="thread" data-selected={active && !!chat.title}>
    <button className="choose" aria-current={active ? "page" : undefined} title={title}
      onClick={() => revealed ? reveal(false) : open("chat", chat)}>
      {chat.pinned ? <Pin size={15} /> : <MessageSquare size={16} />}
      <span className="truncate">{title}</span>
    </button>
    <div className="actions">
      {!legacy && <button className="icon" disabled={disabled} aria-label={chat.pinned ? "Открепить чат" : "Закрепить чат"}
        title={chat.pinned ? "Открепить" : "Закрепить"} onClick={() => update(chat, { pinned: !chat.pinned })}>
        {chat.pinned ? <PinOff /> : <Pin />}
      </button>}
      <button className="icon" aria-label={"Информация о чате «" + title + "»"} title="Информация о чате"
        onClick={() => open("info", chat)}><Info /></button>
      {!legacy && <button className="icon" title="Архивировать или удалить" aria-expanded={revealed}
        aria-label={"Ещё действия «" + title + "»"} onClick={() => reveal(!revealed)}><Ellipsis /></button>}
    </div>
  </div>
  if (legacy) return row
  return <div ref={root} onKeyDown={e => {
    if (e.key === "Escape") reveal(false)
    if (e.key === "ArrowLeft") reveal(true)
  }} onContextMenu={e => { e.preventDefault(); reveal(true) }}>
    <SwipeRow still={still} height={46} radius={10} actionWidth={72} label={title} open={revealed} onOpenChange={reveal}
      rowColor="transparent" textColor="var(--ink)" drawerColor="var(--archive)" actionColor="#ba3e50"
      disabled={disabled} actions={[
        { id: "delete", label: "Удалить", icon: <Trash2 size={16} />, dismiss: false, onSelect: () => confirm(chat) },
        { id: "archive", label: chat.archived ? "Вернуть" : "В архив",
          icon: chat.archived ? <ArchiveRestore size={16} /> : <Archive size={16} />,
          onSelect: () => update(chat, { archived: !chat.archived }) },
      ]}>{row}</SwipeRow>
  </div>
}
