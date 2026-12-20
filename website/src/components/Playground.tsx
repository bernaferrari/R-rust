import { useDarkTheme } from "@/theme"
import {
  lazy,
  Suspense,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
} from "react"
import {
  Play,
  Square,
  RotateCcw,
  Download,
  FileDown,
  Smartphone,
  Copy,
  Check,
  Link2,
  Terminal,
  ChartNoAxesCombined,
} from "lucide-react"
import { Toaster } from "@/components/ui/sonner"
import { toast } from "sonner"
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip"
import { Button } from "@/components/ui/button"
import { RRuntime, type RuntimeMode, type RuntimeStatus } from "@/runtime"
import { examples, getExampleCode, type Example } from "@/data/examples"
import { pageHref } from "@/pages"
import { buildShareUrl, MAX_SHARE_CODE_LENGTH } from "@/lib/share"
const CodeEditor = lazy(() => import("./CodeEditor"))
export type PlaygroundInput = {
  code: string
  mode: RuntimeMode
  exampleId?: string
  key: number | string
}
function saveFile(contents: BlobPart, mime: string, name: string) {
  const url = URL.createObjectURL(new Blob([contents], { type: mime }))
  const a = document.createElement("a")
  a.href = url
  a.download = name
  a.click()
  setTimeout(() => URL.revokeObjectURL(url), 1000)
}
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select"

