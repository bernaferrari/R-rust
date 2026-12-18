import type {
  RuntimeMode,
  RuntimeResponse,
  RuntimeStatus,
  RuntimeCommand,
} from "./protocol"

export type RuntimeResult = {
  output: string
  png?: Uint8Array
  files?: string[]
  file?: Uint8Array
  error?: string
  durationMs: number
}

export type RRuntimeOptions = {
  timeoutMs?: number
  initTimeoutMs?: number
  onStatus?: (status: RuntimeStatus) => void
}

type Pending = {
  resolve: (result: RuntimeResult) => void
  reject: (error: Error) => void
  timer: ReturnType<typeof setTimeout>
  isWarmup: boolean
}

const DEFAULT_TIMEOUT_MS = 15_000
const DEFAULT_INIT_TIMEOUT_MS = 90_000
const MAX_PENDING = 16

/** A lazily initialized, isolated R interpreter running in a Web Worker. */
export class RRuntime {
  private worker?: Worker
  private workerReady = false
  private nextId = 0
  private generation = 0
  private pending = new Map<number, Pending>()
  private readonly timeoutMs: number
  private readonly initTimeoutMs: number
  private readonly onStatus?: (status: RuntimeStatus) => void

  constructor(options: RRuntimeOptions = {}) {
    this.timeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS
    this.initTimeoutMs = options.initTimeoutMs ?? DEFAULT_INIT_TIMEOUT_MS
    this.onStatus = options.onStatus
  }

  /** Changes when reset, timeout, or disposal revokes the current session. */
  get sessionGeneration(): number {
    return this.generation
  }

  /** Preload and initialize the Wasm module in the background worker. */
  warmup(): Promise<void> {
    if (this.workerReady) return Promise.resolve()
    return this.request({ action: "warmup" }).then(() => undefined)
  }

  /**
   * Reset only the R session inside an idle, already-loaded worker so
   * switching examples avoids re-instantiating the Wasm binary. Falls back
   * to terminating the worker if an evaluation is currently in flight.
   */
  resetSession(): Promise<void> {
    if (!this.worker) return Promise.resolve()
    if (this.pending.size > 0 || !this.workerReady) {
      this.reset()
      return Promise.resolve()
    }
    this.generation += 1
    return this.request({ action: "reset-session" }).then(() => undefined)
  }

  run(code: string, mode: RuntimeMode): Promise<RuntimeResult> {
    if (typeof code !== "string" || code.length === 0)
      return Promise.reject(new Error("Runtime code cannot be empty"))
    return this.request({ code, mode })
  }
  async importFile(path: string, bytes: Uint8Array): Promise<void> {
    if (bytes.byteLength > 1024 * 1024)
      throw new Error("Files are limited to 1 MiB each")
    await this.request({ action: "import-file", path, bytes })
  }
  async exportFile(path: string): Promise<Uint8Array> {
    const result = await this.request({ action: "export-file", path })
    if (!result.file) throw new Error("No file returned by the R session")
    return result.file
  }
  async listFiles(): Promise<string[]> {
    return (await this.request({ action: "list-files" })).files ?? []
  }
  async removeFile(path: string): Promise<void> {
    await this.request({ action: "remove-file", path })
  }
  private armTimeout(
    id: number,
    durationMs: number
  ): ReturnType<typeof setTimeout> {
    return setTimeout(() => {
      const pending = this.pending.get(id)
      if (!pending) return
      this.pending.delete(id)
      const message = this.workerReady
        ? "R runtime timed out and was reset"
        : "R runtime took too long to load and was reset"
      const error = new Error(message)
      this.resetWorker(error)
      pending.reject(error)
    }, durationMs)
  }
  private request(command: RuntimeCommand): Promise<RuntimeResult> {
    if (this.pending.size >= MAX_PENDING)
      return Promise.reject(
        new Error(
          "Too many runtime requests; wait for the current work to finish"
        )
      )
    this.ensureWorker()
    const id = ++this.nextId
    const generation = this.generation
    const isWarmup = command.action === "warmup"
    this.onStatus?.(this.workerReady ? "running" : "loading")
    return new Promise<RuntimeResult>((resolve, reject) => {
      const waitMs = this.workerReady ? this.timeoutMs : this.initTimeoutMs
      const timer = this.armTimeout(id, waitMs)
      this.pending.set(id, { resolve, reject, timer, isWarmup })
      if (generation !== this.generation) return
      this.worker!.postMessage({ id, ...command })
    })
  }

  reset(): void {
    this.resetWorker(
      new Error("R runtime reset; in-memory objects were cleared")
    )
  }

  dispose(): void {
    this.resetWorker(new Error("R runtime disposed"))
    this.onStatus?.("reset")
  }

  private ensureWorker() {
    if (this.worker) return
    this.workerReady = false
    this.onStatus?.("loading")
    const worker = new Worker(
      new URL("./r-runtime-worker.ts", import.meta.url),
      { type: "module" }
    )
    worker.onmessage = ({ data }: MessageEvent<RuntimeResponse>) =>
      this.receive(data)
    worker.onerror = () =>
      this.resetWorker(new Error("R runtime worker failed and was reset"))
    this.worker = worker
  }

  private receive(data: RuntimeResponse) {
    if ("type" in data) {
      this.workerReady = true
      let hasWork = false
      for (const [id, pending] of this.pending.entries()) {
        clearTimeout(pending.timer)
        pending.timer = this.armTimeout(id, this.timeoutMs)
        if (!pending.isWarmup) hasWork = true
      }
      if (hasWork) this.onStatus?.("running")
      return
    }
    const request = this.pending.get(data.id)
    if (!request) return // stale response from a terminated worker
    clearTimeout(request.timer)
    this.pending.delete(data.id)
    if (!data.ok) {
      request.reject(new Error(data.error))
      if (data.fatal)
        this.resetWorker(new Error(`${data.error}; session reset`))
      else this.onStatus?.("error")
      return
    }
    request.resolve({
      output: data.output,
      png: data.png,
      files: data.files,
      file: data.file,
      error: data.error,
      durationMs: data.durationMs,
    })
    if (this.pending.size === 0) {
      this.onStatus?.("ready")
    }
  }

  private resetWorker(reason: Error) {
    this.generation += 1
    this.workerReady = false
    this.worker?.terminate()
    this.worker = undefined
    for (const request of this.pending.values()) {
      clearTimeout(request.timer)
      request.reject(reason)
    }
    this.pending.clear()
    this.onStatus?.("reset")
  }
}

export type { RuntimeMode, RuntimeStatus } from "./protocol"
