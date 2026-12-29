import { invoke } from "@tauri-apps/api/core";
import type { UpdateInfo } from "../store/useWorkspaceStore";

export function checkForUpdate(): Promise<UpdateInfo> {
  return invoke<UpdateInfo>("check_for_update");
}

export function installUpdate(): Promise<void> {
  return invoke<void>("install_update");
}