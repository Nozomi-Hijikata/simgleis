import { useEffect } from "react";
export function useDetailKeys(
  busy: boolean,
  mode: string,
  disarm: () => void,
  back: () => void,
  move: (delta: number) => void,
) {
  useEffect(() => {
    const hotkey = (e: KeyboardEvent) => {
      if (
        e.defaultPrevented ||
        e.isComposing ||
        e.repeat ||
        e.metaKey ||
        e.ctrlKey ||
        e.altKey ||
        busy ||
        document.querySelector("dialog[open]") ||
        (e.target as Element).matches("input,select,textarea")
      )
        return;
      if (e.key === "Escape") {
        if (mode !== "off") disarm();
        else back();
      } else if (e.key === "ArrowRight") move(1);
      else if (e.key === "ArrowLeft") move(-1);
      else if (e.key === "l") document.getElementById("live")?.click();
      else if (e.key === "t") document.getElementById("tap")?.click();
      else if (e.key === "T") document.getElementById("repeat")?.click();
    };
    window.addEventListener("keydown", hotkey);
    return () => window.removeEventListener("keydown", hotkey);
  });
}
