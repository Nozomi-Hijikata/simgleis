// Compare decode and draw paths without changing the shipped browser runtime.
import { chromium } from "playwright";
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  const page = await browser.newPage();
  const results = await page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 1170;
    canvas.height = 2532;
    const ctx = canvas.getContext("2d")!;
    for (let i = 0; i < 160; i++) {
      ctx.fillStyle = "hsl(" + i + " 50% 50%)";
      ctx.fillRect(0, i * 16, 1170, 16);
      ctx.fillStyle = "white";
      ctx.fillText("Simulator " + i, 20, i * 16 + 12);
    }
    const blob = await new Promise<Blob>((resolve) =>
      canvas.toBlob((b) => resolve(b!), "image/jpeg", 0.9),
    );
    const workerUrl = URL.createObjectURL(
      new Blob(
        [
          "onmessage=async e=>{const b=await createImageBitmap(e.data);postMessage(b,[b])}",
        ],
        { type: "text/javascript" },
      ),
    );
    const worker = new Worker(workerUrl);
    const runs = { image: [] as number[], worker: [] as number[] };
    for (let i = 0; i < 55; i++) {
      const order = ["image", "worker"] as const;
      for (const mode of i % 2 ? [...order].reverse() : order) {
        const start = performance.now();
        if (mode === "image") {
          const image = new Image();
          image.src = URL.createObjectURL(blob);
          await image.decode();
          ctx.drawImage(image, 0, 0);
          URL.revokeObjectURL(image.src);
        } else {
          const bitmap = await new Promise<ImageBitmap>((resolve, reject) => {
            worker.onmessage = (e) => resolve(e.data);
            worker.onerror = reject;
            worker.postMessage(blob);
          });
          ctx.drawImage(bitmap, 0, 0);
          bitmap.close();
        }
        if (i >= 5) runs[mode].push(performance.now() - start);
      }
    }
    worker.terminate();
    URL.revokeObjectURL(workerUrl);
    return Object.entries(runs).map(([mode, t]) => {
      t.sort((a, b) => a - b);
      return { mode, jpegBytes: blob.size, p50Ms: t[24], p95Ms: t[47] };
    });
  });
  console.table(results);
} finally {
  await browser.close();
}
