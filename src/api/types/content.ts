export interface ModEntry {
  file_name: string;
  name: string;
  mod_id: string | null;
  version: string | null;
  enabled: boolean;
  size: number;
  modified_at: number | null;
  loader_hint: string;
}

export interface ResourcePackEntry {
  file_name: string;
  name: string;
  kind: string;
  enabled: boolean;
  size: number;
  modified_at: number | null;
}

export interface WorldEntry {
  folder_name: string;
  name: string;
  size_bytes: number;
  modified_at: number | null;
  is_running: boolean;
  icon_data_url: string | null;
}

export interface ContentImportSummary {
  imported: number;
  skipped: string[];
}

export interface WorldBackupInfo {
  file_name: string;
  backup_path: string;
  size_bytes: number;
}
