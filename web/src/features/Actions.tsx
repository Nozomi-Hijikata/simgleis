import { type RefObject, useState } from "react";
import { Button } from "@/components/ui/button";
import type { Lane } from "@/generated/protocol";
import { api, target } from "@/transport/http";
export type Action = "create" | "install" | "release" | "commands";
type Props = {
  dialog: RefObject<HTMLDialogElement | null>;
  action: Action;
  group: Lane[];
  items: { title: string; run: () => void }[];
  setBusy: (b: boolean) => void;
  error: (problem: string) => void;
  mark: (ids: string[]) => void;
  refresh: () => void;
};
export function Actions({ dialog, action, group, items, setBusy, error, mark, refresh }: Props) {
  const [term, filter] = useState("");
  const commands = items.filter((c) => c.title.toLowerCase().includes(term.toLowerCase()));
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

  return (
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
        {action === "commands" && (
          <small>
            / Filter · Enter Open · F Focus · R Refresh · L Live · ← → Switch · T Tap or drag ·
            Shift + drag Pan · Esc Cancel
          </small>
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
  );
}
