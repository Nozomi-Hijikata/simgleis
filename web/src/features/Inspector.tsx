import { FileDown, Scan } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import type { Lane } from "@/generated/protocol";
import { api, target } from "@/transport/http";
export function Inspector({
  busy,
  setBusy,
  lane,
  note,
  disarm,
  overlay,
}: {
  busy: boolean;
  setBusy: (v: boolean) => void;
  lane: Lane;
  note: (s: string) => void;
  disarm: () => void;
  overlay: (s: string) => void;
}) {
  const [tree, setTree] = useState("");
  async function inspect(op: "inspect" | "stats" | "trace" | "resources") {
    disarm();
    setBusy(true);
    try {
      overlay("");
      const r = await api(op === "resources" ? { op } : { op, ...target(lane) });
      if (op === "trace") {
        const a = document.createElement("a");
        a.href = URL.createObjectURL(await r.blob());
        a.download = `${lane.name}.trace.json`;
        a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 1000);
      } else if (op === "resources") {
        const { cpu, rssKiB } = await r.json();
        note(`Dashboard server · ${cpu}% CPU · ${(rssKiB / 1024).toFixed(1)} MiB RSS`);
      } else {
        const raw = JSON.stringify(await r.json(), null, 2);
        setTree(raw);
        if (op === "inspect") overlay(raw);
      }
    } catch (e) {
      note(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      {" "}
      <div className="toolbar">
        <Button id="inspect" disabled={busy} onClick={() => inspect("inspect")}>
          <Scan />
          Inspect UI
        </Button>
        <Button disabled={busy} onClick={() => inspect("resources")}>
          Resources
        </Button>
        <Button disabled={busy} onClick={() => inspect("stats")}>
          Stats
        </Button>
        <Button disabled={busy} onClick={() => inspect("trace")}>
          <FileDown />
          Trace
        </Button>
      </div>
      {tree && <pre id="tree">{tree}</pre>}
    </>
  );
}
