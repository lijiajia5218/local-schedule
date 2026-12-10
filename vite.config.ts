import { fileURLToPath, URL } from 'node:url';
import { defineConfig, type Plugin } from 'vite';
import vue from '@vitejs/plugin-vue';
import { shouldExcludeWindowsFonts } from './src/core/fontTarget';

const FONT_PACKAGE_PREFIX = '@fontsource-variable/';
const EMPTY_FONT_STUB_ID = '\0empty-font-stub';

function excludeMacosFontsPlugin(): Plugin {
  const exclude = shouldExcludeWindowsFonts(process.env, process.platform);
  return {
    name: 'exclude-macos-fonts',
    enforce: 'pre',
    resolveId(source) {
      if (exclude && source.startsWith(FONT_PACKAGE_PREFIX)) {
        return EMPTY_FONT_STUB_ID;
      }
      return null;
    },
    load(id) {
      if (id === EMPTY_FONT_STUB_ID) {
        return 'export {};';
      }
      return null;
    },
  };
}

export default defineConfig({
  plugins: [vue(), excludeMacosFontsPlugin()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  envPrefix: ['VITE_', 'TAURI_'],
});
