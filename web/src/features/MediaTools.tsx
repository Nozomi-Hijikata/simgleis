import { type RefObject, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";

function save(blob: Blob, name: string) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 5000);
}

export function MediaTools({
  name,
  stage,
  live,
  ready,
  note,
}: {
  name: string;
  stage: RefObject<HTMLElement | null>;
  live: boolean;
  ready: boolean;
  note: (text: string) => void;
}) {
  const stop = useRef<(() => void) | null>(null);
  const [recording, setRecording] = useState(false);
  useEffect(() => {
    if (!ready || !live) stop.current?.();
    return () => stop.current?.();
  }, [ready, live]);
  async function capture(kind: "save" | "copy" | "record") {
    if (stop.current && kind === "record") {
      stop.current();
      return;
    }
    try {
      const img = stage.current?.querySelector("img");
      if (!img?.naturalWidth) throw Error("Wait for a frame.");
      const canvas = document.createElement("canvas");
      canvas.width = img.naturalWidth;
      canvas.height = img.naturalHeight;
      const ctx = canvas.getContext("2d");
      if (!ctx) throw Error("Canvas unavailable");
      const draw = () => {
        if (img.naturalWidth) ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
      };
      draw();
      const file = `${name}-${Date.now()}`;
      if (kind !== "record") {
        const png = new Promise<Blob>((resolve, reject) =>
          canvas.toBlob((b) => (b ? resolve(b) : reject(Error("PNG unavailable")))),
        );
        if (kind === "copy") {
          await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
          note("Copied PNG");
        } else save(await png, `${file}.png`);
        return;
      }
      const stream = canvas.captureStream(24);
      const recorder = new MediaRecorder(stream);
      const chunks: Blob[] = [];
      recorder.ondataavailable = (e) => {
        if (e.data.size) chunks.push(e.data);
      };
      recorder.onstop = () => {
        if (!chunks.length) {
          note("No frames recorded. Record a longer clip.");
          return;
        }
        save(
          new Blob(chunks, { type: recorder.mimeType }),
          file + (recorder.mimeType.includes("mp4") ? ".mp4" : ".webm"),
        );
      };
      recorder.start(1000);
      const timer = setInterval(draw, 1000 / 24);
      const limit = setTimeout(() => stop.current?.(), 60000);
      setRecording(true);
      stop.current = () => {
        clearInterval(timer);
        clearTimeout(limit);
        stop.current = null;
        if (recorder.state !== "inactive") recorder.stop();
        for (const track of stream.getTracks()) track.stop();
        setRecording(false);
      };
      recorder.onerror = () => {
        stop.current?.();
        note("Recording stopped unexpectedly");
      };
    } catch (e) {
      note(String(e));
    }
  }
  return (
    <div className="toolbar">
      <Button disabled={!ready} onClick={() => capture("save")}>
        Save PNG
      </Button>
      {typeof navigator.clipboard?.write === "function" && (
        <Button disabled={!ready} onClick={() => capture("copy")}>
          Copy
        </Button>
      )}
      {live && typeof MediaRecorder !== "undefined" && (
        <Button disabled={!ready} aria-pressed={recording} onClick={() => capture("record")}>
          {recording ? "Stop recording" : "Record"}
        </Button>
      )}
    </div>
  );
}
