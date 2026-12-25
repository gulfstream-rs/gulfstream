// Runs before the first paint: reads the server configuration and applies the
// theme and brand color. Without a stored preference the system theme is used.
(() => {
  const root = document.documentElement;
  const { page, config } = JSON.parse(document.getElementById('boot-data').textContent);
  window.GULFSTREAM = { page, config };
  root.dataset.page = page;
  try {
    const theme = window.localStorage.getItem('gulfstream:theme');
    if (theme === 'light' || theme === 'dark') root.dataset.theme = theme;
  } catch { /* Storage can be unavailable in private modes. */ }

  const brand = config.presentation.brand_color;
  root.style.setProperty('--brand', brand);
  // Text on the brand color is black or white, whichever is easier to read.
  const [red, green, blue] = [1, 3, 5].map((start) => {
    const channel = parseInt(brand.slice(start, start + 2), 16) / 255;
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  const luminance = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
  root.style.setProperty('--on-brand', luminance > 0.18 ? '#08161a' : '#ffffff');
})();
