import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { THEME_PREF_KEY, useThemeStore } from '@/stores/themeStore';

function mockStorage(): Storage {
  const map = new Map<string, string>();
  return {
    get length() {
      return map.size;
    },
    clear() {
      map.clear();
    },
    getItem(key: string) {
      return map.has(key) ? (map.get(key) ?? null) : null;
    },
    key(index: number) {
      return Array.from(map.keys())[index] ?? null;
    },
    removeItem(key: string) {
      map.delete(key);
    },
    setItem(key: string, value: string) {
      map.set(key, String(value));
    },
  };
}

describe('themeStore', () => {
  beforeEach(() => {
    vi.stubGlobal('localStorage', mockStorage());
    setActivePinia(createPinia());
  });

  it('defaults to light theme when storage is empty', () => {
    const store = useThemeStore();
    expect(store.preference).toBe('light');
    expect(store.resolvedTheme).toBe('light');
    expect(store.isDark).toBe(false);
  });

  it('persists explicit theme preference and toggles cleanly', () => {
    const store = useThemeStore();
    store.setTheme('dark');
    expect(store.preference).toBe('dark');
    expect(store.resolvedTheme).toBe('dark');
    expect(localStorage.getItem(THEME_PREF_KEY)).toBe('dark');

    store.toggleTheme();
    expect(store.preference).toBe('light');
    expect(store.resolvedTheme).toBe('light');
    expect(localStorage.getItem(THEME_PREF_KEY)).toBe('light');
  });

  it('restores persisted dark preference on fresh store instance', () => {
    localStorage.setItem(THEME_PREF_KEY, 'dark');
    setActivePinia(createPinia());
    const store = useThemeStore();
    expect(store.preference).toBe('dark');
    expect(store.isDark).toBe(true);
  });

  it('follows system color scheme when set to system', () => {
    const listeners: Array<(e: MediaQueryListEvent) => void> = [];
    vi.stubGlobal('window', {
      matchMedia: vi.fn().mockReturnValue({
        matches: true,
        addEventListener: (_: string, cb: (e: MediaQueryListEvent) => void) => {
          listeners.push(cb);
        },
        removeEventListener: vi.fn(),
      }),
    });

    const store = useThemeStore();
    store.setTheme('system');
    store.init();
    expect(store.resolvedTheme).toBe('dark');

    listeners.forEach((cb) => cb({ matches: false } as MediaQueryListEvent));
    expect(store.resolvedTheme).toBe('light');
    vi.unstubAllGlobals();
  });
});
