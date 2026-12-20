import { useState } from "react"
import {
  ArrowDown,
  ArrowRight,
  ArrowUpRight,
  Code2,
  Database,
  History,
  Smartphone,
} from "lucide-react"
import { pageHref } from "@/pages"
import { buildShareUrl } from "@/lib/share"
import editor from "../../../docs/screenshots/android-phone.png"
import history from "../../../docs/screenshots/android-history.png"
import objects from "../../../docs/screenshots/android-objects.png"
import tablet from "../../../docs/screenshots/android-tablet.png"
import example from "../../../apps/workbench/examples/fuel-economy.R?raw"

// Keep setup reproducible while the native app is distributed as source.
const revision = "fa01e6a1ec68b0f48b9b845dda91c357a5ff81f5"
const repository = "https://github.com/bernaferrari/R-rust"
const exampleHref = buildShareUrl(example, "", pageHref("editor"))

const screens = [
  {
    label: "Editor",
    icon: Code2,
    image: editor,
    alt: "Temperature script above its line plot in the Android editor",
    detail:
      "Run a line, a selection or the whole script. Drag the divider to give your plot more room.",
  },
  {
    label: "History",
    icon: History,
    image: history,
    alt: "Command history open over the console with six recent commands",
    detail:
      "Recall a command, edit it and run it again. Your unfinished input stays in Current draft.",
  },
  {
    label: "Objects",
    icon: Database,
    image: objects,
    alt: "The environment in dark mode with three vectors and a weather data frame",
    detail:
      "Find a variable by name or tap a data frame to explore its rows and columns.",
  },
]

export function AndroidFeature() {
  return (
    <a className="android-feature" href={pageHref("android")}>
      <div>
        <h2>
          R Workbench <em>for Android.</em>
        </h2>
        <p>
          Write scripts, inspect data and plot locally on your phone or tablet.
        </p>
        <span>
          Explore the app <ArrowRight size={17} />
        </span>
      </div>
      <div className="android-devices" aria-hidden="true">
        <img
          className="tablet-frame"
          src={tablet}
          width="1680"
          height="1260"
          alt=""
          loading="lazy"
        />
        <img
          className="phone-frame"
          src={editor}
          width="720"
          height="1600"
          alt=""
          loading="lazy"
        />
      </div>
    </a>
  )
}

export function AndroidPage() {
  const [screen, setScreen] = useState(screens[0])
  return (
    <article className="android">
      <section className="android-intro">
        <div className="android-lead">
          <span className="eyebrow">
            <Smartphone size={16} /> Native Android app
          </span>
          <h1>
            R Workbench
            <br />
            <em>for Android.</em>
          </h1>
          <p>
            Run R on your phone or tablet. Your scripts, console and plots share
            one session, even when you’re offline.
          </p>
          <div className="hero-actions">
            <a className="primary-link" href="#build">
              Build the app <ArrowDown size={17} />
            </a>
            {exampleHref && (
              <a className="secondary-link" href={exampleHref}>
                Try R online <ArrowRight size={16} />
              </a>
            )}
          </div>
        </div>
        <div className="android-switcher">
          <div role="group" aria-label="App screenshots">
            {screens.map((item) => (
              <button
                key={item.label}
                aria-pressed={screen === item}
                onClick={() => setScreen(item)}
              >
                <item.icon size={16} aria-hidden="true" />
                {item.label}
              </button>
            ))}
          </div>
          <p aria-live="polite">{screen.detail}</p>
        </div>
        <figure className="android-stage">
          <img
            className="phone-frame"
            src={screen.image}
            alt={screen.alt}
            width="720"
            height="1600"
            fetchPriority="high"
          />
        </figure>
      </section>
      <section className="android-transfer">
        <img
          className="tablet-frame"
          src={tablet}
          width="1680"
          height="1260"
          loading="lazy"
          alt="R Workbench on a tablet showing a script and console beside the plot"
        />
        <div>
          <h2>
            From browser <em>to device.</em>
          </h2>
          <p>
            Start with a model of fuel economy and vehicle weight. Adjust the
            code in Rove, then take the script with you.
          </p>
          <ol>
            <li>
              Choose <strong>Save script</strong> in the web editor to download
              your <code>.R</code> file.
            </li>
            <li>
              On Android, go to <strong>Files → Open file</strong> in R
              Workbench and select the saved script.
            </li>
            <li>
              Tap <strong>Run all</strong> to see the fitted line and
              coefficients side by side on a tablet.
            </li>
          </ol>
          {exampleHref && (
            <a className="text-link" href={exampleHref}>
              Open the fuel economy example <ArrowRight size={17} />
            </a>
          )}
        </div>
      </section>
      <section id="build" className="android-build">
        <div>
          <h2>
            Build <em>R Workbench.</em>
          </h2>
          <p>
            The app is available from source for 64-bit ARM phones and tablets
            running Android 9 or later.
          </p>
          <a
            className="text-link"
            href={`${repository}/blob/${revision}/apps/workbench/README.md#build-for-android`}
          >
            Full Android setup guide <ArrowUpRight size={16} />
          </a>
        </div>
        <div>
          <p>
            On your computer, unpack the{" "}
            <a href={`${repository}/archive/${revision}.zip`}>source archive</a>
            . Install JDK 17, Android SDK 35, the NDK, Rust and cargo-ndk.
            Connect your device with USB debugging enabled, then run these
            commands from the project root.
          </p>
          <pre>
            <code>{`rustup target add aarch64-linux-android
cd apps/workbench
./gradlew :app:installDebug`}</code>
          </pre>
          <p>
            R Workbench uses the experimental R-rust runtime. Check{" "}
            <a href={pageHref("compatibility")}>package support and limits</a>{" "}
            before moving an analysis.
          </p>
        </div>
      </section>
    </article>
  )
}
