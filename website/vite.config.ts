import path from "path"
import tailwindcss from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineConfig } from "vite"

// https://vite.dev/config/
export default defineConfig({
  base: process.env.SITE_URL
    ? new URL(process.env.SITE_URL).pathname.replace(/\/?$/, "/")
    : "/",
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": path.resolve(import.meta.dirname, "./src"),
    },
    dedupe: ["@codemirror/state", "@codemirror/view", "@codemirror/language"],
  },
})
