/**
 * Determine whether Windows offline font packages (`@fontsource-variable/*`)
 * should be excluded from the Vite bundle for the target platform.
 * macOS uses native system fonts (`SF Pro Text` / `PingFang SC`) via CSS.
 */
export function shouldExcludeWindowsFonts(
  env: Record<string, string | undefined>,
  hostPlatform: string,
): boolean {
  if (env.VITE_BUNDLE_FONTS === 'true') return false;
  if (env.VITE_BUNDLE_FONTS === 'false') return true;

  const targetTriple = env.TAURI_ENV_TARGET_TRIPLE?.toLowerCase();
  if (targetTriple) {
    return targetTriple.includes('apple-darwin');
  }

  const tauriPlatform = env.TAURI_ENV_PLATFORM?.toLowerCase();
  if (tauriPlatform) {
    return tauriPlatform === 'darwin' || tauriPlatform === 'macos';
  }

  return hostPlatform === 'darwin';
}
