export function parseArgs(argv) {
  const args = {
    tag: '',
    releaseId: '',
    repo: process.env.GITHUB_REPOSITORY || 'lijiajia5218/local-schedule',
    out: 'latest.json',
  };
  for (let i = 0; i < argv.length; i += 1) {
    const key = argv[i];
    const next = argv[i + 1];
    if (key === '--tag' && next) {
      args.tag = next;
      i += 1;
    } else if (key === '--release-id' && next) {
      args.releaseId = next;
      i += 1;
    } else if (key === '--repo' && next) {
      args.repo = next;
      i += 1;
    } else if (key === '--out' && next) {
      args.out = next;
      i += 1;
    }
  }
  if (!args.tag) {
    throw new Error('Missing required --tag argument (e.g. --tag v0.6.4)');
  }
  return args;
}

export function findAsset(assets, suffix) {
  const match = assets.find((asset) => asset.name.endsWith(suffix));
  if (!match) {
    const available = assets.map((a) => a.name).join(', ');
    throw new Error(`Missing release asset ending with "${suffix}". Available: [${available}]`);
  }
  return match;
}

export function buildCanonicalAssetUrl(repo, tag, assetName) {
  return `https://github.com/${repo}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(assetName)}`;
}

export function buildUpdaterManifest({ repo, tag, release, macSig, winSig }) {
  const assets = Array.isArray(release.assets) ? release.assets : [];
  const macBundle = findAsset(assets, '_aarch64.app.tar.gz');
  const winBundle = findAsset(assets, '_x64-setup.exe');

  const trimmedMacSig = (macSig || '').trim();
  const trimmedWinSig = (winSig || '').trim();
  if (!trimmedMacSig || !trimmedWinSig) {
    throw new Error('Downloaded .sig file is empty');
  }

  const resolvedTag = release.tag_name || release.tagName || tag;
  const version = resolvedTag.replace(/^v/, '');
  const pubDate = release.published_at || release.publishedAt || new Date().toISOString();

  return {
    version,
    notes: release.body || '',
    pub_date: pubDate,
    platforms: {
      'darwin-aarch64': {
        signature: trimmedMacSig,
        url: buildCanonicalAssetUrl(repo, resolvedTag, macBundle.name),
      },
      'windows-x86_64': {
        signature: trimmedWinSig,
        url: buildCanonicalAssetUrl(repo, resolvedTag, winBundle.name),
      },
    },
  };
}
