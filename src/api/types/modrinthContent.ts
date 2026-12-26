export type ModrinthContentKind = 'resourcepack' | 'shader';

export interface InstalledModrinthContent {
  kind: ModrinthContentKind;
  projectId: string;
  versionId: string;
  filename: string;
  name: string;
  versionNumber: string;
  sha512: string | null;
  installedAt: number;
}
