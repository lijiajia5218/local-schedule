import { createApp } from 'vue';
import { createPinia } from 'pinia';
import App from './App.vue';
import './styles/tokens.css';
import './styles/base.css';

if (document.documentElement.dataset.platform !== 'macos') {
  void import('@fontsource-variable/inter');
  void import('@fontsource-variable/noto-sans-sc');
}

const app = createApp(App);
app.use(createPinia());
app.mount('#app');
