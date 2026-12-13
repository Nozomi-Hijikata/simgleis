import type { Catalog, Lane, Request } from "@/generated/protocol";
export const token = location.hash.slice(1) || sessionStorage.getItem("consoleToken") || "";
if (location.hash) {
  sessionStorage.setItem("consoleToken", token);
  history.replaceState(null, "", location.pathname);
}
export const target = ({ name, lease }: Lane) => ({ name, lease });
export async function api(body: Request, signal?: AbortSignal, tag?: string) {
  const r = await fetch("/api/v1", {
    method: "POST",
    signal,
    headers: {
      "Content-Type": "application/json",
      "X-Simgleis": token,
      ...(tag ? { "X-Simgleis-Frame": tag } : {}),
    },
    body: JSON.stringify(body),
  });
  if (!r.ok)
    throw Error(r.status === 403 ? "Open the full URL printed by simgleis." : await r.text());
  return r;
}
export type Status = Catalog & { viewOnly: boolean };
export async function list({ signal }: { signal: AbortSignal }): Promise<Status> {
  return (await api({ op: "list" }, signal)).json();
}

// Keep HTTP connections available for management and inspector requests.
let captures = 0;
const waiting: Array<() => void> = [];
export async function snapshot(name: string, lease: string, signal: AbortSignal, tag?: string) {
  if (captures >= 4) await new Promise<void>((resume) => waiting.push(resume));
  else captures++;
  try {
    signal.throwIfAborted();
    const response = await api({ op: "screen", name, lease }, signal, tag);
    if (response.status === 204) return null;
    return {
      data: await response.blob(),
      tag: response.headers.get("X-Simgleis-Frame") ?? undefined,
    };
  } finally {
    const next = waiting.shift();
    if (next) next();
    else captures--;
  }
}
