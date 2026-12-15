import { type RefObject, useState } from "react";
import { Button } from "@/components/ui/button";
import type { Lane } from "@/generated/protocol";
import { cleanup, diskSize } from "@/lib/lifecycle";
import { api, target } from "@/transport/http";
export type Action = "create" | "install" | "release" | "prune" | "commands";
type Props = {
  dialog: RefObject<HTMLDialogElement | null>;
  action: Action;
  group: Lane[];
  viewOnly: boolean;
  items: { title: string; run: () => void }[];
  setBusy: (b: boolean) => void;
  error: (problem: string) => void;
  mark: (ids: string[]) => void;
  refresh: () => void;
};
export function Actions({
  dialog,
  action,
  group,
  viewOnly,
  items,
  setBusy,
  error,
  mark,
  refresh,
}: Props) {
  const [term, filter] = useState("");
  const deleting = action === "release" || action === "prune";
  const canPrune = (l: Lane) => !viewOnly && l.prunable;
  const selected = action === "prune" ? group.filter(canPrune) : group;
  const commands = items.filter((c) => c.title.toLowerCase().includes(term.toLowerCase()));
  async function manage(value: string) {
    if (action === "commands") return;
    setBusy(true);
    error("");
    const targets = selected.map(target);
    try {
      if (action === "create") await api({ op: "create", name: value });
      else {
        const results = await Promise.allSettled(
          targets.map((l) =>
            api(action === "install" ? { op: "install", app: value, ...l } : { op: action, ...l }),
          ),
        );
        const failures = results.flatMap((r, i) =>
          r.status === "rejected" ? [`${targets[i].name}: ${r.reason}`] : [],
        );
        if (failures.length) error(failures.join(" · "));
        if (action !== "prune")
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
            release: "Release selected simulators?",
            prune: "Expired lanes",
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
        {!deleting && (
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
            {action === "prune" && (
              <>
                <p>
                  Expired lanes still occupy slots. Run <code>simgleis up</code> as the owner to
                  resume a lane.
                </p>
                {group
                  .filter((l) => !canPrune(l))
                  .map((l) => (
                    <p key={l.lease}>
                      {l.name} · {l.owner?.agent} · {diskSize(l)} · {cleanup(l)}
                    </p>
                  ))}
                {group.length > selected.length && !viewOnly && (
                  <p>
                    Only your own lanes can be deleted here. Check <code>simgleis status</code>{" "}
                    before using <code>simgleis prune</code> to delete all expired devices across
                    owners, including checkpoints.
                  </p>
                )}
              </>
            )}
            {action === "prune" && selected.length > 0 && (
              <strong>Delete these expired lanes?</strong>
            )}
            {action !== "create" &&
              selected.length > 0 &&
              (action === "prune" ? (
                selected.map((l) => (
                  <p key={l.lease}>
                    {l.name} · {l.suspended ? "Stopped" : "Expired"} · {diskSize(l)} · {cleanup(l)}
                  </p>
                ))
              ) : (
                <p>{selected.map((l) => l.name).join(", ")}</p>
              ))}
            {deleting && selected.length > 0 && <p>Device data will be permanently deleted.</p>}
            {(action !== "prune" || selected.length > 0) && (
              <Button
                type="submit"
                variant={deleting ? "danger" : "default"}
                disabled={action !== "create" && !selected.length}
              >
                {action === "prune"
                  ? `Delete ${selected.length} expired`
                  : action === "release"
                    ? "Release devices"
                    : action === "install"
                      ? "Install"
                      : "Create"}
              </Button>
            )}
          </>
        )}
        <Button type="button" onClick={() => dialog.current?.close()}>
          {action === "prune" && !selected.length ? "Close" : "Cancel"}
        </Button>
      </form>
    </dialog>
  );
}
