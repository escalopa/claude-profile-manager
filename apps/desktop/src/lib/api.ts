// Typed wrappers over the Tauri commands in src-tauri/src/main.rs.
import { invoke } from "@tauri-apps/api/core";

export type ProfileTarget =
  | { kind: "default" }
  | {
      kind: "profile";
      slug: string;
      name: string;
      color?: string | null;
      note?: string | null;
      created_at: string;
      signed_in_at: string | null;
    };

export type Owner =
  | { kind: "default" }
  | { kind: "profile"; value: string }
  | { kind: "unmanaged"; value: string };

export interface Instance {
  owner: Owner;
  pid: number;
  started_at: number;
  reopened_after_update: boolean;
}

/** A data folder for this name or id that no profile uses yet, e.g. made by another tool. */
export interface ExistingFolder {
  slug: string;
  path: string;
  signed_in: boolean;
}

export interface ProfileRow {
  target: ProfileTarget;
  data_dir: string;
  code_dir: string | null;
  running: Instance[];
  account_id: string | null;
  needs_sign_in: boolean;
}

export interface Profile {
  slug: string;
  name: string;
  color?: string | null;
}

export interface InstanceRow {
  label: string;
  pid: number;
  reopened_after_update: boolean;
}

export interface StatusView {
  install: { kind: string; path: string } | null;
  instances: InstanceRow[];
  suspects: { slug: string; name: string; pid: number; certain: boolean }[];
}

export interface Settings {
  window_frames: boolean;
  window_frames_supported: boolean;
  tray: boolean;
  tray_place: string;
  shortcuts: boolean;
  shortcut_label: string;
  dock_icons: boolean;
  dock_place: string;
  dock_info: string;
  launchers: boolean;
  launchers_place: string;
  launchers_info: string;
}

export type SettingKey = "window-frames" | "tray" | "shortcuts" | "dock-icons" | "launchers";

export interface Check {
  level: "ok" | "warn" | "fail";
  title: string;
  detail: string;
}

export interface SignInResult {
  account_id: string | null;
  signed_in: boolean;
  reopened: string[];
  reopen_errors: string[];
  same_account_as: string[];
}

export const COLORS = ["orange", "red", "yellow", "green", "teal", "blue", "purple", "pink", "gray"];

export const slugOf = (t: ProfileTarget) => (t.kind === "default" ? "default" : t.slug);
export const nameOf = (t: ProfileTarget) => (t.kind === "default" ? "Default" : t.name);

export const api = {
  list: () => invoke<ProfileRow[]>("list_profiles"),
  status: () => invoke<StatusView>("get_status"),
  create: (name: string, slug: string, color: string, copyMcpFrom: string, adopt: boolean) =>
    invoke<Profile>("create_profile", { name, slug, color, copyMcpFrom, adopt }),
  existingFolder: (name: string, slug: string) =>
    invoke<ExistingFolder | null>("existing_folder", { name, slug: slug || null }),
  settings: () => invoke<Settings>("get_settings"),
  setSetting: (key: SettingKey, on: boolean) => invoke<Settings>("set_setting", { key, on }),
  suggestSlug: (name: string) => invoke<string>("suggest_slug", { name }),
  rename: (ident: string, newName: string) => invoke<Profile>("rename_profile", { ident, newName }),
  setColor: (ident: string, color: string | null) => invoke<Profile>("set_color", { ident, color }),
  terminalSetup: (ident: string) => invoke<string>("terminal_setup", { ident }),
  setNote: (ident: string, note: string | null) => invoke<Profile>("set_note", { ident, note }),
  delete: (ident: string, purge: boolean) => invoke<Profile>("delete_profile", { ident, purge }),
  launch: (ident: string) => invoke<"started" | "focused">("launch_profile", { ident }),
  doctor: () => invoke<Check[]>("run_doctor"),
  fix: (includePossible: boolean) => invoke<string[]>("fix_relaunches", { includePossible }),
  openFolder: (ident: string) => invoke<void>("open_folder", { ident }),
  signInBlockers: (ident: string) => invoke<InstanceRow[]>("sign_in_blockers", { ident }),
  signInBegin: (ident: string) => invoke<string>("sign_in_begin", { ident }),
  signInPoll: (slug: string) => invoke<string | null>("sign_in_poll", { slug }),
  signInFinish: (slug: string, confirmed: boolean) =>
    invoke<SignInResult>("sign_in_finish", { slug, confirmed }),
  signInCancel: (slug: string) => invoke<SignInResult>("sign_in_cancel", { slug }),
};

export const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
