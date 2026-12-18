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

  it("rejects empty, oversized, or malformed hashes cleanly", () => {
    expect(encodeSharedCode("   ")).toBeNull()
    expect(encodeSharedCode("a".repeat(MAX_SHARE_CODE_LENGTH + 1))).toBeNull()
    expect(decodeSharedCode("")).toBeNull()
    expect(decodeSharedCode("#other=abc")).toBeNull()
    expect(decodeSharedCode("#code=!!!not-base64!!!")).toBeNull()
  })
})
