import { Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts"

export default function Chart({ title, rows }: { title: string; rows: string[][] }) {
  const points = rows.map(([name, value]) => ({ name, value: Number(value.replace(",", ".")) }))
  return <div className="w-full min-w-0" aria-label={title} role="img">
    <ResponsiveContainer width="100%" height={220}>
      <BarChart data={points}>
        <CartesianGrid vertical={false} stroke="#e2e8eb" />
        <XAxis dataKey="name" fontSize={11} />
        <YAxis width="auto" fontSize={11} />
        <Tooltip />
        <Bar name={title} dataKey="value" fill="#08745e" maxBarSize={56} radius={[5, 5, 0, 0]} isAnimationActive={false} />
      </BarChart>
    </ResponsiveContainer>
  </div>
}
