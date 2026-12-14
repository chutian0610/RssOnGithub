import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://github.victorchu.info',
  base: '/RssOnGithub',
  output: 'static',
  build: {
    assets: 'assets',
    format: 'file'
  },
  prefetch: {
    prefetchAll: true
  }
});
