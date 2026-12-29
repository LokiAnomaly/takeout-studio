import { invoke } from "@tauri-apps/api/core";

export function openFolder(path: string): Promise<void> {
  return invoke<void>("open_folder", { path });
}

export function openUrl(url: string): Promise<void> {
  return invoke<void>("open_url", { url });
}