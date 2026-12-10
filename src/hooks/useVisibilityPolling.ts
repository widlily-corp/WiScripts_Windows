import { useEffect, useRef } from 'react';

export interface UseVisibilityPollingOptions {
  /** Whether background polling is currently enabled. */
  enabled: boolean;
  /** Interval in milliseconds between the end of one poll and the start of the next. */
  intervalMs: number;
  /** Execute immediately when enabled becomes true (default: false). */
  immediate?: boolean;
}

/**
 * Visibility-aware recursive polling hook.
 * Uses sequential setTimeout so slow IPC calls never stack, prevents concurrent
 * execution with an in-flight guard, and pauses while document.hidden is true.
 */
export function useVisibilityPolling(
  callback: () => Promise<unknown> | void,
  { enabled, intervalMs, immediate = false }: UseVisibilityPollingOptions
): void {
  const callbackRef = useRef(callback);
  callbackRef.current = callback;

  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const inFlightRef = useRef<boolean>(false);

  useEffect(() => {
    const clearScheduled = () => {
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };

    if (!enabled) {
      clearScheduled();
      return;
    }

    let disposed = false;

    const scheduleNext = () => {
      clearScheduled();
      if (!disposed && !document.hidden) {
        timerRef.current = setTimeout(() => {
          void runPoll();
        }, intervalMs);
      }
    };

    const runPoll = async () => {
      if (disposed || document.hidden || inFlightRef.current) {
        if (!disposed && !document.hidden && !inFlightRef.current) {
          scheduleNext();
        }
        return;
      }
      inFlightRef.current = true;
      try {
        await callbackRef.current();
      } finally {
        inFlightRef.current = false;
        scheduleNext();
      }
    };

    const handleVisibilityChange = () => {
      if (document.hidden) {
        clearScheduled();
      } else if (!disposed) {
        void runPoll();
      }
    };

    document.addEventListener('visibilitychange', handleVisibilityChange);

    if (!document.hidden) {
      if (immediate) {
        void runPoll();
      } else {
        scheduleNext();
      }
    }

    return () => {
      disposed = true;
      clearScheduled();
      document.removeEventListener('visibilitychange', handleVisibilityChange);
    };
  }, [enabled, intervalMs, immediate]);
}
