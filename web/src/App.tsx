import {
  Check,
  ChevronDown,
  Command,
  Layers,
  LayoutGrid,
  Maximize,
  Monitor,
  Moon,
  PackagePlus,
  PanelRight,
  Plus,
  Radio,
  RotateCw,
  Search,
  Sun,
  Trash2,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "./components/ui/button";
import { type Action, Actions } from "./features/Actions";
import { Detail } from "./features/Detail";
import { Grid } from "./features/Grid";
import { useCatalog } from "./features/useCatalog";
import type { Lane } from "./generated/protocol";
import { moveLane, visible } from "./lib/layout";
import { useLayout } from "./store";

export function App() {
  const [focus, setFocus] = useState(false),
    [busy, setBusy] = useState(false);
  const [selected, select] = useState<string | null>(),
    [streaming, setStreaming] = useState(true),
    [rate, setRate] = useState(3000),
    [query, search] = useState(""),
    [revision, bump] = useState(0);
  const [marked, mark] = useState<string[]>([]),
    [action, choose] = useState<Action>("commands");
  const [review, setReview] = useState<Lane[]>([]);
  const [problem, error] = useState("");
  const dialog = useRef<HTMLDialogElement>(null);
  const { columns, order, theme } = useLayout();
  const { data, refetch, isError, online } = useCatalog();
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);
  const all = data?.lanes ?? [],
    expired = all.filter((l) => l.state === "expired"),
    lanes = visible(all, query, order);
  const viewOnly = data?.viewOnly ?? true;
  const live = streaming && !viewOnly;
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

    dialog.current?.showModal();
  }
  const cycle = () =>
    useLayout.setState({
      theme: theme === "system" ? "dark" : theme === "dark" ? "light" : "system",
    });
  const toggle = () => setStreaming((value) => !value);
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
      if (e.key === "r") refresh();
      if (e.key === "l" && !viewOnly) toggle();
      if (!grid) return;
      if (e.key === "Escape") setFocus(false);
      if (e.key === "f") setFocus(!focus);
      if (e.key === "/") {
        e.preventDefault();
        document.getElementById("search")?.focus();
      }
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  });
  const commands = [
    { title: "Show grid", run: back },
    { title: "Refresh", run: refresh },
    { title: "Switch theme", run: cycle },
    ...lanes.map((l) => ({ title: `Open ${l.name}`, run: () => open(l) })),
  ];
  return (
    <>
      {!focus && (
        <header>
          <div className="brand">
            <img src="/favicon.svg" width="42" height="21" alt="" />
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
      <main aria-label="Simulator console" className={focus ? "focused" : ""}>
        {!focus && (
          <>
            <div className="heading">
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
                  {expired.length > 0 && (
                    <Button
                      disabled={busy}
                      onClick={() => {
                        setReview(expired);
                        prompt("prune");
                      }}
                    >
                      {expired.length} expired · Review
                    </Button>
                  )}
                  {viewOnly && <b>View only</b>}
                </div>
              )}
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
                {!viewOnly && (
                  <Button
                    id="live"
                    title={live ? "Switch to snapshots (L)" : "Stream live video (L)"}
                    aria-pressed={live}
                    disabled={busy}
                    onClick={toggle}
                  >
                    <Radio />
                    Live
                  </Button>
                )}
                {grid && !live && (
                  <div className="select-control">
                    <select
                      aria-label="Refresh rate"
                      id="rate"
                      value={rate}
                      onChange={(e) => setRate(+e.target.value)}
                    >
                      <option value="0">Manual</option>
                      {[1, 3, 5].map((n) => (
                        <option key={n} value={n * 1000}>
                          {n}s refresh
                        </option>
                      ))}
                    </select>
                    <ChevronDown size={16} aria-hidden="true" />
                  </div>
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
                <div className="select-control">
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
                  <ChevronDown size={16} aria-hidden="true" />
                </div>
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
            live={live}
            viewOnly={viewOnly}
            online={online && !isError}
            busy={busy}
            setBusy={setBusy}
            back={back}
          />
        ) : lanes.length ? (
          <Grid
            allowInput={!viewOnly && online && !isError}
            lanes={lanes}
            move={(from, index) => {
              const updated = moveLane(visible(all, "", order), lanes, from, index);
              if (updated) useLayout.setState({ order: updated });
            }}
            open={open}
            refresh={revision}
            live={live}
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
            .filter((l) => !l.controllable && l.state !== "expired")
            .map((l) => (
              <p className="inactive" key={l.lease}>
                {l.name} · {l.state} · {l.owner?.agent ?? "pool"}
              </p>
            ))}
      </main>
      <Actions
        dialog={dialog}
        action={action}
        group={action === "prune" ? review : group}
        viewOnly={viewOnly}
        items={commands}
        setBusy={setBusy}
        error={error}
        mark={mark}
        refresh={refresh}
      />
    </>
  );
}
