import type { Lane } from "@/generated/protocol";

export function diskSize(lane: Lane) {
  if (lane.diskBytes == null) return "Size unknown";
  const mib = lane.diskBytes / 1024 ** 2;
  return mib < 1024 ? `${Math.round(mib)} MiB` : `${(mib / 1024).toFixed(1)} GiB`;
}

export function cleanup(lane: Lane) {
  if (lane.reclaimAt == null) return "No automatic deletion";
  const action = lane.retention === "ephemeral" ? "Erase" : "Delete";
  return `${action} after ${new Date(lane.reclaimAt * 1000).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  })}`;
}