export default function Playground({
  input,
  compact = false,
  onSelect,
  automatic,
  onAutomaticChange,
}: {
  compact?: boolean
  automatic: boolean
  onAutomaticChange: (value: boolean) => void
  input: PlaygroundInput
  onSelect: (example: Example) => void
}) {
  const dark = useDarkTheme()
  const selectedExample = examples.find(
    (example) => example.id === input.exampleId
  )
  // Theme changes may restyle a recipe, but never rewrite a draft or shared script.
  const [draft, setDraft] = useState<string>()
  const code =
    draft ??
    (selectedExample ? getExampleCode(selectedExample, dark) : input.code)
  const [mode, setMode] = useState<"plot" | "console">(
    input.mode === "console" ? "console" : "plot"
  )
  const [busy, setBusy] = useState(false)
  const [slowRun, setSlowRun] = useState(false)
  const [runtimeStatus, setRuntimeStatus] = useState<RuntimeStatus>("idle")
  const runtimeStatusRef = useRef<RuntimeStatus>("idle")
  const busyRunIdRef = useRef<number | null>(null)
  const stopTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const [error, setError] = useState("")
  const [output, setOutput] = useState("")
  const [png, setPng] = useState("")
  const [duration, setDuration] = useState<number>()
  const [feedback, setFeedback] = useState("")
  const [copied, setCopied] = useState(false)
  const [shared, setShared] = useState(false)
  const [downloaded, setDownloaded] = useState(false)
  const downloadTimer = useRef<ReturnType<typeof setTimeout> | undefined>(
    undefined
  )
  const shareTimer = useRef<ReturnType<typeof setTimeout> | undefined>(
    undefined
  )
  useEffect(() => () => clearTimeout(downloadTimer.current), [])
  useEffect(() => () => clearTimeout(shareTimer.current), [])
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  // Visitors following the Android link should never have to download R.
  // Keep the prerendered textarea usable until the playground comes into view.
  const workbench = useRef<HTMLDivElement>(null)
  const [active, setActive] = useState(false)
  useEffect(() => {
    if (compact || !window.IntersectionObserver || !workbench.current) {
      setActive(true)
      return
    }
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        setActive(true)
        observer.disconnect()
      }
    })
    observer.observe(workbench.current)
    return () => observer.disconnect()
  }, [compact])

  const runtime = useRef<RRuntime | null>(null)
  const imageUrl = useRef("")
  const runId = useRef(0)
  const lastInputKey = useRef(input.key)
  const autoTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  useEffect(() => {
    const generation = runId
    const instance = new RRuntime({
      timeoutMs: 20_000,
      onStatus: (status) => {
        runtimeStatusRef.current = status
        setRuntimeStatus(status)
        if (status === "running" && busyRunIdRef.current !== null) {
          const activeId = busyRunIdRef.current
          clearTimeout(stopTimer.current)
          stopTimer.current = setTimeout(() => {
            if (activeId === runId.current) setSlowRun(true)
          }, 800)
        }
      },
    })
    runtime.current = instance
    return () => {
      ++generation.current
      busyRunIdRef.current = null
      clearTimeout(autoTimer.current)
      clearTimeout(stopTimer.current)
      clearTimeout(copyTimer.current)
      clearTimeout(shareTimer.current)
      instance.dispose()
      runtime.current = null
      URL.revokeObjectURL(imageUrl.current)
    }
  }, [])

  useEffect(() => {
    if (active) void runtime.current?.warmup().catch(() => {})
  }, [active])

  useEffect(() => {
    if (input.key === lastInputKey.current) return
    lastInputKey.current = input.key
    clearTimeout(autoTimer.current)
    clearTimeout(stopTimer.current)
    ++runId.current
    busyRunIdRef.current = null
    void runtime.current?.resetSession().catch(() => {})
    setBusy(false)
    setSlowRun(false)
    setDraft(undefined)
    setMode(input.mode === "console" ? "console" : "plot")
    setOutput("")
    setError("")
    setDuration(undefined)
    URL.revokeObjectURL(imageUrl.current)
    imageUrl.current = ""
    setPng("")
  }, [input.key, input.code, input.mode])

  async function run() {
    if (!runtime.current || !code.trim()) return
    clearTimeout(autoTimer.current)
    if (busy) runtime.current.reset()
    const id = ++runId.current
    busyRunIdRef.current = id
    setBusy(true)
    setSlowRun(false)
    clearTimeout(stopTimer.current)
    if (runtimeStatusRef.current !== "loading") {
      stopTimer.current = setTimeout(() => {
        if (id === runId.current) setSlowRun(true)
      }, 800)
    }
    setError("")
    setFeedback("")
    try {
      const result = await runtime.current.run(code, "interactive")
      if (id !== runId.current) return
      setOutput(result.output)
      setError(result.error ?? "")
      setMode((current) =>
        result.png
          ? current === "console" && (result.output || result.error)
            ? "console"
            : "plot"
          : "console"
      )
      setDuration(result.durationMs)
      URL.revokeObjectURL(imageUrl.current)
      imageUrl.current = result.png
        ? URL.createObjectURL(
            new Blob([new Uint8Array(result.png)], { type: "image/png" })
          )
        : ""
      setPng(imageUrl.current)
    } catch (e) {
      if (id === runId.current) {
        setError(e instanceof Error ? e.message : String(e))
        setMode("console")
      }
    } finally {
      if (id === runId.current) {
        busyRunIdRef.current = null
        clearTimeout(stopTimer.current)
        setBusy(false)
      }
    }
  }
  const autoRun = useEffectEvent(() => {
    void run()
  })
  useEffect(() => {
    if (!active || !automatic || !code.trim()) return
    autoTimer.current = setTimeout(() => autoRun(), 650)
    return () => clearTimeout(autoTimer.current)
  }, [active, code, automatic, input.key])

  function changeCode(next: string) {
    ++runId.current
    busyRunIdRef.current = null
    if (busy) runtime.current?.reset()
    setBusy(false)
    setDraft(next)
    if (!next.trim()) {
      setPng("")
      setOutput("")
      setError("")
      setDuration(undefined)
    }
  }
  function changeMode(next: "plot" | "console") {
    setMode(next)
  }
  function reset() {
    clearTimeout(stopTimer.current)
    clearTimeout(autoTimer.current)
    ++runId.current
    busyRunIdRef.current = null
    if (busy) {
      runtime.current?.reset()
    } else {
      void runtime.current?.resetSession().catch(() => {})
    }
    setBusy(false)
    setSlowRun(false)
    setOutput("")
    setPng("")
    setError("")
    setDuration(undefined)
    setFeedback("Session cleared")
    URL.revokeObjectURL(imageUrl.current)
    imageUrl.current = ""
  }
  async function share() {
    const url = buildShareUrl(code, window.location.origin, pageHref("editor"))
    if (!url) {
      setFeedback("Snippet is empty or too long to encode in a share link.")
      return
    }
    try {
      await navigator.clipboard.writeText(url)
      setFeedback("Share link copied")
      setShared(true)
      toast.success("Share link copied")
      clearTimeout(shareTimer.current)
      shareTimer.current = setTimeout(() => {
        setShared(false)
        setFeedback((current) =>
          current === "Share link copied" ? "" : current
        )
      }, 1000)
    } catch {
      window.location.hash = new URL(url).hash
      setFeedback("Share link placed in the address bar.")
    }
  }
  async function copy() {
    try {
      await navigator.clipboard.writeText(code)
      setFeedback("Code copied")
      setCopied(true)
      toast.success("Copied")
      clearTimeout(copyTimer.current)
      copyTimer.current = setTimeout(() => {
        setCopied(false)
        setFeedback((current) => (current === "Code copied" ? "" : current))
      }, 1000)
    } catch {
      setFeedback("Clipboard unavailable. Select the code to copy it.")
    }
  }
  return (
    <section id="playground" className="section playground-section">
      {!compact && (
        <div className="section-heading">
          <div>
            <span className="eyebrow">01 / THE PLAYGROUND</span>
            <h2>
              A little code.
              <br />
              <em>A lot of possibility.</em>
            </h2>
          </div>
          <p>
            Change a number. Break something. Try again.
            <br />
            The output updates as you edit.
          </p>
        </div>
      )}
      <TooltipProvider>
        <div className="playground-example-bar">
          <div className="editor-header-actions">
            <Select
              value={input.exampleId ?? "custom"}
              onValueChange={(value) => {
                const example = examples.find((x) => x.id === value)
                if (example) onSelect(example)
              }}
            >
              <SelectTrigger
                className="recipe-select"
                aria-label="Choose an R example"
              >
                <SelectValue>
                  <span className="recipe-label">
                    {selectedExample?.mode === "plot" && (
                      <img
                        className="recipe-thumbnail"
                        src={`${import.meta.env.BASE_URL}examples/${selectedExample.id}${dark ? "-dark" : ""}.png`}
                        alt=""
                      />
                    )}
                    <span className="recipe-title">
                      {selectedExample?.title ?? "Custom code"}
                    </span>
                  </span>
                </SelectValue>
              </SelectTrigger>
              <SelectContent
                className="recipe-options"
                align="end"
                alignItemWithTrigger={false}
              >
                {examples.map((example) => (
                  <SelectItem key={example.id} value={example.id}>
                    <span className="recipe-label">
                      {example.mode === "plot" ? (
                        <img
                          className="recipe-thumbnail"
                          src={`${import.meta.env.BASE_URL}examples/${example.id}${dark ? "-dark" : ""}.png`}
                          alt=""
                          loading="lazy"
                        />
                      ) : (
                        <span className="recipe-thumbnail recipe-code">R</span>
                      )}
                      {example.title}
                    </span>
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    className="save-script"
                    variant="ghost"
                    aria-label="Save script"
                    disabled={!code.trim()}
                    onClick={() => {
                      const name = `${selectedExample?.id ?? "analysis"}.R`
                      saveFile(code, "text/plain;charset=utf-8", name)
                      toast.success(`Downloading ${name}`, {
                        description:
                          "In R Workbench for Android, choose Files → Open file.",
                      })
                    }}
                  >
                    <FileDown />
                    <span>Save script</span>
                  </Button>
                }
              />
              <TooltipContent>Download R script (.R)</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="ghost"
                    className="icon-control"
                    aria-label="Copy R code"
                    onClick={copy}
                  >
                    <span
                      className="copy-icon-swap"
                      data-copied={copied}
                      aria-hidden="true"
                    >
                      <Check className="copy-check" />
                      <Copy className="copy-original" />
                    </span>
                  </Button>
                }
              />
              <TooltipContent>Copy R code</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="ghost"
                    className="icon-control"
                    aria-label="Copy share link"
                    disabled={
                      !code.trim() || code.length > MAX_SHARE_CODE_LENGTH
                    }
                    onClick={share}
                  >
                    <span
                      className="copy-icon-swap"
                      data-copied={shared}
                      aria-hidden="true"
                    >
                      <Check className="copy-check" />
                      <Link2 className="copy-original" />
                    </span>
                  </Button>
                }
              />
              <TooltipContent>Share link</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="ghost"
                    className="icon-control"
                    aria-label="Reset R session"
                    onClick={reset}
                  >
                    <RotateCcw />
                  </Button>
                }
              />
              <TooltipContent>Reset R session</TooltipContent>
            </Tooltip>
          </div>
        </div>
      </TooltipProvider>
      <div
        className="workbench"
        ref={workbench}
        onFocus={() => setActive(true)}
      >
        <div className="workbench-body">
          <div className="editor-pane">
            <div className="editor-surface">
              {active ? (
                <Suspense
                  fallback={
                    <textarea
                      aria-label="R code editor"
                      className="editor-fallback"
                      value={code}
                      onChange={(e) => changeCode(e.target.value)}
                    />
                  }
                >
                  <CodeEditor code={code} onChange={changeCode} onRun={run} />
                </Suspense>
              ) : (
                <textarea
                  className="editor-fallback"
                  aria-label="R code editor"
                  value={code}
                  onChange={(e) => changeCode(e.target.value)}
                />
              )}
            </div>
          </div>
          <div className="output-pane">
            <div className="pane-topline output-control-bar">
              <div
                className="output-tabs"
                role="group"
                aria-label="Output view"
              >
                <button
                  aria-pressed={mode === "plot"}
                  onClick={() => changeMode("plot")}
                >
                  <ChartNoAxesCombined size={14} />
                  Plot
                </button>
                <button
                  aria-pressed={mode === "console"}
                  disabled={!output && !error}
                  title={
                    !output && !error
                      ? "No console output from this run"
                      : undefined
                  }
                  onClick={() => changeMode("console")}
                >
                  <Terminal size={14} />
                  Console
                </button>
              </div>
              <div className="toolbar-actions">
                <Select
                  value={automatic ? "auto" : "manual"}
                  onValueChange={(value) => {
                    if (value) {
                      clearTimeout(autoTimer.current)
                      onAutomaticChange(value === "auto")
                    }
                  }}
                >
                  <SelectTrigger
                    className="execution-select"
                    aria-label="When to run code"
                  >
                    <SelectValue>
                      {automatic ? "Run automatically" : "Run manually"}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent
                    className="execution-options"
                    align="end"
                    alignItemWithTrigger={false}
                  >
                    <SelectItem value="auto">
                      <span>
                        <strong>Run automatically</strong>
                        <small>Updates after you pause typing</small>
                      </span>
                    </SelectItem>
                    <SelectItem value="manual">
                      <span>
                        <strong>Run manually</strong>
                        <small>Only runs when you choose Run code</small>
                      </span>
                    </SelectItem>
                  </SelectContent>
                </Select>

                {(!automatic || (busy && slowRun)) && (
                  <Button
                    className="run-button"
                    size="sm"
                    onClick={busy ? reset : run}
                    disabled={!code.trim()}
                  >
                    {busy ? <Square /> : <Play fill="currentColor" />}
                    {busy ? "Stop" : "Run code"}
                  </Button>
                )}
              </div>
            </div>
            <div className="result-area" aria-live="polite" aria-busy={busy}>
              <Button
                variant="outline"
                className="icon-control output-download"
                aria-label={
                  mode === "plot" ? "Download plot" : "Download output"
                }
                disabled={mode === "plot" ? !png : !output}
                onClick={() => {
                  if (mode === "plot" && png) {
                    const a = document.createElement("a")
                    a.href = png
                    a.download = "plot.png"
                    a.click()
                  } else saveFile(output, "text/plain", "output.txt")
                  setDownloaded(true)
                  clearTimeout(downloadTimer.current)
                  downloadTimer.current = setTimeout(
                    () => setDownloaded(false),
                    1000
                  )
                }}
              >
                <span
                  className="copy-icon-swap"
                  data-copied={downloaded}
                  aria-hidden="true"
                >
                  <Check className="copy-check" />
                  <Download className="copy-original" />
                </span>
              </Button>

              {error && mode === "console" ? (
                <div className="run-error" role="alert">
                  <strong>Something needs a tweak.</strong>
                  <pre>{output ? `${output.trim()}\n${error}` : error}</pre>
                  <p>Edit the code and try again.</p>
                </div>
              ) : mode === "plot" ? (
                png ? (
                  <img src={png} alt="Plot generated by your R code" />
                ) : (
                  <div className="empty-result">
                    <ChartNoAxesCombined />
                    <p>Your plot will appear here.</p>
                    <span>
                      {automatic
                        ? "Examples run automatically."
                        : "Choose Run code to see the result."}
                    </span>
                  </div>
                )
              ) : (
                <pre className="console-output">
                  {output ||
                    "# Your R output will appear here.\n# Try: mean(c(4, 8, 15, 16, 23, 42))"}
                </pre>
              )}
              {busy ? (
                <div className="working-note">
                  <span className="loading-dot" />
                  {runtimeStatus === "loading"
                    ? "Loading R WebAssembly runtime…"
                    : "Running R on your device…"}
                </div>
              ) : null}
            </div>
            <div className="output-footer">
              <span>
                {duration !== undefined
                  ? `Completed in ${duration < 1000 ? duration.toFixed(0) + " ms" : (duration / 1000).toFixed(2) + " s"}`
                  : "800 × 600"}
              </span>
              <span>{mode === "plot" ? "PNG" : "R console"}</span>
            </div>
          </div>
        </div>
        <div className="sr-only">
          <span role="status">{feedback}</span>
        </div>
      </div>
      <div className="playground-help">
        <details id="compatibility" className="compat-note">
          <summary>What can I run?</summary>
          <p>
            Run R functions, vectors and data frames; seeded random numbers,
            FFT, linear algebra and LOESS; base plots, grid layouts and grob
            trees; and mathematical labels with fractions, Greek letters and
            radicals.
          </p>
          <p>
            Still incomplete: arbitrary CRAN packages and native extensions,
            advanced grid editing and grob measurement, exact device typography,
            and parts of GNU R’s compiler and platform APIs. The examples are
            tested working paths; they do not imply full GNU R compatibility.
          </p>
          <a href={`${import.meta.env.BASE_URL}compatibility/`}>
            Current support and limits ↗
          </a>
        </details>
        <a href={pageHref("android")}>
          <Smartphone size={15} />R on Android
        </a>
      </div>
      <Toaster />
    </section>
  )
}
