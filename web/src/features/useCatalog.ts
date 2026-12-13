import { useCallback, useEffect, useRef, useState } from "react";
import { control } from "@/transport/control";
import { list, type Status } from "@/transport/http";

// Coalesce notifications during a read, keeping one trailing invalidation.
export function useCatalog() {
  const [data, setData] = useState<Status>();
  const [online, setOnline] = useState(false);
  const [isError, setError] = useState(false);
  const read = useRef(() => {});
  const refetch = useCallback(() => read.current(), []);
  useEffect(() => {
    let running = false,
      dirty = false,
      connected = false,
      timer = 0;
    const controller = new AbortController();
    const { signal } = controller;
    async function load() {
      if (signal.aborted || document.hidden) return;
      if (running) {
        dirty = true;
        return;
      }
      running = true;
      clearTimeout(timer);
      let failed = true;
      try {
        const next = await list({ signal: AbortSignal.any([signal, AbortSignal.timeout(10000)]) });
        if (!signal.aborted) {
          setData(next);
          setError(false);
        }
        failed = false;
      } catch {
        if (!signal.aborted) setError(true);
      } finally {
        running = false;
        if (!signal.aborted) {
          timer = window.setTimeout(load, dirty ? 0 : failed || !connected ? 5000 : 15000);
          dirty = false;
        }
      }
    }
    read.current = load;
    const stop = control.start((value) => {
      connected = value;
      setOnline(value);
      if (!value) refetch();
    }, refetch);
    document.addEventListener("visibilitychange", refetch);
    window.addEventListener("online", refetch);
    refetch();
    return () => {
      controller.abort();
      clearTimeout(timer);
      stop();
      document.removeEventListener("visibilitychange", refetch);
      window.removeEventListener("online", refetch);
    };
  }, [refetch]);
  return { data, online, isError, refetch };
}
