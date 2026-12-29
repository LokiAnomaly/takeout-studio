import { invoke } from "@tauri-apps/api/core";
import type {
  ExportDecisionsPayload,
  PreflightInfo,
  ProcessReport,
} from "../store/useWorkspaceStore";

export interface CheckPreflightArgs {
  sourcePaths: string[];
  outputPath: string;
  decisions?: ExportDecisionsPayload;
}

export interface StartExportArgs {
  sourcePaths: string[];
  outputPath: string;
  decisions: ExportDecisionsPayload;
  resume: boolean;
}

export function checkPreflight(
  args: CheckPreflightArgs
): Promise<PreflightInfo> {
  return invoke<PreflightInfo>("check_preflight", {
    sourcePaths: args.sourcePaths,
    outputPath: args.outputPath,
    decisions: args.decisions,
  });
}

export function startExport(args: StartExportArgs): Promise<ProcessReport> {
  return invoke<ProcessReport>("start_export", {
    sourcePaths: args.sourcePaths,
    outputPath: args.outputPath,
    decisions: args.decisions,
    resume: args.resume,
  });
}

export function cancelExport(): Promise<void> {
  return invoke<void>("cancel_export");
}