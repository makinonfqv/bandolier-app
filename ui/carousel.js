// Vista de carrusel para los álbumes, al estilo Cover Flow: la carátula elegida
// de frente con su vinilo asomando y las demás inclinadas a los lados.
// Se carga antes de app.js; usa su estado (S) y sus utilidades al ejecutarse.

const FLOW = { key: null, pos: 0, target: 0, items: new Map(), raf: 0, el: null, groups: [], sub: null, dragged: false };
const FLOW_SIDE = 9; // carátulas que se dibujan a cada lado; el resto no existe en el DOM

const flowActive = () => S.nav === 'library' && S.tab === 'albums' && !S.route && S.albumView === 'flow' && !!$('#flow');
const flowClamp = (v, a, b) => Math.min(b, Math.max(a, v));

function renderFlow(groups, sub) {
  FLOW.sub = sub;
  return `<div class="flow-wrap"><div class="flow" id="flow"></div>
    <div class="flow-info" id="flow-info"></div>${azIndex(groups.map((g) => g.title))}</div>`;
}

// Se llama después de cada render(): engancha el carrusel al nuevo DOM sin perder la posición.
function mountFlow() {
  cancelAnimationFrame(FLOW.raf);
  FLOW.raf = 0;
  FLOW.resize?.disconnect();
  FLOW.items.clear();
  FLOW.el = $('#flow');
  if (!FLOW.el) return;
  FLOW.groups = S.visibleGroups;
  // Al ordenar o filtrar se sigue en el mismo álbum; al abrir, en el que está sonando.
  const t = S.status?.track;
  const playing = t && !isRadio(t) ? `${t.albumArtist.toLowerCase()}\u0001${t.album.toLowerCase()}` : null;
  const index = Math.max(0, FLOW.groups.findIndex((g) => g.key === (FLOW.key || playing)));
  if (Math.round(FLOW.target) !== index) FLOW.pos = FLOW.target = index;
  FLOW.infoIndex = -1;
  bindFlow(FLOW.el);
  FLOW.resize = new ResizeObserver(drawFlow);
  FLOW.resize.observe(FLOW.el);
  drawFlow();
  if (FLOW.pos !== FLOW.target) flowTo(FLOW.target);
}

function drawFlow() {
  const { el, groups, items } = FLOW;
  if (!el || !el.isConnected || !el.clientWidth) return;
  const size = Math.round(Math.min(el.clientHeight * 0.7, el.clientWidth * 0.46, 480));
  const gap = size * 0.86, step = size * 0.3;
  FLOW.step = step;
  el.style.setProperty('--size', `${size}px`);
  const center = Math.round(FLOW.pos);
  const from = Math.max(0, center - FLOW_SIDE), to = Math.min(groups.length - 1, center + FLOW_SIDE);
  for (const [i, node] of items) if (i < from || i > to) { node.remove(); items.delete(i); }
  for (let i = from; i <= to; i++) {
    let node = items.get(i);
    if (!node) {
      node = document.createElement('div');
      node.className = 'flow-item';
      node.dataset.act = 'flow-pick';
      node.dataset.i = i;
      const art = artHtml(groups[i].cover).replace('loading="lazy" ', '').replace('<img ', '<img draggable="false" ');
      node.innerHTML = `<div class="disc"><div class="disc-in"><div class="label">${art}</div></div></div>
        <div class="art">${art}</div><div class="mirror">${art}</div>`;
      items.set(i, node);
      el.appendChild(node);
    }
    const d = i - FLOW.pos, a = Math.abs(d), near = Math.min(a, 1), s = Math.sign(d);
    const x = s * (near * gap + Math.max(a - 1, 0) * step);
    node.style.transform = `translate3d(${x}px,0,${-near * size * 0.45}px) rotateY(${-s * near * 58}deg)`;
    node.style.zIndex = 100 - Math.round(a * 4);
    node.style.setProperty('--out', Math.max(0, 1 - a * 2.5));
    node.style.setProperty('--shade', near * 0.35 + Math.min(Math.max(a - 1, 0) * 0.07, 0.5));
    node.classList.toggle('center', i === center);
    node.classList.toggle('spinning', i === center && flowIsPlaying(groups[i]));
  }
  if (FLOW.infoIndex !== center) {
    FLOW.infoIndex = center;
    const g = groups[center];
    FLOW.key = g.key;
    $('#flow-info').innerHTML = `<div class="t1 ellipsis">${esc(g.title)}</div><div class="t2 ellipsis">${FLOW.sub(g)}</div>
      <div class="flow-buttons"><button class="icon-btn" data-act="flow-step" data-d="-1" title="Álbum anterior" ${center ? '' : 'disabled'}>${icon('chevronLeft')}</button>
      <button class="btn small fill" data-act="play-group" data-type="album" data-i="${center}">${icon('play')} Reproducir</button>
      <button class="btn small outline" data-act="open" data-type="album" data-i="${center}">Ver canciones</button>
      <button class="icon-btn" data-act="flow-step" data-d="1" title="Álbum siguiente" ${center < groups.length - 1 ? '' : 'disabled'}>${icon('chevronRight')}</button></div>`;
  }
}

