import { useQuery } from "@tanstack/react-query";
import {
  Check,
  Command,
  Layers,
  LayoutGrid,
  Maximize,
  Monitor,
  Moon,
  PackagePlus,
  PanelRight,
  Plus,
  RotateCw,
  Search,
  Sun,
  Trash2,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "./components/ui/button";
import { Detail } from "./features/Detail";
import { Grid } from "./features/Grid";
import type { Lane } from "./generated/protocol";
import { moveLane, visible } from "./lib/layout";
import { useLayout } from "./store";
import { control } from "./transport/control";
import { api, list, target } from "./transport/http";

export function App() {
  const [online, connection] = useState(false),
    [focus, setFocus] = useState(false),
    [busy, setBusy] = useState(false);
  const [selected, select] = useState<string | null>(),
    [rate, setRate] = useState(3000),
    [query, search] = useState(""),
    [revision, bump] = useState(0);
  const [marked, mark] = useState<string[]>([]),
    [action, choose] = useState<"create" | "install" | "release" | "commands">("commands");
  const [problem, error] = useState(""),
    [term, filter] = useState("");
  const dialog = useRef<HTMLDialogElement>(null);
  const { columns, order, theme } = useLayout();
  const { data, refetch, isError } = useQuery({
    queryKey: ["catalog"],
    queryFn: list,
    refetchInterval: online ? 15000 : 5000,
  });
  useEffect(
    () => control.start(connection, () => void refetch({ cancelRefetch: false })),
    [refetch],
  );
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);
  const all = data?.lanes ?? [],
    lanes = visible(all, query, order);
  const viewOnly = data?.viewOnly ?? true;
  const selectedLane = lanes.find((l) => l.lease === selected);
  const group = lanes.filter((l) => marked.includes(l.lease));
  const grid = !selectedLane;
  const cap = data?.capacity;
  useEffect(() => {
    if (!data) return;
    if (selected === undefined) select(lanes.length === 1 ? lanes[0].lease : null);
    else if (selected && !selectedLane) {
      select(null);
      setBusy(false);
    }
  }, [data, selected, selectedLane, lanes]);
  const open = (l: Lane) => {
    if (!busy) {
      select(l.lease);
      setFocus(false);
      error("");
    }
  };
  const back = () => {
    if (!busy) {
      select(null);
      setFocus(false);
      window.scrollTo(0, 0);
    }
  };
  const refresh = () => {
    refetch();
    bump((n) => n + 1);
  };
  function prompt(kind: typeof action) {
    choose(kind);
    filter("");
    dialog.current?.showModal();
  }
  const cycle = () =>
    useLayout.setState({
      theme: theme === "system" ? "dark" : theme === "dark" ? "light" : "system",
    });
  const previousRate = useRef(rate);
  const changeRate = (next: number) => {
    if (next === -1 && rate !== -1) previousRate.current = rate;
    setRate(next);
  };
  const toggle = () => changeRate(rate === -1 ? previousRate.current : -1);
  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      if (dialog.current?.open || busy || e.isComposing || e.repeat) return;
      if ((e.metaKey || e.ctrlKey) && e.key === "k") {
        e.preventDefault();
        prompt("commands");
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if ((e.target as Element).matches("input,textarea,select")) {
        if (e.key === "Escape") (e.target as HTMLElement).blur();
        return;
      }
      if (
        e.key === "r" &&
        !document.querySelector("#tap[aria-pressed=true],#repeat[aria-pressed=true]")
      )
        refresh();
      if (!grid) return;
      if (e.key === "Escape") setFocus(false);
      if (e.key === "f") setFocus(!focus);
      if (e.key === "l" && !viewOnly) toggle();
      if (e.key === "/") {
        e.preventDefault();
        document.getElementById("search")?.focus();
      }
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  });
  async function manage(value: string) {
    if (action === "commands") return;
    setBusy(true);
    error("");
    const targets = group.map(target);
    try {
      if (action === "create") await api({ op: "create", name: value });
      else {
        const results = await Promise.allSettled(
          targets.map((l) =>
            api(
              action === "release" ? { op: "release", ...l } : { op: "install", app: value, ...l },
            ),
          ),
        );
        const failures = results.flatMap((r, i) =>
          r.status === "rejected" ? [`${targets[i].name}: ${r.reason}`] : [],
        );
        if (failures.length) error(failures.join(" · "));
        mark(targets.filter((_, i) => results[i].status === "rejected").map((l) => l.lease));
      }
    } catch (e) {
      error(String(e));
    } finally {
      setBusy(false);
      refresh();
    }
  }
  const commands = [
    { title: "Show grid", run: back },
    { title: "Refresh", run: refresh },
    { title: "Switch theme", run: cycle },
    ...lanes.map((l) => ({ title: `Open ${l.name}`, run: () => open(l) })),
  ].filter((c) => c.title.toLowerCase().includes(term.toLowerCase()));
  return (
    <>
      {!focus && (
        <header>
          <div className="brand">
            <svg width="29" height="29" viewBox="0 0 32 32" fill="none" aria-hidden="true">
              <rect width="32" height="32" rx="9" fill="var(--accent)" />
              <path
                d="M9 7v18m14-18v3c0 9-14 3-14 12m14-3v6"
                stroke="white"
                strokeWidth="3"
                strokeLinecap="round"
              />
            </svg>
            simgleis
          </div>
          <span className="sub">Simulator console</span>
          <span className="grow" />
          <span className="connection">
            <i className={online && !isError ? "dot" : "dot offline"} />
            {isError ? "Offline" : online ? "Connected" : "Reconnecting"}
          </span>
          <Button
            variant="ghost"
            size="icon"
            title="Commands (⌘K)"
            aria-label="Commands"
            disabled={busy}
            onClick={() => prompt("commands")}
          >
            <Command />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            aria-label={`Theme: ${theme}`}
            title={`Theme: ${theme}`}
            onClick={cycle}
          >
            {theme === "light" ? <Sun /> : theme === "dark" ? <Moon /> : <Monitor />}
          </Button>
        </header>
      )}
      <main className={focus ? "focused" : ""}>
        {!focus && (
          <>
            <div className="heading">
              <h1>Local simulators</h1>
              <div className="toolbar">
                <div className="segment">
                  <Button
                    variant="ghost"
                    id="grid"
                    disabled={busy}
                    aria-pressed={grid}
                    onClick={back}
                  >
                    <LayoutGrid />
                    Grid
                  </Button>
                  <Button
                    variant="ghost"
                    id="detail"
                    disabled={busy || !lanes.length}
                    aria-pressed={!grid}
                    onClick={() => open(selectedLane ?? lanes[0])}
                  >
                    <PanelRight />
                    Detail
                  </Button>
                </div>
                {grid && (
                  <select
                    aria-label="Refresh rate"
                    id="rate"
                    value={rate}
                    onChange={(e) => changeRate(+e.target.value)}
                  >
                    {!viewOnly && <option value="-1">Live</option>}
                    <option value="0">Manual</option>
                    {[1, 3, 5].map((n) => (
                      <option key={n} value={n * 1000}>
                        {n}s refresh
                      </option>
                    ))}
                  </select>
                )}
                <Button
                  id="refresh"
                  aria-label="Refresh"
                  title="Refresh (R)"
                  disabled={busy}
                  onClick={refresh}
                  size="icon"
                >
                  <RotateCw />
                </Button>
                {grid && !viewOnly && (
                  <Button variant="default" disabled={busy} onClick={() => prompt("create")}>
                    <Plus />
                    New lane
                  </Button>
                )}
              </div>
            </div>
            {cap && (
              <div className="metrics">
                <span>
                  <b>
                    {cap.managed} / {cap.maximum}
                  </b>{" "}
                  managed
                </span>
                <span>
                  <b>{cap.free}</b> free slots
                </span>
                <span>
                  <b>{cap.batch}</b> batch
                </span>
                <span>
                  <b>{(cap.availableMb / 1024).toFixed(1)} GiB</b> available
                </span>
                {viewOnly && <b>View only</b>}
              </div>
            )}
            {grid && (
              <div className="filters">
                <label className="search">
                  <Search size={16} />
                  <input
                    type="search"
                    id="search"
                    disabled={busy}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !e.nativeEvent.isComposing && lanes.length)
                        open(lanes[0]);
                    }}
                    aria-label="Filter lanes"
                    value={query}
                    placeholder="Find a device or agent"
                    onChange={(e) => {
                      search(e.target.value);
                      mark([]);
                    }}
                  />
                  <kbd>/</kbd>
                </label>
                <span className="grow" />
                {group.length > 0 && (
                  <>
                    <Button disabled={busy} title="Clear selection" onClick={() => mark([])}>
                      <Check />
                      {group.length} selected
                    </Button>
                    {!viewOnly && (
                      <>
                        <Button disabled={busy} onClick={() => prompt("install")}>
                          <PackagePlus />
                          Install
                        </Button>
                        <Button disabled={busy} onClick={() => prompt("release")}>
                          <Trash2 />
                          Release
                        </Button>
                      </>
                    )}
                  </>
                )}
                <select
                  id="columns"
                  aria-label="Grid columns"
                  value={columns}
                  onChange={(e) => useLayout.setState({ columns: +e.target.value })}
                >
                  <option value={0}>Auto layout</option>
                  {[1, 2, 3, 4, 6, 8].map((n) => (
                    <option key={n} value={n}>
                      {n} column{n > 1 ? "s" : ""}
                    </option>
                  ))}
                </select>
                <Button id="focusGrid" onClick={() => setFocus(true)}>
                  <Maximize />
                  Focus
                </Button>
              </div>
            )}
          </>
        )}
        {isError && (
          <p role="alert">Cannot reach the dashboard. Open the full URL printed by simgleis.</p>
        )}
        {problem && <p role="alert">{problem}</p>}
        {selectedLane ? (
          <Detail
            key={selectedLane.lease}
            lane={selectedLane}
            lanes={lanes}
            open={open}
            refresh={revision}
            initialLive={rate === -1}
            viewOnly={viewOnly}
            online={online}
            busy={busy}
            setBusy={setBusy}
            back={back}
          />
        ) : lanes.length ? (
          <Grid
            lanes={lanes}
            move={(from, index) => {
              const updated = moveLane(visible(all, "", order), lanes, from, index);
              if (updated) useLayout.setState({ order: updated });
            }}
            open={open}
            refresh={revision}
            rate={rate}
            focus={focus}
            exit={back}
            marked={marked}
            busy={busy}
            mark={(id) =>
              mark((ids) => (ids.includes(id) ? ids.filter((v) => v !== id) : [...ids, id]))
            }
          />
        ) : (
          <div className="blank">
            <Layers />
            <h2>
              {!data ? "Connecting…" : query ? "No matching devices" : "No accessible devices"}
            </h2>
            {query ? (
              <Button onClick={() => search("")}>Clear search</Button>
            ) : (
              <code>simgleis up</code>
            )}
            <Button onClick={back}>Return to grid</Button>
          </div>
        )}
        {grid &&
          !focus &&
          all
            .filter((l) => !l.controllable)
            .map((l) => (
              <p className="inactive" key={l.lease}>
                {l.name} · {l.state} · {l.owner?.agent ?? "pool"}
              </p>
            ))}
      </main>
      <dialog ref={dialog} onClose={() => filter("")}>
        <h2>
          {
            {
              commands: "Commands",
              install: "Install a Simulator app",
              release: "Delete selected simulators?",
              create: "New lane",
            }[action]
          }
        </h2>
        <form
          key={action}
          onSubmit={(e) => {
            e.preventDefault();
            dialog.current?.close();
            if (action === "commands") commands[0]?.run();
            else manage(term.trim());
          }}
        >
          {action !== "release" && (
            <input
              ref={(el) => el?.focus()}
              aria-label={action}
              placeholder={
                action === "create"
                  ? "Lane name"
                  : action === "commands"
                    ? "Find command or device"
                    : "Absolute path to .app"
              }
              required={action !== "commands"}
              value={term}
              onChange={(e) => filter(e.target.value)}
            />
          )}
          {action === "commands" ? (
            commands.map((c) => (
              <Button
                type="button"
                variant="ghost"
                key={c.title}
                onClick={() => {
                  dialog.current?.close();
                  c.run();
                }}
              >
                {c.title}
              </Button>
            ))
          ) : (
            <>
              {action !== "create" && <p>{group.map((l) => l.name).join(", ")}</p>}
              {action === "release" && <p>Device data will be permanently deleted.</p>}
              <Button
                type="submit"
                variant={action === "release" ? "danger" : "default"}
                disabled={action !== "create" && !group.length}
              >
                {action === "release"
                  ? "Delete devices"
                  : action === "install"
                    ? "Install"
                    : "Create"}
              </Button>
            </>
          )}
          <Button type="button" onClick={() => dialog.current?.close()}>
            Cancel
          </Button>
        </form>
      </dialog>
    </>
  );
}
