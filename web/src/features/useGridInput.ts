import { useEffect, useState } from "react";
import type { Lane } from "@/generated/protocol";
import { control } from "@/transport/control";
import { hasVideo, prioritize } from "@/transport/video";

export function useGridInput(lanes: Lane[], marked: string[], enabled: boolean, refresh: number) {
  const [armedFor, arm] = useState("");
  const [sending, setSending] = useState(false);
  const [result, report] = useState("");
  const selected = lanes.filter((l) => marked.includes(l.lease));
  const key = JSON.stringify([lanes.map((l) => l.lease), marked, refresh]);
  const armed = enabled && armedFor === key;
  useEffect(() => {
    if (!armed) arm("");
    const cancel = () => arm("");
    const keydown = (event: KeyboardEvent) => {
      if (event.key === "Escape") cancel();
    };
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", keydown);
    return () => {
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", keydown);
    };
  }, [armed]);
  function toggle() {
    arm(armed ? "" : key);
    report("");
  }
  async function tap(source: Lane, x: number, y: number) {
    if (!armed || sending) return;
    const targets = selected.length ? selected : [source];
    if (!targets.includes(source)) return;
    if (targets.some((l) => !hasVideo(l.lease))) {
      arm("");
      report("All selected devices must have a fresh live frame. Nothing sent.");
      return;
    }
    setSending(true);
    const replies = await Promise.allSettled(
      targets.map(async (l) => {
        await control.send({
          method: "input.tap",
          params: { lane: l.name, lease: l.lease, x, y, raw: true },
        });
        // Keep input ahead of video and never accelerate an unconfirmed tap.
        prioritize(l.lease);
      }),
    );
    if (replies.some((r) => r.status === "rejected")) arm("");
    report(
      replies
        .map(
          (r, i) => `${targets[i].name} · ${r.status === "fulfilled" ? "Sent" : String(r.reason)}`,
        )
        .join(" / "),
    );
    setSending(false);
  }
  return { armed, toggle, tap, sending, result, selected };
}
