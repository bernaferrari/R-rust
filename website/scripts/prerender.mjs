import { readFile, writeFile, mkdir } from "node:fs/promises"
import { resolve, dirname } from "node:path"
import { fileURLToPath, pathToFileURL } from "node:url"
const root = resolve(fileURLToPath(new URL("..", import.meta.url)))
const template = await readFile(resolve(root, "dist/index.html"), "utf8")
const { render, pages } = await import(pathToFileURL(resolve(root, "dist-server/entry-server.js")).href)
const escape = value => value.replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;").replaceAll(">", "&gt;")
// Reserved preview address until the deployment has a public domain.
const site = new URL(process.env.SITE_URL || "https://rove.example/")
if (!["https:", "http:"].includes(site.protocol) || site.username || site.password || site.search || site.hash) {
  throw new Error("SITE_URL must be an HTTP(S) site root without credentials, query or fragment")
}
site.pathname = site.pathname.replace(/\/?$/, "/")

const defaultImage = {
  path: "r-rust-social.png",
  width: 1200,
  height: 630,
  alt: "R.rs — R in Rust. On your device.",
}

function socialMetadata({ path, image = defaultImage }) {
  const canonical = escape(new URL(path, site).href)
  const url = escape(new URL(image.path, site).href)
  const alt = escape(image.alt)
  return [
    `<link rel="canonical" href="${canonical}" />`,
    `<meta property="og:url" content="${canonical}" />`,
    `<meta property="og:image" content="${url}" />`,
    '<meta property="og:image:type" content="image/png" />',
    `<meta property="og:image:width" content="${image.width}" />`,
    `<meta property="og:image:height" content="${image.height}" />`,
    `<meta property="og:image:alt" content="${alt}" />`,
    '<meta name="twitter:card" content="summary_large_image" />',
    `<meta name="twitter:image" content="${url}" />`,
    `<meta name="twitter:image:alt" content="${alt}" />`,
  ].join("\n")
}

// The film is a standalone HTML page copied by Vite, outside the React routes.
const filmPath = resolve(root, "dist/film/index.html")
const film = await readFile(filmPath, "utf8")
await writeFile(filmPath, film.replace("</head>", socialMetadata({ path: "film/" }) + "\n</head>"))

for (const [key, page] of Object.entries(pages)) {
  let html = template.replace('<div id="root"></div>', `<div id="root">${render(key)}</div>`)
    .replace(/<title>.*?<\/title>/s, `<title>${escape(page.title)}</title>`)
    .replace(/<meta\s+name="description"\s+content="[^"]*"\s*\/>/s, `<meta name="description" content="${escape(page.description)}" />`)
    .replace(/<meta\s+property="og:title"\s+content="[^"]*"\s*\/>/s, `<meta property="og:title" content="${escape(page.title)}" />`)
    .replace(/<meta\s+property="og:description"\s+content="[^"]*"\s*\/>/s, `<meta property="og:description" content="${escape(page.description)}" />`)
  html = html.replace("</head>", socialMetadata(page) + "\n</head>")
  const dest = resolve(root, "dist", page.path, "index.html")
  await mkdir(dirname(dest), { recursive: true })
  await writeFile(dest, html)
}
await writeFile(resolve(root, "dist/404.html"), template.replace('<div id="root"></div>', `<div id="root">${render("missing")}</div>`).replace(/<title>.*?<\/title>/s, '<title>Page not found | Rove</title>').replace('</head>', '<meta name="robots" content="noindex" /></head>'))
await writeFile(resolve(root, "dist/sitemap.xml"), `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${Object.values(pages).map(page => `<url><loc>${escape(new URL(page.path, site).href)}</loc></url>`).join("\n")}</urlset>`)
await writeFile(resolve(root, "dist/robots.txt"), `User-agent: *\nAllow: /\nSitemap: ${new URL("sitemap.xml", site).href}\n`)
console.log(`Prerendered ${Object.keys(pages).length} pages, a 404 page and sitemap for ${site.href}`)
