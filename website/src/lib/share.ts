const HASH_PREFIX = "#code="
export const MAX_SHARE_CODE_LENGTH = 16_384
// One UTF-16 code unit needs at most three UTF-8 bytes, which encode
// to four base64url characters. Enforce the source limit after decoding.
const MAX_SHARE_PAYLOAD_LENGTH = MAX_SHARE_CODE_LENGTH * 4

function toBase64Url(bytes: Uint8Array): string {
  let binary = ""
  for (let i = 0; i < bytes.length; i++) {
    binary += String.fromCharCode(bytes[i])
  }
  return btoa(binary)
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replace(/=+$/, "")
}

function fromBase64Url(encoded: string): Uint8Array | null {
  if (!encoded || !/^[A-Za-z0-9_-]+$/.test(encoded)) return null
  const padded = encoded
    .replaceAll("-", "+")
    .replaceAll("_", "/")
    .padEnd(Math.ceil(encoded.length / 4) * 4, "=")
  try {
    const binary = atob(padded)
    const bytes = new Uint8Array(binary.length)
    for (let i = 0; i < binary.length; i++) {
      bytes[i] = binary.charCodeAt(i)
    }
    return bytes
  } catch {
    return null
  }
}

export function encodeSharedCode(code: string): string | null {
  if (!code.trim() || code.length > MAX_SHARE_CODE_LENGTH) return null
  const bytes = new TextEncoder().encode(code)
  return toBase64Url(bytes)
}

export function decodeSharedCode(hash: string): string | null {
  if (!hash.startsWith(HASH_PREFIX)) return null
  const payload = hash.slice(HASH_PREFIX.length)
  if (!payload || payload.length > MAX_SHARE_PAYLOAD_LENGTH) return null
  const bytes = fromBase64Url(payload)
  if (!bytes) return null
  try {
    const decoded = new TextDecoder("utf-8", {
      fatal: true,
      ignoreBOM: true,
    }).decode(bytes)
    if (!decoded.trim() || decoded.length > MAX_SHARE_CODE_LENGTH) return null
    return decoded
  } catch {
    return null
  }
}

export function buildShareUrl(
  code: string,
  origin: string,
  editorPath: string
): string | null {
  const encoded = encodeSharedCode(code)
  if (!encoded) return null
  return `${origin}${editorPath}${HASH_PREFIX}${encoded}`
}
