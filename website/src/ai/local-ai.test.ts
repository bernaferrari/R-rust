import { afterEach, describe, expect, it, vi } from "vitest"
import {
  chatWithOllama,
  extractRCode,
  listOllamaModels,
  LOCAL_R_SYSTEM_PROMPT,
  normalizeOllamaUrl,
} from "./local-ai"

describe("local AI service validation", () => {
  it("accepts only local Ollama origins", () => {
    expect(normalizeOllamaUrl("http://localhost:11434/")).toBe(
      "http://localhost:11434"
    )
    expect(normalizeOllamaUrl("http://127.0.0.1:11434")).toBe(
      "http://127.0.0.1:11434"
    )
    expect(() => normalizeOllamaUrl("https://example.com")).toThrow()
    expect(() => normalizeOllamaUrl("http://localhost:11434/api")).toThrow()
    expect(() =>
      normalizeOllamaUrl("http://user:pass@localhost:11434")
    ).toThrow()
  })

  it("extracts R fences and rejects other languages or prose", () => {
    expect(extractRCode("```r\nx <- seq(0, 1)\n```")).toBe("x <- seq(0, 1)")
    expect(extractRCode("x <- 1\nplot(x)")).toBe("x <- 1\nplot(x)")
    expect(() => extractRCode("```python\nprint('nope')\n```")).toThrow()
    expect(() => extractRCode("Here is your code:\nx <- 1")).toThrow()
  })
})

describe("local Ollama requests", () => {
  const origin = "http://[::1]:11434"

  function mockOllama() {
    const request = vi.fn<typeof fetch>()
    vi.stubGlobal("fetch", request)
    return request
  }

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it("keeps installed models and drops remote aliases and conflicting duplicates", async () => {
    mockOllama().mockResolvedValueOnce(
      Response.json({
        models: [
          { name: "mock-r" },
          {
            name: "team/cloudberry:8b",
            model: "team/cloudberry:8b",
            details: { family: "llama" },
          },
          { name: "mock-r" },
          { name: "gpt-oss:120b-cloud" },
          { name: "other:CLOUD" },
          { name: "alias", model: "other:cloud" },
          { name: "remote", remote_host: "https://example.test" },
          { name: "conflict" },
          { name: "conflict", remote_model: "larger" },
          { name: "hidden", details: { remote_host: "https://example.test" } },
          { name: "hidden" },
          { name: " " },
          { name: 42 },
          null,
        ],
      })
    )
    await expect(listOllamaModels(origin)).resolves.toEqual([
      "mock-r",
      "team/cloudberry:8b",
    ])
  })

  it("rechecks locally without sending the prompt and drafts without credentials or redirects", async () => {
    const request = mockOllama()
      .mockResolvedValueOnce(Response.json({ models: [{ name: "mock-r" }] }))
      .mockResolvedValueOnce(
        Response.json({ message: { content: "```r\nmean(1:4)\n```" } })
      )
    const { signal } = new AbortController()
    const prompt = "x".repeat(12001)
    await expect(
      chatWithOllama(origin, " mock-r ", prompt, signal)
    ).resolves.toBe("mean(1:4)")
    const options = {
      signal,
      credentials: "omit",
      redirect: "error",
      referrerPolicy: "no-referrer",
      cache: "no-store",
    }
    expect(request).toHaveBeenCalledTimes(2)
    expect(request).toHaveBeenNthCalledWith(1, origin + "/api/tags", options)
    expect(request).toHaveBeenNthCalledWith(2, origin + "/api/chat", {
      ...options,
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        model: "mock-r",
        stream: false,
        messages: [
          { role: "system", content: LOCAL_R_SYSTEM_PROMPT },
          { role: "user", content: prompt.slice(0, 12000) },
        ],
      }),
    })
  })

  it.each(["gpt-oss:120b-cloud", " model:CLOUD ", "alias-cloud:latest"])(
    "rejects %s before any request",
    async (model) => {
      const request = mockOllama()
      await expect(chatWithOllama(origin, model, "private")).rejects.toThrow(
        /local/
      )
      expect(request).not.toHaveBeenCalled()
    }
  )

  it("withholds prompts when an installed model becomes remote", async () => {
    const request = mockOllama()
      .mockResolvedValueOnce(Response.json({ models: [{ name: "writer" }] }))
      .mockResolvedValueOnce(
        Response.json({
          models: [{ name: "writer", remote_model: "external" }],
        })
      )
    const [name] = await listOllamaModels(origin)
    await expect(chatWithOllama(origin, name, "private")).rejects.toThrow(
      /local/
    )
    expect(request.mock.calls.map(([url]) => url)).toEqual([
      origin + "/api/tags",
      origin + "/api/tags",
    ])
  })

  it("withholds prompts when the new endpoint lacks the selected model", async () => {
    const request = mockOllama().mockResolvedValueOnce(
      Response.json({ models: [] })
    )
    await expect(
      chatWithOllama("http://127.0.0.1:9000", "old", "private")
    ).rejects.toThrow(/local/)
    expect(request).toHaveBeenCalledExactlyOnceWith(
      "http://127.0.0.1:9000/api/tags",
      expect.objectContaining({ redirect: "error" })
    )
  })

  it("stops at a failed model check without sending a prompt", async () => {
    const request = mockOllama()
      .mockResolvedValueOnce(
        Response.redirect("https://example.test/tags", 307)
      )
      .mockResolvedValueOnce(Response.json({ models: { name: "mock-r" } }))
    await expect(chatWithOllama(origin, "mock-r", "private")).rejects.toThrow(
      /307/
    )
    await expect(chatWithOllama(origin, "mock-r", "private")).rejects.toThrow(
      /invalid model list/
    )
    expect(request.mock.calls.map(([url]) => url)).toEqual([
      origin + "/api/tags",
      origin + "/api/tags",
    ])
  })

  it("stops before the prompt if the model check is cancelled", async () => {
    const controller = new AbortController()
    const request = mockOllama().mockImplementationOnce(async () => {
      controller.abort()
      return Response.json({ models: [{ name: "local" }] })
    })
    await expect(
      chatWithOllama(origin, "local", "private", controller.signal)
    ).rejects.toMatchObject({ name: "AbortError" })
    expect(request).toHaveBeenCalledTimes(1)
  })
})
