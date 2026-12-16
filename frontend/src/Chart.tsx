import { Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts"

export default function Chart({ title, rows }: { title: string; rows: string[][] }) {
  const points = rows.map(([name, value]) => ({ name, value: Number(value.replace(",", ".")) }))
  return <div className="w-full min-w-0" aria-label={title} role="img">
    <ResponsiveContainer width="100%" height={220}>
      <BarChart data={points}>
        <CartesianGrid vertical={false} stroke="#383941" />
        <XAxis dataKey="name" stroke="#aaaab7" fontSize={11} />
        <YAxis width="auto" stroke="#aaaab7" fontSize={11} />
        <Tooltip cursor={{ fill: "#ffffff08" }} contentStyle={{ background: "#212129", borderColor: "#454450", borderRadius: 10 }} />
        <Bar name={title} dataKey="value" fill="#b6a4ff" maxBarSize={56} radius={[5, 5, 0, 0]} isAnimationActive={false} />
      </BarChart>
    </ResponsiveContainer>
  </div>
}
