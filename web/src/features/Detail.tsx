import {
  ArrowLeft,
  ArrowRight,
  Camera,
  Fullscreen,
  Keyboard,
  MousePointerClick,
  Radio,
  RefreshCw,
  Repeat,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import type { Command, Lane } from "@/generated/protocol";
import { short } from "@/lib/layout";
import { useLayout } from "@/store";
import { control } from "@/transport/control";
import { hasVideo, prioritize } from "@/transport/video";
import { Inspector } from "./Inspector";
import { MediaTools } from "./MediaTools";
import { Screen, type ScreenHandle } from "./Screen";
import { useDetailKeys } from "./useDetailKeys";

export function Detail({
  lane,
  lanes,
  open,
  refresh,
  initialLive,
  viewOnly,
  online,
  setBusy,
  busy,
  back,
}: {
  lane: Lane;
  lanes: Lane[];
  open: (l: Lane) => void;
  refresh: number;
  initialLive: boolean;
  viewOnly: boolean;
  online: boolean;
  setBusy: (value: boolean) => void;
  busy: boolean;
  back: () => void;
}) {
  const [live, setLive] = useState(initialLive),
    [follow, setFollow] = useState(false),
    [ready, setReady] = useState(false);
  const [mode, arm] = useState<"off" | "once" | "repeat">("off");
  const [message, note] = useState(""),
    [timing, setTiming] = useState("");
  const [zoom, setZoom] = useState(100),
    [outline, setOutline] = useState("");
  const [log, setLog] = useState<{ label: string; command?: Command }[]>([]),
    [text, setText] = useState("");
  const screen = useRef<ScreenHandle>(null),
    stage = useRef<HTMLDivElement>(null),
    later = useRef<number>(undefined);
  const panel = useLayout((s) => s.panel);
  const canInput = online && ready && !busy && !viewOnly;
  const invalidText = /[^ -~]/.test(text);
  const disarm = useCallback(() => {
    arm("off");
    note("");
  }, []);
  const onReady = useCallback(
    (value: boolean) => {
      setReady(value);
      if (!value) disarm();
    },
    [disarm],
  );
  useEffect(() => {
    if (!online) disarm();
  }, [online, disarm]);
  useEffect(() => {
    window.addEventListener("blur", disarm);
    return () => {
      window.removeEventListener("blur", disarm);
      clearTimeout(later.current);
    };
  }, [disarm]);
  const previousRefresh = useRef(refresh);
  useEffect(() => {
    if (previousRefresh.current !== refresh) {
      previousRefresh.current = refresh;
      clearTimeout(later.current);
      disarm();
      setOutline("");
    }
  }, [refresh, disarm]);
  const move = (delta: number) => {
    if (!busy) open(lanes[(lanes.indexOf(lane) + lanes.length + delta) % lanes.length]);
  };
  useDetailKeys(busy, mode, disarm, back, move);
  const base = { lane: lane.name, lease: lane.lease };
  async function send(command: Command) {
    if (!canInput) return;
    if (live && !hasVideo(lane.lease)) {
      arm("off");
      note("Waiting for a fresh frame. Nothing sent.");
      return;
    }
    if (live) prioritize(lane.lease);
    if (command.method !== "input.tap") arm("off");
    clearTimeout(later.current);
    setOutline("");
    setBusy(true);
    note("Sending…");
    setTiming("");
    if (mode !== "repeat") arm("off");
    let sent = false;
    try {
      const start = performance.now();
      await control.send(command);
      sent = true;
      if (command.method === "input.type") {
        const submitted = command.params.text;
        setText((draft) => (draft === submitted ? "" : draft));
      }
      const dispatch = performance.now() - start;
      let elapsed = `Dispatch ${Math.round(dispatch)} ms`;
      setLog((old) =>
        [
          {
            label: `${command.method.slice(6)} · ${Math.round(dispatch)} ms`,
            command: command.method === "input.type" ? undefined : command,
          },
          ...old,
        ].slice(0, 10),
      );
      if (!live) {
        const t = performance.now();
        await screen.current?.capture();
        elapsed += ` · First capture ${Math.round(performance.now() - t)} ms`;
        later.current = window.setTimeout(() => {
          screen.current?.capture().catch(() => {});
        }, 450);
      }
      setTiming(elapsed);
      note(
        mode === "repeat" && command.method === "input.tap"
          ? "Repeat taps active · Esc to stop"
          : command.method === "input.tap"
            ? "Tap sent. Verify the result."
            : "Input sent.",
      );
    } catch (e) {
      arm("off");
      note(sent ? "Input sent. Capture failed. Verify before retrying." : String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="detail" style={{ gridTemplateColumns: `minmax(0,1fr) ${panel}px` }}>
      <div className="workspace">
        <nav>
          <Button
            size="icon"
            variant="ghost"
            aria-label="Previous device"
            disabled={busy}
            onClick={() => move(-1)}
          >
            <ArrowLeft />
          </Button>
          <strong id="current" className="truncate">
            {lane.name}
          </strong>
          <Button
            size="icon"
            variant="ghost"
            aria-label="Next device"
            disabled={busy}
            onClick={() => move(1)}
          >
            <ArrowRight />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            aria-label="Fullscreen"
            onClick={() =>
              document.fullscreenElement
                ? document.exitFullscreen()
                : stage.current?.requestFullscreen()
            }
          >
            <Fullscreen />
          </Button>
        </nav>
        <div className="toolbar">
          {!viewOnly && (
            <Button
              id="live"
              aria-pressed={live}
              disabled={busy}
              onClick={() => {
                disarm();
                clearTimeout(later.current);
                setReady(false);
                setOutline("");
                setLive(!live);
                setFollow(false);
              }}
            >
              <Radio />
              Live
            </Button>
          )}
          {!live && (
            <>
              <Button
                id="follow"
                disabled={busy}
                aria-pressed={follow}
                onClick={() => {
                  disarm();
                  setFollow(!follow);
                  note(follow ? "" : "Following every second");
                }}
              >
                <RefreshCw />
                Follow
              </Button>
              <Button
                disabled={busy}
                onClick={() => {
                  disarm();
                  screen.current?.capture().catch((e) => note(String(e)));
                }}
              >
                <Camera />
                Capture
              </Button>
            </>
          )}
          {!viewOnly && (
            <>
              <Button
                id="tap"
                aria-pressed={mode === "once"}
                disabled={!canInput}
                onClick={() => {
                  clearTimeout(later.current);
                  arm(mode === "once" ? "off" : "once");
                  note(mode === "once" ? "" : "Click to tap or drag to swipe");
                }}
              >
                <MousePointerClick />
                Tap
              </Button>
              {live && (
                <Button
                  id="repeat"
                  aria-pressed={mode === "repeat"}
                  disabled={!canInput}
                  onClick={() => {
                    arm(mode === "repeat" ? "off" : "repeat");
                    note(mode === "repeat" ? "" : "Click to tap · Esc to stop");
                  }}
                >
                  <Repeat />
                  Repeat
                </Button>
              )}
            </>
          )}
        </div>
        <div ref={stage} className="viewport">
          <div style={{ width: `${zoom}%`, height: `${zoom}%` }}>
            <Screen
              key={String(live)}
              detail
              ref={screen}
              lane={lane}
              live={live}
              interval={follow ? 1000 : 0}
              paused={mode !== "off" || busy}
              refresh={refresh}
              armed={mode !== "off" && canInput}
              onReady={onReady}
              overlay={outline}
              onSwipe={(from, to) =>
                send({ method: "input.swipe", params: { ...base, from, to, raw: live } })
              }
              onTap={(x, y) => send({ method: "input.tap", params: { ...base, x, y, raw: live } })}
            />
          </div>
        </div>
        <div className="feedback">
          <span id="message" role="status">
            {message || (viewOnly ? "View only" : "T to tap · ← → to switch lanes")}
          </span>
          {timing && <small id="timing">{timing}</small>}
        </div>
      </div>
      <aside>
        <h2>Inspector</h2>
        <MediaTools name={lane.name} stage={stage} live={live} ready={ready} note={note} />
        <label className="resize">
          Zoom {zoom}%
          <input
            type="range"
            min="100"
            max="250"
            step="25"
            value={zoom}
            onChange={(e) => setZoom(+e.target.value)}
          />
        </label>
        {outline && <Button onClick={() => setOutline("")}>Hide bounds</Button>}
        <dl>
          {Object.entries({
            "Last launch": lane.app,
            Device: short(lane.device),
            Runtime: short(lane.runtime),
            Agent: lane.owner?.agent,
            Worktree: lane.owner?.worktree,
            Lease: new Date(lane.expires * 1000).toLocaleTimeString(),
            UDID: lane.udid,
          }).map(([key, value]) => (
            <div key={key}>
              <dt>{key}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
        {!viewOnly && (
          <>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                if (!canInput || !text || invalidText) return;
                disarm();
                send({ method: "input.type", params: { ...base, text } });
              }}
            >
              <input
                placeholder="Type ASCII text"
                aria-label="Keyboard input"
                value={text}
                maxLength={1024}
                aria-invalid={invalidText}
                aria-describedby={invalidText ? "text-error" : undefined}
                onChange={(e) => setText(e.target.value)}
              />
              <Button
                type="submit"
                size="icon"
                aria-label="Send text"
                disabled={!canInput || !text || invalidText}
              >
                <Keyboard />
              </Button>
            </form>
            {invalidText && (
              <p role="alert" id="text-error">
                Use printable ASCII characters only (space through ~).
              </p>
            )}
            <div className="toolbar">
              {[1, -1].map((dir) => (
                <Button
                  key={dir}
                  disabled={!canInput}
                  onClick={() => {
                    disarm();
                    send({
                      method: "input.swipe",
                      params: {
                        ...base,
                        from: [0.5, 0.5 + dir * 0.28],
                        to: [0.5, 0.5 - dir * 0.28],
                        raw: live,
                      },
                    });
                  }}
                >
                  Swipe {dir === 1 ? "↑" : "↓"}
                </Button>
              ))}
            </div>
            <Inspector
              busy={busy}
              lane={lane}
              setBusy={setBusy}
              disarm={disarm}
              note={note}
              overlay={setOutline}
            />
            {log.length > 0 && (
              <>
                <h2>Recent input</h2>
                {log.map((item, i) => (
                  <div className="toolbar" key={String(i) + item.label}>
                    {item.label}
                    {item.command &&
                      item.command.method !== "input.type" &&
                      item.command.params.raw === live && (
                        <Button
                          size="sm"
                          disabled={!canInput}
                          onClick={() => {
                            if (
                              item.command &&
                              window.confirm(
                                `Replay ${item.command.method.slice(6)} on ${lane.name}?`,
                              )
                            )
                              send(item.command);
                          }}
                        >
                          Replay
                        </Button>
                      )}
                  </div>
                ))}
              </>
            )}
          </>
        )}
        <label className="resize">
          Panel width
          <input
            type="range"
            min="260"
            max="480"
            value={panel}
            onChange={(e) => useLayout.setState({ panel: Number(e.target.value) })}
          />
        </label>
      </aside>
    </section>
  );
}
