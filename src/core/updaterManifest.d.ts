export interface ReleaseAssetInfo {
  name: string;
  url?: string;
}

export interface ReleaseInfo {
  tag_name?: string;
  tagName?: string;
  body?: string | null;
  published_at?: string | null;
  publishedAt?: string | null;
  assets?: ReleaseAssetInfo[];
}

export function parseArgs(argv: string[]): {
  tag: string;
  releaseId: string;
  repo: string;
  out: string;
};

export function findAsset(assets: ReleaseAssetInfo[], suffix: string): ReleaseAssetInfo;

export function buildCanonicalAssetUrl(repo: string, tag: string, assetName: string): string;

export function buildUpdaterManifest(input: {
  repo: string;
  tag: string;
  release: ReleaseInfo;
  macSig: string;
  winSig: string;
}): {
  version: string;
  notes: string;
  pub_date: string;
  platforms: {
    'darwin-aarch64': { signature: string; url: string };
    'windows-x86_64': { signature: string; url: string };
  };
};
