const themeStorageKey = 'rssongithub-theme';

function syncThemeButton() {
  const root = document.documentElement;
  const button = document.querySelector<HTMLButtonElement>('#theme-toggle');
  if (!button) return;
  button.textContent = root.classList.contains('theme-dark') ? '浅色' : '深色';
}

function updateScrollState() {
  const progress = document.querySelector<HTMLElement>('.progress');
  const toTop = document.querySelector<HTMLElement>('.to-top');
  const maximum = document.documentElement.scrollHeight - window.innerHeight;
  const ratio = maximum > 0 ? window.scrollY / maximum : 0;
  if (progress) {
    progress.style.width = `${ratio * 100}%`;
  }
  toTop?.classList.toggle('visible', window.scrollY > 400);
}

function setupSiteUi() {
  syncThemeButton();
  updateScrollState();
}

document.addEventListener('click', (event) => {
  const target = event.target;
  if (!(target instanceof Element)) return;

  const themeToggle = target.closest('#theme-toggle');
  if (themeToggle) {
    const dark = document.documentElement.classList.toggle('theme-dark');
    localStorage.setItem(themeStorageKey, dark ? 'dark' : 'light');
    syncThemeButton();
    return;
  }

  if (target.closest('.to-top')) {
    window.scrollTo({ top: 0, behavior: 'smooth' });
  }
});

window.addEventListener('scroll', updateScrollState, { passive: true });

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', setupSiteUi, { once: true });
} else {
  setupSiteUi();
}
document.addEventListener('astro:page-load', setupSiteUi);
