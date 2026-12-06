(() => {
  const openModels = new Set();
  let tableWasOpen = false;

  function formatLocalTimestamps(root = document) {
    for (const el of root.querySelectorAll('time[datetime]')) {
      const parsed = new Date(el.getAttribute('datetime'));
      if (!Number.isNaN(parsed.valueOf())) {
        el.textContent = parsed.toLocaleString(undefined, {
          month: 'short',
          day: 'numeric',
          hour: '2-digit',
          minute: '2-digit',
        });
      }
    }
  }

  function snapshotOpenState() {
    openModels.clear();
    for (const row of document.querySelectorAll('details.model-row[open]')) {
      if (row.dataset.modelKey) openModels.add(row.dataset.modelKey);
    }
    const tableDisclosure = document.querySelector('details[data-persist-id="data-table"]');
    if (tableDisclosure) tableWasOpen = tableDisclosure.open;
  }

  function restoreOpenState(root = document) {
    for (const row of root.querySelectorAll('details.model-row')) {
      if (row.dataset.modelKey && openModels.has(row.dataset.modelKey)) {
        row.open = true;
      }
    }
    const tableDisclosure = root.querySelector('details[data-persist-id="data-table"]');
    if (tableDisclosure && tableWasOpen) {
      tableDisclosure.open = true;
    }
  }

  document.addEventListener('DOMContentLoaded', () => {
    formatLocalTimestamps(document);
  });

  document.addEventListener('htmx:beforeSwap', (event) => {
    if (event.detail.target?.id === 'quota-report') {
      snapshotOpenState();
    }
  });

  document.addEventListener('htmx:afterSettle', (event) => {
    const target = event.detail.target ?? document;
    formatLocalTimestamps(target);
    restoreOpenState(target);
    const banner = document.getElementById('htmx-error');
    if (banner) banner.hidden = true;
  });

  function showRefreshError() {
    const banner = document.getElementById('htmx-error');
    if (banner) banner.hidden = false;
  }

  document.addEventListener('htmx:responseError', showRefreshError);
  document.addEventListener('htmx:sendError', showRefreshError);
})();