function flowIsPlaying(g) {
  const st = S.status;
  return st?.state === 'playing' && g.tracks.some((t) => t.id === st.track?.id);
}

function flowTo(target) {
  FLOW.target = flowClamp(target, 0, FLOW.groups.length - 1);
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) { FLOW.pos = FLOW.target; drawFlow(); return; }
  if (FLOW.raf) return;
  let last = performance.now();
  const tick = (now) => {
    // Mismo ritmo en pantallas de 60 y de 120 Hz.
    // El primer cuadro puede traer una hora anterior a `last`: nunca se avanza en negativo.
    const k = 1 - Math.exp(-flowClamp(now - last, 0, 50) / 90);
    last = now;
    FLOW.pos += (FLOW.target - FLOW.pos) * k;
    const done = Math.abs(FLOW.target - FLOW.pos) < 0.002;
    if (done) FLOW.pos = FLOW.target;
    drawFlow();
    FLOW.raf = done ? 0 : requestAnimationFrame(tick);
  };
  FLOW.raf = requestAnimationFrame(tick);
}

function bindFlow(el) {
  let drag = null, wheelTimer;
  el.addEventListener('pointerdown', (e) => {
    if (e.button || !e.isPrimary) return;
    FLOW.dragged = false;
    drag = { id: e.pointerId, x: e.clientX, from: FLOW.pos, lastX: e.clientX, lastT: e.timeStamp, v: 0 };
  });
  el.addEventListener('pointermove', (e) => {
    if (!drag || e.pointerId !== drag.id) return;
    const dx = e.clientX - drag.x;
    if (!FLOW.dragged) {
      if (Math.abs(dx) < 6) return;
      FLOW.dragged = true;
      el.setPointerCapture(e.pointerId);
      cancelAnimationFrame(FLOW.raf); FLOW.raf = 0;
    }
    const dt = e.timeStamp - drag.lastT;
    if (dt > 0) { drag.v = 0.6 * ((e.clientX - drag.lastX) / dt) + 0.4 * drag.v; drag.lastX = e.clientX; drag.lastT = e.timeStamp; }
    FLOW.pos = FLOW.target = flowClamp(drag.from - dx / (FLOW.step * 1.6), 0, FLOW.groups.length - 1);
    drawFlow();
  });
  const end = (e) => {
    if (!drag || e.pointerId !== drag.id) return;
    const v = e.timeStamp - drag.lastT > 80 ? 0 : drag.v;
    drag = null;
    if (FLOW.dragged) flowTo(Math.round(FLOW.pos - (v * 160) / (FLOW.step * 1.6)));
  };
  el.addEventListener('pointerup', end);
  el.addEventListener('pointercancel', end);
  // Rueda del mouse (un salto grande por muesca) y trackpad (muchos pasos chicos, en
  // cualquier eje): abajo o derecha avanza, arriba o izquierda retrocede.
  let wheel = null;
  el.addEventListener('wheel', (e) => {
    if (e.ctrlKey) return; // pellizco de zoom
    e.preventDefault();
    const raw = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
    const delta = e.deltaMode ? raw * 33 : raw;
    if (!delta) return;
    if (!wheel) wheel = { from: Math.round(FLOW.target), sum: 0 };
    wheel.sum += delta;
    flowTo(FLOW.target + flowClamp(delta / 100, -1, 1));
    clearTimeout(wheelTimer);
    wheelTimer = setTimeout(() => {
      const { from, sum } = wheel;
      wheel = null;
      if (!el.isConnected) return;
      // Un gesto corto o una muesca suave también pasa un álbum, en vez de volver al mismo.
      const to = Math.round(FLOW.target);
      flowTo(to === from && Math.abs(sum) >= 4 ? from + Math.sign(sum) : to);
    }, 140);
  }, { passive: false });
}

// En el carrusel las flechas mueven los álbumes; en las demás vistas siguen adelantando la pista.
document.addEventListener('keydown', (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || e.target.tagName === 'INPUT') return;
  if (!flowActive() || S.nowPlaying || S.queueOpen || $('#overlay').innerHTML) return;
  const at = Math.round(FLOW.target);
  const to = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: FLOW.groups.length - 1, PageUp: at - 5, PageDown: at + 5 }[e.key];
  if (to !== undefined) flowTo(to);
  else if (e.key === 'Enter' && e.target.tagName !== 'BUTTON') go({ type: 'album', key: FLOW.groups[at].key });
  else return;
  e.preventDefault();
  e.stopImmediatePropagation();
}, true);

const flowActions = {
  'album-view': () => { S.albumView = S.albumView === 'flow' ? 'grid' : 'flow'; saveUi(); render(); },
  'flow-step': (el) => flowTo(Math.round(FLOW.target) + +el.dataset.d),
  'flow-pick': (el) => {
    const i = +el.dataset.i;
    if (i === Math.round(FLOW.pos)) go({ type: 'album', key: FLOW.groups[i].key });
    else flowTo(i);
  },
};
