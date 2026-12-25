import { defineConfig } from 'vitepress'

const base = '/gulfstream/'
const site = `https://gulfstream-rs.github.io${base}`
const repository = 'https://github.com/gulfstream-rs/gulfstream'
const description = 'Self-hosted video server: upload, adaptive streaming, embeddable player, audience analytics, and ads with revenue sharing.'

export default defineConfig({
  title: 'Gulfstream',
  description,
  lang: 'en-US',
  base,
  cleanUrls: true,
  lastUpdated: true,
  sitemap: { hostname: site },
  head: [
    ['link', { rel: 'icon', type: 'image/svg+xml', href: `${base}logo.svg` }],
    ['meta', { name: 'theme-color', content: '#0b7d88' }],
    ['meta', { property: 'og:type', content: 'website' }],
    ['meta', { property: 'og:site_name', content: 'Gulfstream' }],
    ['meta', { property: 'og:image', content: `${site}dashboard.png` }],
    ['meta', { name: 'twitter:card', content: 'summary_large_image' }],
  ],
  themeConfig: {
    logo: '/logo.svg',
    nav: [
      { text: 'Guide', link: '/guide/quick-start', activeMatch: '/guide/' },
      { text: 'Reference', link: '/reference/api', activeMatch: '/reference/' },
      { text: 'Changelog', link: `${repository}/blob/main/CHANGELOG.md` },
    ],
    sidebar: [
      {
        text: 'Get started',
        items: [
          { text: 'Quick start', link: '/guide/quick-start' },
          { text: 'Web interface', link: '/guide/web-interface' },
          { text: 'How it works', link: '/guide/architecture' },
        ],
      },
      {
        text: 'Videos',
        items: [
          { text: 'Uploads and imports', link: '/guide/uploads' },
          { text: 'Processing', link: '/guide/processing' },
          { text: 'Player and embedding', link: '/guide/playback' },
          { text: 'Playback protection', link: '/guide/protection' },
        ],
      },
      {
        text: 'Audience and revenue',
        items: [
          { text: 'Analytics', link: '/guide/analytics' },
          { text: 'Ads and revenue share', link: '/guide/monetization' },
        ],
      },
      {
        text: 'Run a server',
        items: [
          { text: 'Accounts and access', link: '/guide/authentication' },
          { text: 'Operations', link: '/guide/operations' },
          { text: 'Security', link: '/guide/security' },
        ],
      },
      {
        text: 'Reference',
        items: [
          { text: 'API', link: '/reference/api' },
          { text: 'OpenAPI document', link: '/reference/openapi' },
          { text: 'Configuration', link: '/reference/configuration' },
          { text: 'Environment variables', link: '/reference/environment' },
          { text: 'Rust library', link: `${site}rustdoc/gulfstream/` },
        ],
      },
      {
        text: 'Project',
        items: [
          { text: 'Contributing', link: '/contributing' },
          { text: 'Releasing', link: '/guide/releasing' },
        ],
      },
    ],
    socialLinks: [{ icon: 'github', link: repository }],
    editLink: {
      pattern: `${repository}/edit/main/docs/:path`,
      text: 'Edit this page on GitHub',
    },
    outline: { level: [2, 3] },
    search: { provider: 'local' },
    footer: {
      message: 'Released under the MIT License.',
      copyright: 'Gulfstream contributors',
    },
  },
})
