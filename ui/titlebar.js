// Barra de título propia (solo Linux): la ventana se abre sin el borde del sistema
// y aquí se dibuja uno con el aspecto de Windows 11 en modo oscuro, para que la app
// se vea igual en GNOME, KDE, XFCE, etc.
(async () => {
  const tauri = window.__TAURI__;
  if (!tauri || !tauri.window) return;
  const platform = await tauri.core.invoke('platform');
  if (platform !== 'linux') return;
  const win = tauri.window.getCurrentWindow();

  const svg = (d) => `<svg viewBox="0 0 10 10" aria-hidden="true">${d}</svg>`;
  const GLYPH = {
    min: svg('<path d="M0 5.5h10"/>'),
    max: svg('<rect x="0.5" y="0.5" width="9" height="9" rx="1"/>'),
    restore: svg('<rect x="0.5" y="2.5" width="7" height="7" rx="1"/><path d="M2.5 2.5V1.5a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H7.5"/>'),
    close: svg('<path d="M0.5 0.5l9 9M9.5 0.5l-9 9"/>'),
  };

  const bar = document.getElementById('titlebar');
  bar.innerHTML = `<div class="tb-drag" data-tauri-drag-region>
      <img src="logo.png" alt=""><span class="tb-title" data-tauri-drag-region>Bandolier HIFI Player</span>
    </div>
    <button class="tb-btn tb-min" title="Minimizar">${GLYPH.min}</button>
    <button class="tb-btn tb-max" title="Maximizar">${GLYPH.max}</button>
    <button class="tb-btn tb-close" title="Cerrar">${GLYPH.close}</button>`;
  bar.hidden = false;
  document.body.classList.add('custom-titlebar');

  const maxBtn = bar.querySelector('.tb-max');
  const syncMax = async () => {
    const m = await win.isMaximized();
    document.body.classList.toggle('window-maximized', m);
    maxBtn.innerHTML = m ? GLYPH.restore : GLYPH.max;
    maxBtn.title = m ? 'Restaurar' : 'Maximizar';
  };
  bar.querySelector('.tb-min').addEventListener('click', () => win.minimize());
  maxBtn.addEventListener('click', () => win.toggleMaximize());
  bar.querySelector('.tb-close').addEventListener('click', () => win.close());
  win.onResized(syncMax);
  win.onFocusChanged(({ payload }) => document.body.classList.toggle('window-inactive', !payload));
  syncMax();
})();
