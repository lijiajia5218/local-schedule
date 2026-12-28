import { computed, ref } from 'vue';
import { defineStore } from 'pinia';

export type ThemePreference = 'light' | 'dark' | 'system';
export type ResolvedTheme = 'light' | 'dark';

export const THEME_PREF_KEY = 'local_schedule_pref_theme';

function readStoredPreference(): ThemePreference {
  try {
    if (typeof localStorage === 'undefined') return 'light';
    const raw = localStorage.getItem(THEME_PREF_KEY);
    if (raw === 'light' || raw === 'dark' || raw === 'system') {
      return raw;
    }
  } catch {
    // ignore storage errors
  }
  return 'light';
}

function querySystemDark(): boolean {
  try {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      return false;
    }
    return window.matchMedia('(prefers-color-scheme: dark)').matches;
  } catch {
    return false;
  }
}

export const useThemeStore = defineStore('theme', () => {
  const preference = ref<ThemePreference>(readStoredPreference());
  const systemDark = ref<boolean>(querySystemDark());
  let mediaCleanup: (() => void) | null = null;

  const resolvedTheme = computed<ResolvedTheme>(() => {
    if (preference.value === 'system') {
      return systemDark.value ? 'dark' : 'light';
    }
    return preference.value;
  });

  const isDark = computed(() => resolvedTheme.value === 'dark');

  function applyDomTheme(): void {
    if (typeof document === 'undefined') return;
    const theme = resolvedTheme.value;
    document.documentElement.dataset.theme = theme;
    document.documentElement.style.colorScheme = theme;
  }

  function persistPreference(next: ThemePreference): void {
    try {
      if (typeof localStorage !== 'undefined') {
        localStorage.setItem(THEME_PREF_KEY, next);
      }
    } catch {
      // ignore storage errors
    }
  }

  function setTheme(next: ThemePreference): void {
    preference.value = next;
    persistPreference(next);
    applyDomTheme();
  }

  function toggleTheme(): void {
    setTheme(resolvedTheme.value === 'dark' ? 'light' : 'dark');
  }

  function init(): void {
    systemDark.value = querySystemDark();
    applyDomTheme();

    if (mediaCleanup) {
      mediaCleanup();
      mediaCleanup = null;
    }

    if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
      const mql = window.matchMedia('(prefers-color-scheme: dark)');
      const onChange = (e: MediaQueryListEvent) => {
        systemDark.value = e.matches;
        if (preference.value === 'system') {
          applyDomTheme();
        }
      };
      if (typeof mql.addEventListener === 'function') {
        mql.addEventListener('change', onChange);
        mediaCleanup = () => mql.removeEventListener('change', onChange);
      } else if (typeof mql.addListener === 'function') {
        mql.addListener(onChange);
        mediaCleanup = () => mql.removeListener(onChange);
      }
    }
  }

  return {
    preference,
    resolvedTheme,
    isDark,
    setTheme,
    toggleTheme,
    init,
  };
});
