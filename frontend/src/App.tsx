import { useState } from "react"
import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query"
import { Api, createApi, useApi, type Credential } from "./api"
import { Login, AccessStatus } from "./Login"
import { Shell } from "./Shell"

export function App({ initialToken }: { initialToken?: Credential }) {
  const [message, setMessage] = useState("")
  const [token, setToken] = useState(initialToken)
  function logout(reason = "") {
    setMessage(reason)
    setToken(undefined)
  }
  if (!token) return <Login message={message} enter={setToken} />
  return <Session token={token} logout={logout} />
}

function Session({ token, logout }: { token: Credential; logout: (reason?: string) => void }) {
  const [client] = useState(() => new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false, networkMode: "always" }, mutations: { networkMode: "always" } },
  }))
  const [api] = useState(() => createApi(token, () => {
    client.clear()
    logout("Доступ запрещён. Проверьте токен.")
  }))
  return <QueryClientProvider client={client}>
    <Api.Provider value={api}><Authenticated logout={() => { api.close(); client.clear(); logout() }} /></Api.Provider>
  </QueryClientProvider>
}

function Authenticated({ logout }: { logout: () => void }) {
  const health = useQuery({ queryKey: ["health"], queryFn: useApi().health, refetchInterval: 60000 })
  if (health.isPending) return <AccessStatus />
  if (health.isError && !health.data)
    return <AccessStatus error={health.error} retry={health.refetch} back={logout} />
  return <Shell health={health.data} logout={logout} />
}
