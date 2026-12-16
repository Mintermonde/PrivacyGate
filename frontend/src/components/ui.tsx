import type { ComponentProps, ReactNode } from "react"
import { cva, type VariantProps } from "class-variance-authority"
import { CircleAlert, LoaderCircle, RefreshCw } from "lucide-react"

// shadcn/ui (new-york-v4): Button and Card, adapted for native controls.
const buttonVariants = cva(
  "inline-flex min-h-11 items-center justify-center gap-2 rounded-lg text-sm font-bold transition-colors disabled:pointer-events-none disabled:opacity-55 [&_svg]:size-[18px]",
  {
    variants: {
      variant: {
        default: "bg-primary text-graphite hover:bg-white",
        outline: "border bg-panel shadow-xs hover:bg-accent hover:text-primary",
        ghost: "hover:bg-accent hover:text-primary",
        link: "text-primary underline-offset-4 hover:underline",
      },
      size: { default: "px-4 py-2", icon: "size-11", compact: "px-1" },
    },
    defaultVariants: { variant: "default", size: "default" },
  },
)

export function Button({ className, variant, size, ...props }:
  ComponentProps<"button"> & VariantProps<typeof buttonVariants>) {
  return <button data-slot="button" className={buttonVariants({ variant, size, className })} {...props} />
}

export function Card({ className = "", ...props }: ComponentProps<"div">) {
  return <div data-slot="card" className={`flex min-w-0 flex-col gap-4 rounded-2xl border bg-panel p-5 shadow-xs sm:p-6 ${className}`} {...props} />
}

export function Loading({ children = "Загрузка…" }: { children?: ReactNode }) {
  return <p role="status" className="row py-3 text-muted"><LoaderCircle size={18} className="motion-safe:animate-spin" />{children}</p>
}

export function Failure({ error, retry }: { error: Error; retry?: () => void }) {
  return <div role="alert" className="row flex-wrap rounded-lg bg-red-400/10 px-3 py-2 text-red-200">
    <CircleAlert size={18} /><span className="min-w-32 flex-1">{error.message}</span>
    {retry && <Button variant="outline" onClick={retry}><RefreshCw />Повторить</Button>}
  </div>
}

export function Status({ value }: { value: string }) {
  const captions: Record<string, string> = {
    ok: "Выполнено", clarify: "Нужно уточнение", unsupported: "Не поддерживается",
    blocked: "Заблокировано", partial: "Частичный ответ", sent: "Отправлено",
    failed: "Ошибка", passed: "Пройдено", pending: "Ожидает", delivered: "Доставлено",
  }
  return <span className="badge" data-status={value}>{Object.hasOwn(captions, value) ? captions[value] : value}</span>
}

export function GridTable({ columns, rows, label }: { columns: string[]; rows: ReactNode[][]; label: string }) {
  return <div className="overflow-auto rounded-lg border" tabIndex={0} role="region" aria-label={label}>
    <table aria-label={label}>
      <thead><tr>{columns.map((col, i) => <th scope="col" key={i}>{col}</th>)}</tr></thead>
      <tbody>{rows.map((row, i) => <tr key={i}>{row.map((cell, j) => <td key={j}>{cell}</td>)}</tr>)}</tbody>
    </table>
  </div>
}

export function Facts({ items }: { items: [string, ReactNode][] }) {
  return <dl className="grid gap-4 sm:grid-cols-2">{items.map(([name, value]) =>
    <div key={name}><dt>{name}</dt><dd className="font-semibold">{value}</dd></div>)}</dl>
}

export function date(value: string) {
  return value.replace(/^(\d{4})-(\d{2})-(\d{2})$/, "$3.$2.$1")
}
