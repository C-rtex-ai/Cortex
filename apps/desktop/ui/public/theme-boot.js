// Applies the kept theme before the first paint, so a run never flashes the default one (src/theme.ts).
try {
  var theme = window.localStorage.getItem("cortex.theme");
  if (theme && /^[a-z-]+$/.test(theme)) document.documentElement.dataset.theme = theme;
} catch (_) {}
