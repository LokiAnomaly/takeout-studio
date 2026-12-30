import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ProcessProgress } from "../contracts";

export interface ScanProgress {
  stage: string;
  current: number;
  total: number;
  percent: number;
  detail: string;
}

export function onProcessProgress(
  handler: (progress: ProcessProgress) => void
): Promise<UnlistenFn> {
  return listen<ProcessProgress>("process-progress", (event) => {
    handler(event.payload);
  });
}

export function onScanProgress(
  handler: (progress: ScanProgress) => void
): Promise<UnlistenFn> {
  return listen<ScanProgress>("scan-progress", (event) => {
    handler(event.payload);
  });
}