import { invoke } from "@tauri-apps/api/core";

export type ClipKind = "text" | "url" | "image" | "files";
export type Filter = "all" | "pinned" | "text" | "url" | "image" | "files";

export interface Clip {
  id: string;
  kind: ClipKind;
  text: string | null;
  files: string[] | null;
  assetHash: string | null;
  width: number | null;
  height: number | null;
  byteSize: number | null;
  sourceDeviceName: string;
  sourceAppName: string | null;
  createdAt: number;
  lastUsedAt: number;
  pinned: boolean;
}

export interface AppInfo {
  bundleId: string;
  name: string;
}

export interface Settings {
  paused: boolean;
  maxItems: number;
  deviceName: string;
  excluded: AppInfo[];
  accessibility: boolean;
  launchAtLogin: boolean;
}

export const api = {
  listClips: (query: string, filter: Filter) =>
    invoke<Clip[]>("list_clips", { query, filter }),
  getThumbnail: (hash: string) => invoke<string>("get_thumbnail", { hash }),
  pasteClip: (id: string) => invoke<boolean>("paste_clip", { id }),
  copyClip: (id: string) => invoke<void>("copy_clip", { id }),
  setPinned: (id: string, pinned: boolean) =>
    invoke<void>("set_pinned", { id, pinned }),
  deleteClip: (id: string) => invoke<void>("delete_clip", { id }),
  clearHistory: () => invoke<void>("clear_history"),
  getSettings: () => invoke<Settings>("get_settings"),
  setPaused: (paused: boolean) => invoke<void>("set_paused", { paused }),
  setMaxItems: (maxItems: number) =>
    invoke<void>("set_max_items", { maxItems }),
  listRunningApps: () => invoke<AppInfo[]>("list_running_apps"),
  addExcludedApp: (bundleId: string, name: string) =>
    invoke<void>("add_excluded_app", { bundleId, name }),
  removeExcludedApp: (bundleId: string) =>
    invoke<void>("remove_excluded_app", { bundleId }),
  openAccessibilitySettings: () => invoke<void>("open_accessibility_settings"),
  closeWindow: () => invoke<void>("close_window"),
  setLaunchAtLogin: (enabled: boolean) =>
    invoke<void>("set_launch_at_login", { enabled }),
  quitApp: () => invoke<void>("quit_app"),
};
