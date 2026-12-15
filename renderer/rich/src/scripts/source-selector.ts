function setupSourceSelector(selector: Element) {
  if (!(selector instanceof HTMLDetailsElement) || selector.dataset.selectorReady === 'true') {
    return;
  }

  selector.dataset.selectorReady = 'true';
  const input = selector.querySelector<HTMLInputElement>('.source-search');
  const optionList = selector.querySelector('.source-options');
  const options = optionList
    ? Array.from(optionList.querySelectorAll<HTMLElement>('.source-option'))
    : [];
  const count = selector.querySelector('.source-selector-count');
  if (!input || options.length === 0) {
    return;
  }

  const filterOptions = () => {
    const query = input.value.trim().toLowerCase();
    let visible = 0;
    for (const option of options) {
      const matches = (option.dataset.search ?? '')
        .toLowerCase()
        .includes(query);
      option.hidden = !matches;
      if (matches) {
        visible += 1;
      }
    }
    if (count) {
      count.textContent = query
        ? `${visible} / ${options.length} 个来源`
        : `${options.length} 个来源`;
    }
  };

  const focusOption = (direction: number) => {
    const visible = options.filter((option) => !option.hidden);
    const active = document.activeElement;
    const current =
      active instanceof HTMLElement
        ? visible.indexOf(active.closest('.source-option') ?? active)
        : -1;
    const next =
      direction > 0
        ? visible[current + 1] ?? visible[0]
        : visible[current - 1] ?? visible.at(-1);
    next?.querySelector('a')?.focus();
  };

  input.addEventListener('input', filterOptions);
  input.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      focusOption(1);
    }
  });
  for (const option of options) {
    option.addEventListener('keydown', (event) => {
      if (event.key === 'ArrowDown') {
        event.preventDefault();
        focusOption(1);
      } else if (event.key === 'ArrowUp') {
        event.preventDefault();
        focusOption(-1);
      } else if (event.key === 'Escape' && selector.open) {
        selector.open = false;
        selector.querySelector('summary')?.focus();
      }
    });
  }
}

function setupSourceSelectors() {
  document
    .querySelectorAll('[data-source-selector]')
    .forEach(setupSourceSelector);
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', setupSourceSelectors, {
    once: true,
  });
} else {
  setupSourceSelectors();
}
document.addEventListener('astro:page-load', setupSourceSelectors);
