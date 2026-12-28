import { createApp } from 'vue';
import { createPinia } from 'pinia';
import App from './App.vue';
import { useThemeStore } from './stores/themeStore';
import './styles/tokens.css';
import './styles/base.css';

if (document.documentElement.dataset.platform !== 'macos') {
  void import('@fontsource-variable/inter');
  void import('@fontsource-variable/noto-sans-sc');
}

const app = createApp(App);
const pinia = createPinia();
app.use(pinia);

useThemeStore(pinia).init();

app.mount('#app');
