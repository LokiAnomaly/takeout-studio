import { invoke } from "@tauri-apps/api/core";
import type { ScanSummary } from "../store/useWorkspaceStore";

export function scanTakeout(paths: string[]): Promise<ScanSummary> {
  return invoke<ScanSummary>("scan_takeout", { paths });
}