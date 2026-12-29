import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ProcessProgress } from "../store/useWorkspaceStore";

export function onProcessProgress(
  handler: (progress: ProcessProgress) => void
): Promise<UnlistenFn> {
  return listen<ProcessProgress>("process-progress", (event) => {
    handler(event.payload);
  });
}