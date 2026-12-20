import tablet from "../../docs/screenshots/android-tablet.png"

export const pages = {
  home: {
    path: "",
    label: "Home",
    title: "R.rs — R in Rust for the browser and Android",
    description:
      "R.rs runs R locally through WebAssembly in the browser and natively on Android. Watch the film or explore data and charts in Rove.",
  },
  console: {
    path: "console/",
    label: "R console",
    title: "Interactive R console in your browser | Rove",
    description:
      "Explore R in a chat-style browser console. Keep variables between commands, view results and plots, and experiment with WebAssembly.",
  },
  editor: {
    path: "editor/",
    label: "R editor",
    title: "Online R editor — Run R in your browser | Rove",
    description:
      "Write and run R in a focused browser editor. Explore data, render plots, and choose automatic or manual execution with WebAssembly.",
  },
  examples: {
    path: "examples/",
    label: "Examples",
    title:
      "18 runnable R examples — Statistics, graphics and simulations | Rove",
    description:
      "Explore editable R examples: LOESS curves, distributions, grid calendars, probability formulas, sampling simulations and everyday data analysis.",
  },
  android: {
    path: "android/",
    label: "Android",
    title: "Rove for Android — R on phones and tablets",
    description:
      "Explore Rove, a native Android app for writing R scripts, running a local console, inspecting data frames and plotting on phones and tablets.",
    image: {
      path: tablet,
      width: 1680,
      height: 1260,
      alt: "Rove running on an Android tablet with the R editor and plot side by side.",
    },
  },
  ai: {
    path: "local-ai/",
    label: "Local AI",
    title: "Local AI for R — Ollama code drafting | Rove",
    description:
      "Draft R code with Ollama on your computer, review it, and run the analysis in your browser.",
  },
  embed: {
    path: "embedding/",
    label: "For builders",
    title: "Embed R in Rust, web and mobile apps | Rove",
    description:
      "Explore the R.rs embedding API, WebAssembly worker runtime, Kotlin and Swift bindings, and portable Vello graphics.",
  },
  compatibility: {
    path: "compatibility/",
    label: "Compatibility",
    title: "R compatibility and runtime limits | Rove",
    description:
      "What Rove supports today, what differs from GNU R, and the current package, graphics and runtime safety limits.",
  },
} as const
export type Page = keyof typeof pages
export function pageHref(page: Page) {
  return import.meta.env.BASE_URL + pages[page].path
}
export function resolvePage(pathname: string): Page | "missing" {
  const base = import.meta.env.BASE_URL
  const path = pathname.startsWith(base)
    ? pathname.slice(base.length)
    : pathname.replace(/^\//, "")
  const normalized = path.replace(/index\.html$/, "").replace(/\/?$/, "/")
  return (
    (Object.keys(pages) as Page[]).find(
      (key) => (pages[key].path || "/") === normalized
    ) ?? "missing"
  )
}
