import { describe, expect, it } from "vitest"
import {
  buildShareUrl,
  decodeSharedCode,
  encodeSharedCode,
  MAX_SHARE_CODE_LENGTH,
} from "./share"

describe("shareable snippet links", () => {
  it("roundtrips ASCII and Unicode R snippets through URL-safe hashes", () => {
    const code = 'x <- c("π", "é", "统计")\nplot(1:10, main = "LOESS — café")'
    const url = buildShareUrl(code, "https://rove.r-rust.org", "/editor/")
    expect(url).toMatch(
      /^https:\/\/rove\.r-rust\.org\/editor\/#code=[A-Za-z0-9_-]+$/
    )
    const hash = new URL(url!).hash
    expect(decodeSharedCode(hash)).toBe(code)
  })

  it("roundtrips the full UTF-16 limit even with three-byte characters", () => {
    const code = "統".repeat(MAX_SHARE_CODE_LENGTH)
    const encoded = encodeSharedCode(code)
    expect(decodeSharedCode(`#code=${encoded}`)).toBe(code)
  })

  it("keeps a leading byte order mark in the shared source", () => {
    const code = "\uFEFFprint(1)"
    expect(decodeSharedCode(`#code=${encodeSharedCode(code)}`)).toBe(code)
  })

  it("enforces the decoded limit even for compact ASCII hashes", () => {
    const payload = btoa("a".repeat(MAX_SHARE_CODE_LENGTH + 1)).replace(
      /=+$/,
      ""
    )
    expect(decodeSharedCode(`#code=${payload}`)).toBeNull()
  })

  it("rejects empty, oversized, or malformed hashes cleanly", () => {
    expect(encodeSharedCode("   ")).toBeNull()
    expect(encodeSharedCode("a".repeat(MAX_SHARE_CODE_LENGTH + 1))).toBeNull()
    expect(decodeSharedCode("")).toBeNull()
    expect(decodeSharedCode("#other=abc")).toBeNull()
    expect(decodeSharedCode("#code=!!!not-base64!!!")).toBeNull()
  })
})
