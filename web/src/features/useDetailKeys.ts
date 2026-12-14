import { useEffect } from "react";
export function useDetailKeys(
  busy: boolean,
  armed: boolean,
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
        if (armed) disarm();
        else back();
      } else if (e.key === "ArrowRight") move(1);
      else if (e.key === "ArrowLeft") move(-1);
      else if (e.key === "t" || e.key === "T") document.getElementById("tap")?.click();
    };
    window.addEventListener("keydown", hotkey);
    return () => window.removeEventListener("keydown", hotkey);
  });
}
