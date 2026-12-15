import { defineConfig } from "vitest/config"
import react from "@vitejs/plugin-react"
import tailwindcss from "@tailwindcss/vite"

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: { host: "127.0.0.1", strictPort: true, fs: { allow: ["."] } },
  test: { environment: "jsdom", include: ["tests/**/*.test.tsx"] },
})
