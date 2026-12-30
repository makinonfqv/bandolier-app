// Bandolier HIFI Player — interfaz (Linux / Windows).
// HTML/JS sin dependencias; el audio y la biblioteca viven en Rust (Tauri).

const TAURI = window.__TAURI__;
const invoke = (cmd, args) => TAURI.core.invoke(cmd, args);
const listen = (ev, cb) => TAURI.event.listen(ev, cb);

const $ = (sel, root = document) => root.querySelector(sel);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const collator = new Intl.Collator('es', { sensitivity: 'base', numeric: true });

const EQ_FREQS = ['31', '62', '125', '250', '500', '1K', '2K', '4K', '8K', '16K'];
const EQ_PRESETS = [
  ['Plano', [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]],
  ['Graves', [5, 4, 3, 1, 0, 0, 0, 0, 0, 0]],
  ['Agudos', [0, 0, 0, 0, 0, 0, 1, 2, 3, 4]],
  ['Vocal', [-2, -1, 0, 1, 3, 3, 2, 1, 0, -1]],
  ['Clásica', [3, 2, 1, 0, 0, 0, 0, 1, 2, 3]],
  ['Rock', [4, 3, 1, -1, -2, -1, 1, 2, 3, 3]],
  ['Electrónica', [5, 4, 1, 0, -1, 1, 0, 1, 3, 4]],
];
const SORTS = [
  ['titleAZ', 'Título (A–Z)'],
  ['titleZA', 'Título (Z–A)'],
  ['artist', 'Artista'],
  ['mostTracks', 'Más pistas'],
  ['yearOldest', 'Año'],
  ['yearNewest', 'Año (más reciente)'],
  ['rateHigh', 'Frecuencia de muestreo'],
];
const RG_LABELS = { off: 'Desactivado', track: 'Por pista', album: 'Por álbum' };
const TABS = [['albums', 'Álbumes'], ['artists', 'Artistas'], ['songs', 'Canciones'], ['folders', 'Carpetas'], ['playlists', 'Listas']];

const S = {
  platform: 'linux',
  lib: { folders: [], tracks: [] },
  byId: new Map(),
  albums: [], artists: [], folders: [],
  albumByKey: new Map(), artistByKey: new Map(), folderByKey: new Map(),
  settings: null,
  status: null,
  devices: [],
  queue: { ids: [], current: null, version: -1 },
  nav: 'library',
  tab: 'albums',
  albumView: 'flow',    // álbumes: 'flow' (carrusel) o 'grid' (cuadrícula)
  route: null,          // {type:'album'|'artist'|'folder', key}
  search: '',
  searchOpen: false,
  sort: 'titleAZ',
  nowPlaying: false,
  queueOpen: false,
  seeking: false,
  scan: null,
  net: {
    section: 'radio',
    radio: { query: '', tag: '', country: '', results: null, loading: false, label: '' },
    favorites: [],
    dlna: { servers: null, loading: false, stack: [], listing: null },
    smb: { server: '', user: '', password: '', domain: '', busy: false, msg: '' },
  },
};

// ------------------------------------------------------------------ formato

function coverUrl(key) {
  if (!key) return null;
  if (/^https?:\/\//.test(key)) return key;
  // `?v=` obliga a recargar la carátula después de editarla (la ruta es la misma).
  const v = S.coverBust ? `?v=${S.coverBust}` : '';
  return S.platform === 'windows' ? `http://cover.localhost/${key}${v}` : `cover://localhost/${key}${v}`;
}
function khz(rate, unit = true) {
  const v = rate / 1000;
  const s = Number.isInteger(v) ? String(v) : v.toFixed(1).replace('.', ',');
  return unit ? `${s} kHz` : s;
}
function shortFormat(t) {
  if (!t) return '';
  if (t.codec === 'DSD') return `DSD${Math.round(t.sampleRate / 44100)}`;
  if (!t.sampleRate) return t.bitrate ? `${t.bitrate} kbps` : '';
  if (t.lossless) return `${t.bitDepth || 16}/${khz(t.sampleRate, false)}`;
  return t.bitrate ? `${t.bitrate} kbps` : khz(t.sampleRate);
}
function fmtLabel(t) { return !t ? '' : t.codec === 'DSD' ? shortFormat(t) : `${t.codec} ${shortFormat(t)}`.trim(); }
// Frecuencia de muestreo como categoría: "44,1 kHz", "96 kHz", "DSD64"...
function rateLabel(t) {
  if (!t || !t.sampleRate) return '';
  return t.codec === 'DSD' ? `DSD${Math.round(t.sampleRate / 44100)}` : khz(t.sampleRate);
}
const isRadio = (t) => !!t && String(t.id).startsWith('radio:');
function fmtTime(sec) {
  sec = Math.max(0, Math.floor(sec || 0));
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
  return h ? `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}` : `${m}:${String(s).padStart(2, '0')}`;
}
function letterOf(s) {
  const c = (s || '').normalize('NFD').replace(/[̀-ͯ]/g, '').trim().charAt(0).toUpperCase();
  return c >= 'A' && c <= 'Z' ? c : '#';
}
function artHtml(key, cls = '') {
  const url = coverUrl(key);
  return url
    ? `<img src="${url}" loading="lazy" decoding="async" class="${cls}" data-fallback="note">`
    : `<div class="ph">${icon('note')}</div>`;
}
function deviceLabel() {
  const st = S.status;
  if (st && st.output) return st.output.deviceName;
  const id = S.settings?.device;
  const d = S.devices.find((x) => x.id === id);
  if (d) return d.name.split(' · ')[0];
  return 'Predeterminado';
}
function signalLine() {
  const st = S.status;
  const dev = deviceLabel().toUpperCase();
  if (!st || !st.track || st.state === 'stopped' || !st.output) return { text: `${dev} • EN ESPERA`, cls: '' };
  const t = st.track, o = st.output;
  let dac = khz(o.rate);
  if (o.bits) dac += ` / ${o.bits} bit`;
  let line = `${fmtLabel(t)} → ${dev} • ${dac}`;
  const sig = st.signal;
  if (t.codec === 'DSD' && !sig.reasons.includes('DSD→PCM')) line += ' • DoP';
  if (sig.state === 'bitperfect') line += ' • BIT-PERFECT';
  else if (sig.reasons.length) line += ' · ' + sig.reasons.join('+');
  return { text: line, cls: sig.state };
}

// ------------------------------------------------------------------ biblioteca

function indexLibrary() {
  S.byId = new Map(S.lib.tracks.map((t) => [t.id, t]));
  const albums = new Map(), artists = new Map(), folders = new Map();
  for (const t of S.lib.tracks) {
    const ak = `${t.albumArtist.toLowerCase()}\u0001${t.album.toLowerCase()}`;
    if (!albums.has(ak)) albums.set(ak, { key: ak, title: t.album, artist: t.albumArtist, year: null, cover: null, tracks: [], rates: new Set(), maxRate: 0 });
    const a = albums.get(ak);
    a.tracks.push(t);
    if (!a.cover && t.cover) a.cover = t.cover;
    if (t.year && (!a.year || t.year < a.year)) a.year = t.year;

    const rk = t.albumArtist.toLowerCase();
    if (!artists.has(rk)) artists.set(rk, { key: rk, title: t.albumArtist, cover: null, tracks: [], albums: new Set(), rates: new Set(), maxRate: 0 });
    const r = artists.get(rk);
    r.tracks.push(t);
    r.albums.add(ak);
    if (!r.cover && t.cover) r.cover = t.cover;

    if (!folders.has(t.folder)) {
      const name = t.folder.split(/[\\/]/).filter(Boolean).pop() || t.folder;
      folders.set(t.folder, { key: t.folder, title: name, cover: null, tracks: [], rates: new Set(), maxRate: 0 });
    }
    const f = folders.get(t.folder);
    f.tracks.push(t);
    const rl = rateLabel(t);
    for (const g of [a, r, f]) { if (rl) g.rates.add(rl); g.maxRate = Math.max(g.maxRate, t.sampleRate || 0); }
    if (!f.cover && t.cover) f.cover = t.cover;
  }
  const trackOrder = (x, y) => (x.discNumber || 1) - (y.discNumber || 1) || (x.trackNumber || 0) - (y.trackNumber || 0) || collator.compare(x.title, y.title);
  for (const a of albums.values()) a.tracks.sort(trackOrder);
  for (const f of folders.values()) f.tracks.sort(trackOrder);
  S.albums = [...albums.values()];
  S.artists = [...artists.values()];
  S.folders = [...folders.values()];
  S.albumByKey = albums; S.artistByKey = artists; S.folderByKey = folders;
}

function sortGroups(list) {
  const by = (f) => (a, b) => f(a, b);
  const title = (a, b) => collator.compare(a.title, b.title);
  const year = (newest) => (a, b) => {
    if (a.year && b.year && a.year !== b.year) return newest ? b.year - a.year : a.year - b.year;
    if (!a.year && b.year) return 1;
    if (a.year && !b.year) return -1;
    return title(a, b);
  };
  switch (S.sort) {
    case 'titleZA': return list.sort((a, b) => -title(a, b));
    case 'artist': return list.sort(by((a, b) => collator.compare(a.artist || '', b.artist || '') || title(a, b)));
    case 'mostTracks': return list.sort((a, b) => b.tracks.length - a.tracks.length || title(a, b));
    case 'yearOldest': return list.sort(year(false));
    case 'yearNewest': return list.sort(year(true));
    case 'rateHigh': return list.sort((a, b) => (b.maxRate || 0) - (a.maxRate || 0) || title(a, b));
    default: return list.sort(title);
  }
}
function sortTracks(list) {
  const title = (a, b) => collator.compare(a.title, b.title);
  switch (S.sort) {
    case 'titleZA': return list.sort((a, b) => -title(a, b));
    case 'artist': return list.sort((a, b) => collator.compare(a.artist, b.artist) || collator.compare(a.album, b.album) || (a.trackNumber || 0) - (b.trackNumber || 0));
    case 'yearOldest': case 'yearNewest': {
      const n = S.sort === 'yearNewest';
      return list.sort((a, b) => (a.year && b.year && a.year !== b.year) ? (n ? b.year - a.year : a.year - b.year) : (!a.year && b.year ? 1 : a.year && !b.year ? -1 : title(a, b)));
    }
    case 'rateHigh': return list.sort((a, b) => (b.sampleRate || 0) - (a.sampleRate || 0) || (b.bitDepth || 0) - (a.bitDepth || 0) || title(a, b));
    default: return list.sort(title);
  }
}
function matches(q, ...fields) {
  if (!q) return true;
  q = q.toLowerCase();
  return fields.some((f) => (f || '').toLowerCase().includes(q));
}

// ------------------------------------------------------------------ vistas

function render() {
  const main = $('#main');
  let html = '';
  if (S.nav === 'library') html = S.route ? (S.route.type === 'playlist' ? renderPlaylist() : renderDetail()) : renderLibrary();
  else if (S.nav === 'sound') html = renderSound();
  else if (S.nav === 'network') html = renderNetwork();
  else html = renderSettings();
  main.innerHTML = html + (S.nowPlaying ? renderNowPlaying() : '') + (S.queueOpen ? renderQueue() : '');
  renderNav();
  renderMini();
  if (S.nav === 'sound') bindEq();
  mountFlow();
  if (S.searchOpen) { const i = $('#search-input'); if (i && document.activeElement !== i) { i.focus(); i.setSelectionRange(i.value.length, i.value.length); } }
}

function renderNav() {
  const items = [['library', 'library', 'BIBLIOTECA'], ['sound', 'sliders', 'SONIDO'], ['network', 'antenna', 'RED'], ['settings', 'gear', 'AJUSTES']];
  $('#nav').innerHTML = items.map(([k, ic, label]) =>
    `<button data-act="nav" data-v="${k}" class="${S.nav === k && !S.nowPlaying ? 'active' : ''} ">${icon(ic)}${label}</button>`).join('');
}

function header() {
  return `<div class="header">
    <div class="wordmark"><img src="logo.png" alt=""><span class="name">bandolier</span><span class="tag">HIFI PLAYER</span></div>
    <div class="actions">
      ${S.searchOpen ? `<div class="search">${icon('search')}<input id="search-input" placeholder="Buscar" value="${esc(S.search)}" spellcheck="false"><button data-act="search-close">${icon('x')}</button></div>`
        : `<button class="icon-btn" data-act="search-open" title="Buscar">${icon('search')}</button>`}
      ${S.tab === 'albums' && S.lib.tracks.length ? `<button class="icon-btn" data-act="album-view" title="${S.albumView === 'flow' ? 'Ver como cuadrícula' : 'Ver como carrusel'}">${icon(S.albumView === 'flow' ? 'grid' : 'flow')}</button>` : ''}
      <button class="icon-btn" data-act="queue" title="Cola">${icon('list')}</button>
      <button class="icon-btn ${S.rateFilter ? 'on' : ''}" data-act="rate-menu" title="Filtrar por frecuencia de muestreo">${icon('wave')}</button>
      <button class="icon-btn" data-act="sort-menu" title="Ordenar">${icon('sort')}</button>
      <button class="icon-btn" data-act="lib-menu" title="Más">${icon('more')}</button>
    </div>
  </div>`;
}

function renderLibrary() {
  const tabs = `<div class="tabs">${TABS.map(([k, l]) => `<button class="tab ${S.tab === k ? 'active' : ''} " data-act="tab" data-v="${k}">${l}</button>`).join('')}</div>`;
  let body;
  if (!S.lib.tracks.length) {
    body = `<div class="empty-lib"><img src="logo.png" alt=""><h2>Tu biblioteca está vacía</h2>
      <div>${S.scan ? 'Leyendo tus carpetas…' : 'Agrega una carpeta con tu música para empezar.'}</div>
      ${S.scan ? '' : `<button class="btn fill small" data-act="add-folder">${icon('plus')} Agregar carpeta</button>`}</div>`;
  } else if (S.tab === 'playlists') {
    body = renderPlaylistsTab();
  } else if (S.tab === 'songs') {
    const list = sortTracks(S.lib.tracks.filter((t) => matches(S.search, t.title, t.artist, t.album) && (!S.rateFilter || rateLabel(t) === S.rateFilter)));
    body = `<div class="grid-wrap"><div class="scroll" id="scroller">${songsTable(list, { art: true })}</div>${azIndex(list.map((t) => t.title))}</div>`;
  } else {
    let groups, cls = '', sub;
    if (S.tab === 'artists') {
      groups = S.artists.filter((a) => matches(S.search, a.title)).sort((a, b) => S.sort === 'titleZA' ? -collator.compare(a.title, b.title) : S.sort === 'mostTracks' ? b.tracks.length - a.tracks.length : collator.compare(a.title, b.title));
      cls = 'round';
      sub = (a) => `${a.albums.size} ${a.albums.size === 1 ? 'álbum' : 'álbumes'}`;
    } else if (S.tab === 'folders') {
      groups = sortGroups(S.folders.filter((f) => matches(S.search, f.title, f.key)));
      sub = (f) => `${f.tracks.length} pistas`;
    } else {
      groups = sortGroups(S.albums.filter((a) => matches(S.search, a.title, a.artist)));
      sub = (a) => esc(a.artist) + (S.sort.startsWith('year') && a.year ? ` · ${a.year}` : '');
    }
    if (S.rateFilter) groups = groups.filter((g) => g.rates.has(S.rateFilter));
    if (S.sort === 'rateHigh' || S.rateFilter) {
      const base = sub;
      const order = (x) => (x.startsWith('DSD') ? 1e7 : 0) + parseFloat(x.replace(',', '.'));
      sub = (g) => `${base(g)} · <span class="tech">${[...g.rates].sort((x, y) => order(y) - order(x)).join(' · ')}</span>`;
    }
    const type = S.tab === 'artists' ? 'artist' : S.tab === 'folders' ? 'folder' : 'album';
    S.visibleGroups = groups;
    const flow = type === 'album' && S.albumView === 'flow';
    body = groups.length
      ? flow ? renderFlow(groups, sub) : `<div class="grid-wrap"><div class="scroll" id="scroller"><div class="grid">${groups.map((g, i) => `
        <div class="cell ${cls}" data-act="open" data-type="${type}" data-i="${i}" data-letter="${letterOf(g.title)}">
          <div class="art">${artHtml(g.cover)}${type === 'folder' ? `<div class="folder-badge">${icon('folderFill')}</div>` : ''}
            ${type !== 'artist' ? `<div class="play-badge" data-act="play-group" data-type="${type}" data-i="${i}">${icon('play')}</div>` : ''}</div>
          <div class="t1 ellipsis">${esc(g.title)}</div><div class="t2 ellipsis">${sub(g)}</div>
        </div>`).join('')}</div></div>${azIndex(groups.map((g) => g.title))}</div>`
      : `<div class="empty-lib"><div>Sin resultados.</div></div>`;
  }
  const filterbar = S.rateFilter ? `<div class="filterbar"><button class="chip on" data-act="rate-clear">${icon('wave')} ${esc(S.rateFilter)} ${icon('x')}</button></div>` : '';
  return `<section class="page">${header()}${tabs}${filterbar}${body}</section>`;
}

function azIndex(titles) {
  const has = new Set(titles.map(letterOf));
  return `<div class="az">${'#ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').map((l) => `<button class="${has.has(l) ? 'has' : ''}" data-act="az" data-v="${l}">${l}</button>`).join('')}</div>`;
}

function songsTable(list, opts = {}) {
  S.visibleTracks = list;
  const cur = S.status?.track?.id;
  return `<table class="tracks"><thead><tr>
      <th class="num">#</th><th>Título</th>${opts.art || opts.artist ? '<th>Artista</th>' : ''}<th class="fmt">Formato</th><th class="dur">Duración</th><th></th></tr></thead><tbody>
    ${list.map((t, i) => `<tr class="row ${t.id === cur ? 'playing' : ''}" data-act="${opts.act || 'play-track'}" data-i="${i}" data-letter="${letterOf(t.title)}">
      <td class="num">${opts.art ? `<div class="mini-art">${artHtml(t.cover)}</div>` : (t.trackNumber || i + 1)}</td>
      <td class="title"><div class="ellipsis">${esc(t.title)}</div></td>
      ${opts.art || opts.artist ? `<td class="sub"><div class="ellipsis">${esc(t.artist)}${opts.art ? ` · ${esc(t.album)}` : ''}</div></td>` : ''}
      <td class="fmt tech" style="color:#bdbdbd">${esc(fmtLabel(t))}</td>
      <td class="dur">${fmtTime(t.duration)}</td>
      <td class="more"><button class="icon-btn" data-act="${opts.menu || 'track-menu'}" data-i="${i}">${icon('more')}</button></td></tr>`).join('')}
    </tbody></table>`;
}

function currentGroup() {
  const r = S.route;
  if (!r) return null;
  return r.type === 'album' ? S.albumByKey.get(r.key) : r.type === 'artist' ? S.artistByKey.get(r.key) : S.folderByKey.get(r.key);
}

function renderDetail() {
  const r = S.route, g = currentGroup();
  if (!g) { S.route = null; return renderLibrary(); }
  const label = r.type === 'album' ? 'Álbum' : r.type === 'artist' ? 'Artista' : 'Carpeta';
  const total = g.tracks.reduce((s, t) => s + t.duration, 0);
  const formats = [...new Set(g.tracks.map(fmtLabel))];
  const techLine = formats.length === 1 ? formats[0] : formats.length ? `${[...new Set(g.tracks.map((t) => t.codec))].join(' · ')}` : '';
  let headInfo;
  if (r.type === 'album') {
    headInfo = `<h1>${esc(g.title)}</h1><div class="artist" data-act="goto-artist" data-v="${esc(g.artist.toLowerCase())}">${esc(g.artist)}</div>
      <div class="meta">${[g.year, `${g.tracks.length} pistas`, fmtTime(total)].filter(Boolean).join(' • ')}</div><div class="tech">${esc(techLine)}</div>`;
  } else if (r.type === 'artist') {
    headInfo = `<h1>${esc(g.title)}</h1><div class="meta">${g.albums.size} ${g.albums.size === 1 ? 'álbum' : 'álbumes'} • ${g.tracks.length} pistas • ${fmtTime(total)}</div>`;
  } else {
    headInfo = `<h1>${esc(g.title)}</h1><div class="meta ellipsis" style="font-size:15px">${esc(g.key)}</div><div class="meta">${g.tracks.length} pistas • ${fmtTime(total)}</div><div class="tech">${esc(techLine)}</div>`;
  }
  let body;
  if (r.type === 'artist') {
    const albums = sortGroups([...g.albums].map((k) => S.albumByKey.get(k)).filter(Boolean));
    S.visibleGroups = albums;
    body = `<div class="grid">${albums.map((a, i) => `<div class="cell" data-act="open" data-type="album" data-i="${i}">
      <div class="art">${artHtml(a.cover)}<div class="play-badge" data-act="play-group" data-type="album" data-i="${i}">${icon('play')}</div></div>
      <div class="t1 ellipsis">${esc(a.title)}</div><div class="t2 ellipsis">${a.year || ''}</div></div>`).join('')}</div>`;
  } else {
    body = songsTable(g.tracks, { artist: r.type === 'folder' });
  }
  return `<section class="page"><div class="scroll">
    <h2 class="page-title"><button class="back icon-btn" data-act="back">${icon('chevronLeft')}</button>${label}
      <span style="flex:1"></span><button class="icon-btn" data-act="group-menu">${icon('more')}</button></h2>
    <div class="detail-head"><div class="cover ${r.type === 'artist' ? 'round' : ''}">${artHtml(g.cover)}</div>
      <div class="info">${headInfo}
        <div class="buttons"><button class="btn fill" data-act="play-all">${icon('play')} Reproducir todo</button>
        <button class="btn outline" data-act="shuffle-all">${icon('shuffle')} Aleatorio</button></div></div></div>
    <div class="detail-body">${body}</div></div></section>`;
}

function renderMini() {
  const st = S.status, t = st?.track;
  const playing = st?.state === 'playing';
  const sig = signalLine();
  $('#mini').innerHTML = S.nowPlaying ? '' : `<div class="mini">
    <div class="art" data-act="open-np">${artHtml(t?.cover)}</div>
    <div class="text" data-act="open-np">
      <div class="t1 ellipsis">${t ? esc(t.title) : 'Nada en reproducción'}</div>
      <div class="t2 ellipsis">${t ? (isRadio(t) ? esc(st.streamTitle || t.artist) : `${esc(t.artist)} — ${esc(t.album)}`) : 'Elige un álbum para empezar'}</div>
      ${t ? `<div class="tech sig ellipsis" style="color:${sig.cls === 'bitperfect' ? 'var(--accent)' : sig.cls === 'processed' || sig.cls === 'resampled' ? 'var(--warning)' : 'var(--text-2)'}">${esc(sig.text)}</div>` : ''}
    </div>
    <div class="controls">
      <button data-act="prev" title="Anterior">${icon('prev')}</button>
      <button data-act="toggle" title="Reproducir/Pausa" id="mini-play">${icon(playing ? 'pause' : 'play')}</button>
      <button data-act="next" title="Siguiente">${icon('next')}</button>
      <button class="q" data-act="queue" title="Cola">${icon('list')}</button>
    </div></div>`;
}

function renderNowPlaying() {
  const st = S.status, t = st?.track;
  const playing = st?.state === 'playing';
  const dur = st?.duration || 0, pos = st?.position || 0;
  const sig = signalLine();
  const rep = st?.repeat || 'off';
  return `<section class="np">
    <div class="header">
      <div class="wordmark"><button class="icon-btn" data-act="close-np" style="font-size:24px">${icon('chevronDown')}</button><span class="name">bandolier</span><span class="tag">HIFI PLAYER</span></div>
      <div class="actions"><button class="icon-btn" data-act="volume-pop" title="Volumen">${icon('speaker')}</button>
        <button class="icon-btn" data-act="queue" title="Cola">${icon('list')}</button></div>
    </div>
    ${S.volumeOpen ? volumePop() : ''}
    <div class="np-body">
      <div class="np-art">${artHtml(t?.cover)}</div>
      <div class="np-info">
        <div class="title ellipsis" id="np-title">${t ? esc(t.title) : 'Nada en reproducción'}</div>
        <div class="sub ellipsis">${t ? (isRadio(t) ? esc(st.streamTitle || t.artist) : `${esc(t.artist)} — ${esc(t.album)}`) : 'Elige un álbum para empezar'}</div>
        ${t ? `<div class="tech fmt">${esc(fmtLabel(t))}</div>` : ''}
        ${t && S.byId.has(t.id) ? `<div class="np-links"><button class="chip" data-act="np-album">${icon('album')} Ver álbum</button><button class="chip" data-act="np-artist">${icon('person')} Ver artista</button></div>` : ''}
        <input type="range" class="seek" id="seek" min="0" max="${Math.max(dur, 0.001)}" step="0.1" value="${pos}" style="--p:${dur ? (pos / dur) * 100 : 0}%">
        <div class="times" style="width:100%"><span id="np-pos">${fmtTime(pos)}</span><span id="np-dur">${fmtTime(dur)}</span></div>
        <div class="np-controls">
          <button class="side ${st?.shuffle ? 'on' : ''}" data-act="shuffle" title="Aleatorio">${icon('shuffle')}</button>
          <button data-act="prev">${icon('prev')}</button>
          <button class="playbig" data-act="toggle" id="np-play">${icon(playing ? 'pause' : 'play')}</button>
          <button data-act="next">${icon('next')}</button>
          <button class="side ${rep !== 'off' ? 'on' : ''}" data-act="repeat" title="Repetir">${icon(rep === 'one' ? 'repeatOne' : 'repeat')}</button>
        </div>
        <div class="signal ${sig.cls}" id="np-signal">${esc(sig.text)}</div>
      </div>
    </div></section>`;
}

function volumePop() {
  const s = S.settings;
  const v = Math.round((s.bitPerfect ? 1 : s.volume) * 100);
  return `<div class="volume-pop"><div style="display:flex;justify-content:space-between;margin-bottom:8px"><span>Volumen</span><span class="muted" id="vol-val">${v} %</span></div>
    <input type="range" class="white" id="vol" min="0" max="100" value="${v}" ${s.bitPerfect ? 'disabled' : ''} style="--p:${v}%">
    <div class="muted" style="font-size:13px;margin-top:8px">${s.bitPerfect ? 'Fijo en 100 % en modo bit-perfect.' : 'Por debajo de 100 % la señal se procesa digitalmente.'}</div></div>`;
}

function renderQueue() {
  const q = S.queue;
  return `<aside class="queue"><div class="qhead"><h2>Cola</h2><div style="display:flex;gap:6px">
      <button class="btn small outline" data-act="queue-clear">Vaciar</button><button class="icon-btn" data-act="queue">${icon('x')}</button></div></div>
    <div class="scroll" id="queue-list">${q.ids.length ? q.ids.map((id, i) => {
      const t = S.byId.get(id);
      if (!t) return '';
      return `<div class="qrow ${i === q.current ? 'cur' : ''}" data-act="queue-jump" data-i="${i}">
        <div class="qa">${artHtml(t.cover)}</div><div class="tx"><div class="t1 ellipsis">${esc(t.title)}</div><div class="t2 ellipsis">${esc(t.artist)}</div></div>
        <span class="tech" style="color:#888">${fmtTime(t.duration)}</span><button class="x icon-btn" data-act="queue-remove" data-i="${i}">${icon('x')}</button></div>`;
    }).join('') : '<div class="empty">La cola está vacía.</div>'}</div></aside>`;
}

function row({ ico, title, sub, right = '', act = '', cls = '' }) {
  return `<div class="card-row ${act ? 'click' : ''} ${cls}" ${act}><div class="ico">${icon(ico)}</div>
    <div class="body"><div class="rt">${title}</div>${sub ? `<div class="rs">${sub}</div>` : ''}</div>${right}</div>`;
}
function toggle(on, act, locked = false) {
  return `<button class="toggle ${on ? 'on' : ''} ${locked ? 'locked' : ''}" data-act="${act}" ${locked ? 'disabled' : ''}></button>`;
}
function chevronVal(v) { return `<div class="val">${v}${icon('chevronRight')}</div>`; }

function outputSubtitle() {
  const o = S.status?.output;
  const excl = S.platform === 'windows' ? 'WASAPI exclusivo' : S.platform === 'linux' ? 'ALSA directo (hw)' : 'Core Audio';
  if (o) return `Actual: ${khz(o.rate)}${o.bits ? ` / ${o.bits} bit` : ''} · ${o.exclusive ? excl : 'compartido'}`;
  return 'Se abre al reproducir';
}

function renderSound() {
  const s = S.settings, sig = signalLine();
  const bp = s.bitPerfect;
  return `<section class="page"><div class="scroll"><h2 class="page-title">Sonido</h2><div class="cols">
    <div>
      <div class="section-label">Ruta de señal</div>
      <div class="card">
        ${row({ ico: 'route', title: 'Ahora', sub: `<span class="tech sigline" id="sound-signal" style="color:${sig.cls === 'bitperfect' ? 'var(--accent)' : sig.cls === 'processed' || sig.cls === 'resampled' ? 'var(--warning)' : '#ddd'}">${esc(sig.text)}</span>` })}
        ${row({ ico: 'device', title: 'Salida', right: chevronVal(esc(deviceLabel())), act: 'data-act="pick-device"' })}
        ${row({ ico: 'seal', title: 'Modo bit-perfect', sub: 'Desactiva EQ, ReplayGain y volumen digital, y abre el DAC en exclusiva a la frecuencia y profundidad de cada pista.', right: toggle(bp, 'set-bitperfect') })}
      </div>
      <div class="section-label">Volumen</div>
      <div class="card">
        ${row({ ico: 'speaker', title: 'Volumen', sub: bp ? 'Fijo en 100 % en modo bit-perfect.' : 'Por debajo de 100 % la señal se procesa digitalmente.',
          right: `<div style="display:flex;align-items:center;gap:16px;width:320px"><input type="range" class="white" id="vol2" min="0" max="100" value="${Math.round((bp ? 1 : s.volume) * 100)}" ${bp ? 'disabled' : ''} style="--p:${Math.round((bp ? 1 : s.volume) * 100)}%"><span class="muted" id="vol2-val" style="width:60px;text-align:right;white-space:nowrap">${Math.round((bp ? 1 : s.volume) * 100)} %</span></div>` })}
        ${row({ ico: 'gauge', title: 'ReplayGain', sub: 'Normaliza el volumen con las etiquetas de cada archivo.', right: chevronVal(bp ? 'Desactivado (bit-perfect)' : RG_LABELS[s.replayGain]), act: bp ? '' : 'data-act="pick-rg"' })}
      </div>
    </div>
    <div>
      <div class="section-label">Ecualizador</div>
      <div class="card">
        ${row({ ico: 'sliders', title: 'Ecualizador', sub: bp ? 'No disponible en modo bit-perfect.' : '10 bandas. Con el ecualizador activo la señal deja de ser bit-perfect.', right: toggle(s.eqEnabled && !bp, 'set-eq', bp) })}
        ${row({ ico: 'list', title: 'Preajustes', right: chevronVal(esc(s.eqPreset || 'Personalizado')), act: 'data-act="pick-preset"' })}
        <div class="eq ${s.eqEnabled && !bp ? '' : 'off'}" id="eq">
          ${eqBand('pre', s.preamp, 'PRE')}
          ${s.eqGains.map((g, i) => eqBand(i, g, EQ_FREQS[i])).join('')}
        </div>
        ${row({ ico: 'undo', title: 'Restablecer', sub: 'Pone todas las bandas y el preamplificador en 0 dB.', act: 'data-act="eq-reset"' })}
      </div>
    </div></div></div></section>`;
}

function eqBand(id, val, label) {
  return `<div class="band ${id === 'pre' ? 'pre' : ''}"><div class="db" id="db-${id}">${val >= 0 ? '+' : ''}${Math.round(val)}</div>
    <div class="vtrack" data-band="${id}"><div class="fillbar"></div><div class="knob"></div></div><div class="hz">${label}</div></div>`;
}

function bindEq() {
  const H = 300, KN = 24;
  const place = (el, v) => {
    const y = (1 - (v + 12) / 24) * (H - KN);
    el.querySelector('.knob').style.top = `${y}px`;
    const fill = el.querySelector('.fillbar');
    const mid = (H - KN) / 2 + KN / 2, cy = y + KN / 2;
    fill.style.top = `${Math.min(mid, cy)}px`;
    fill.style.height = `${Math.abs(mid - cy)}px`;
  };
  document.querySelectorAll('.vtrack').forEach((el) => {
    const id = el.dataset.band;
    const get = () => (id === 'pre' ? S.settings.preamp : S.settings.eqGains[+id]);
    place(el, get());
    el.addEventListener('pointerdown', (e) => {
      if (S.settings.bitPerfect) return;
      el.setPointerCapture(e.pointerId);
      const move = (ev) => {
        const r = el.getBoundingClientRect();
        let v = 12 - ((ev.clientY - r.top - KN / 2) / (H - KN)) * 24;
        v = Math.round(Math.max(-12, Math.min(12, v)));
        if (id === 'pre') S.settings.preamp = v; else S.settings.eqGains[+id] = v;
        place(el, v);
        $(`#db-${id}`).textContent = `${v >= 0 ? '+' : ''}${v}`;
        S.settings.eqPreset = 'Personalizado';
        saveEqSoon();
      };
      move(e);
      el.onpointermove = move;
      el.onpointerup = () => { el.onpointermove = null; render(); };
    });
  });
}
let eqTimer = null;
function saveEqSoon() {
  clearTimeout(eqTimer);
  eqTimer = setTimeout(() => {
    const s = S.settings;
    const patch = { eqGains: s.eqGains, preamp: s.preamp, eqPreset: s.eqPreset };
    if (!s.eqEnabled) patch.eqEnabled = true;
    updateSettings(patch, false);
  }, 120);
}

const NET_SECTIONS = [['radio', 'Radios'], ['dlna', 'DLNA / UPnP'], ['smb', 'Carpetas compartidas']];
const RADIO_CHIPS = [
  ['Populares', {}], ['Chile', { country: 'CL' }], ['Jazz', { tag: 'jazz' }], ['Clásica', { tag: 'classical' }],
  ['Rock', { tag: 'rock' }], ['Pop', { tag: 'pop' }], ['Electrónica', { tag: 'electronic' }], ['Lounge', { tag: 'lounge' }],
  ['Noticias', { tag: 'news' }], ['FLAC', { tag: 'flac' }],
];

function renderNetwork() {
  const n = S.net;
  const tabs = `<div class="tabs">${NET_SECTIONS.map(([k, l]) => `<button class="tab ${n.section === k ? 'active' : ''}" data-act="net-section" data-v="${k}">${l}</button>`).join('')}</div>`;
  const body = n.section === 'radio' ? renderRadio() : n.section === 'dlna' ? renderDlna() : renderSmb();
  return `<section class="page"><h2 class="page-title">Red</h2>${tabs}<div class="scroll net">${body}</div></section>`;
}

function stationRows(list, kind) {
  const favs = new Set(S.net.favorites.map((f) => f.url));
  const cur = S.status?.track;
  return list.map((st, i) => `<div class="card-row click ${cur && cur.path === st.url ? 'playing' : ''}" data-act="radio-play" data-k="${kind}" data-i="${i}">
      <div class="st-logo">${st.favicon ? `<img src="${esc(st.favicon)}" loading="lazy" referrerpolicy="no-referrer" data-fallback="radio">` : icon('radio')}</div>
      <div class="body"><div class="rt ellipsis">${esc(st.name)}</div><div class="rs ellipsis">${esc([st.country, st.tags.split(',').slice(0, 3).join(', ')].filter(Boolean).join(' · '))}</div></div>
      <div class="val"><span class="tech">${esc([st.codec, st.bitrate ? `${st.bitrate} kbps` : ''].filter(Boolean).join(' '))}</span>
      <button class="icon-btn fav ${favs.has(st.url) ? 'on' : ''}" data-act="radio-fav" data-k="${kind}" data-i="${i}" title="Favorita">${icon(favs.has(st.url) ? 'starFill' : 'star')}</button></div></div>`).join('');
}

function renderRadio() {
  const r = S.net.radio;
  const chips = RADIO_CHIPS.map(([l], i) => `<button class="chip ${r.label === l ? 'on' : ''}" data-act="radio-chip" data-i="${i}">${l}</button>`).join('');
  const favs = S.net.favorites.length
    ? `<div class="section-label">Favoritas</div><div class="card">${stationRows(S.net.favorites, 'fav')}</div>` : '';
  let results = '';
  if (r.loading) results = '<div class="net-empty">Buscando emisoras…</div>';
  else if (r.results && !r.results.length) results = '<div class="net-empty">No se encontraron emisoras.</div>';
  else if (r.results) results = `<div class="section-label">${esc(r.label || 'Resultados')}</div><div class="card">${stationRows(r.results, 'res')}</div>`;
  return `<div class="net-wrap">
    <div class="net-search">${icon('search')}<input id="radio-q" placeholder="Buscar emisora por nombre" value="${esc(r.query)}" spellcheck="false"></div>
    <div class="chips">${chips}</div>
    ${favs}${results}
    <div class="net-note">Directorio comunitario <span class="tech">radio-browser.info</span>. Las radios pasan por el mismo camino de audio: se ve en la ruta de señal si el DAC recibe la frecuencia original.</div></div>`;
}

function renderDlna() {
  const d = S.net.dlna;
  if (d.stack.length) {
    const top = d.stack[d.stack.length - 1];
    const crumbs = d.stack.map((c) => esc(c.title)).join(' › ');
    let body = '<div class="net-empty">Cargando…</div>';
    if (d.listing && !d.loading) {
      const conts = d.listing.containers.map((c, i) => row({ ico: 'folder', title: esc(c.title), sub: c.count != null ? `${c.count} elementos` : '', right: `<div class="val">${icon('chevronRight')}</div>`, act: `data-act="dlna-open" data-i="${i}"` })).join('');
      const tracks = d.listing.tracks;
      body = (conts ? `<div class="card">${conts}</div>` : '')
        + (tracks.length ? `<div class="buttons" style="margin:0 0 18px"><button class="btn small fill" data-act="dlna-play-all">${icon('play')} Reproducir todo</button></div>${songsTable(tracks, { artist: true, act: 'dlna-play', menu: 'dlna-menu' })}` : '')
        + (!conts && !tracks.length ? '<div class="net-empty">Carpeta vacía.</div>' : '');
    }
    return `<div class="net-wrap"><h3 class="crumbs"><button class="back icon-btn" data-act="dlna-back">${icon('chevronLeft')}</button><span class="ellipsis">${crumbs}</span></h3>${body}</div>`;
  }
  let list;
  if (d.loading) list = '<div class="net-empty">Buscando servidores en la red local…</div>';
  else if (!d.servers) list = '';
  else if (!d.servers.length) list = '<div class="net-empty">No se encontraron servidores. Revisa que el servidor (MinimServer, Plex, Jellyfin, NAS…) esté encendido y en la misma red, y que el cortafuegos permita UDP 1900.</div>';
  else list = `<div class="card">${d.servers.map((sv, i) => row({ ico: 'server', title: esc(sv.name), sub: esc(sv.location.replace(/^https?:\/\//, '').split('/')[0]), right: `<div class="val">${icon('chevronRight')}</div>`, act: `data-act="dlna-server" data-i="${i}"` })).join('')}</div>`;
  return `<div class="net-wrap"><div class="buttons" style="margin-bottom:22px"><button class="btn small fill" data-act="dlna-discover">${icon('refresh')} Buscar servidores</button></div>${list}
    <div class="net-note">Los archivos se reproducen tal como los entrega el servidor; si transcodifica, la ruta de señal lo mostrará con su formato real.</div></div>`;
}

function renderSmb() {
  const m = S.net.smb;
  const win = S.platform === 'windows';
  const netFolders = S.lib.folders.filter((f) => f.startsWith('\\\\') || f.includes('/gvfs/smb-share:'));
  const field = (id, label, ph, type = 'text') => `<label class="field"><span>${label}</span><input id="${id}" type="${type}" placeholder="${ph}" value="${esc(m[id.replace('smb-', '')])}" spellcheck="false" autocomplete="off"></label>`;
  return `<div class="net-wrap"><div class="card form">
      ${field('smb-server', 'Dirección', win ? '\\\\NAS\\Musica  o  smb://nas.local/Musica' : 'smb://nas.local/Musica')}
      ${field('smb-user', 'Usuario', 'vacío = invitado')}
      ${field('smb-password', 'Contraseña', '', 'password')}
      ${field('smb-domain', 'Dominio', 'WORKGROUP (opcional)')}
      <div class="buttons"><button class="btn small fill" data-act="smb-connect" ${m.busy ? 'disabled' : ''}>${icon('plus')} ${m.busy ? 'Conectando…' : 'Conectar y agregar a la biblioteca'}</button></div>
      ${m.msg ? `<div class="net-msg">${esc(m.msg)}</div>` : ''}</div>
    ${netFolders.length ? `<div class="section-label">En la biblioteca</div><div class="card">${netFolders.map((f) => row({ ico: 'server', title: esc(f.split(/[\\/]/).filter(Boolean).pop()), sub: esc(f) })).join('')}</div>` : ''}
    <div class="net-note">${win ? 'Windows recuerda la conexión; la contraseña no se guarda en Bandolier.' : 'Se conecta con GVFS, igual que el gestor de archivos (la contraseña no se guarda en Bandolier). También puedes montar la carpeta desde Archivos y agregarla como carpeta normal.'}
      La música compartida se indexa como el resto de la biblioteca.</div></div>`;
}

async function radioSearch(params, label) {
  const r = S.net.radio;
  Object.assign(r, { query: params.query || '', tag: params.tag || '', country: params.country || '', loading: true, label });
  render();
  try { r.results = await invoke('radio_search', { query: r.query, tag: r.tag, country: r.country }); }
  catch (e) { r.results = []; toast(`No se pudo buscar: ${esc(e)}`, 4000); }
  r.loading = false;
  if (S.nav === 'network') render();
}

function stationList(kind) { return kind === 'fav' ? S.net.favorites : S.net.radio.results || []; }

async function dlnaBrowse(entry) {
  const d = S.net.dlna;
  d.stack.push(entry); d.loading = true; d.listing = null; render();
  try { d.listing = await invoke('upnp_browse', { controlUrl: entry.server.controlUrl, id: entry.id }); }
  catch (e) { d.stack.pop(); toast(`El servidor no respondió: ${esc(e)}`, 4000); }
  d.loading = false; render();
}

function renderSettings() {
  const s = S.settings, bp = s.bitPerfect;
  const exclName = S.platform === 'windows' ? 'WASAPI exclusivo: el DAC queda solo para Bandolier; los demás sonidos van por otra salida.'
    : S.platform === 'linux' ? 'ALSA directo (hw:): sin PulseAudio/PipeWire de por medio. Elige tu DAC en «Dispositivo de salida».'
    : 'El DAC queda solo para Bandolier.';
  const folders = S.lib.folders.length;
  return `<section class="page"><div class="scroll"><h2 class="page-title">Ajustes</h2><div class="cols">
    <div>
      <div class="section-label">Salida</div>
      <div class="card">
        ${row({ ico: 'device', title: 'Dispositivo de salida', sub: outputSubtitle(), right: chevronVal(esc(deviceLabel())), act: 'data-act="pick-device"' })}
        ${row({ ico: 'seal', title: 'Modo bit-perfect', sub: 'Desactiva EQ, ReplayGain y volumen digital, y ajusta el DAC a la frecuencia y profundidad de cada pista.', right: toggle(bp, 'set-bitperfect') })}
        ${row({ ico: 'wave', title: 'Salida directa', sub: 'Reproduce a la frecuencia de cada pista cuando el DAC la soporta.', right: toggle(s.directOutput || bp, 'set-direct', bp) })}
        ${row({ ico: 'lock', title: 'Modo exclusivo', sub: exclName, right: toggle(s.exclusive || bp, 'set-exclusive', bp) })}
        ${row({ ico: 'gauge', title: 'ReplayGain', sub: 'Normaliza el volumen con las etiquetas de cada archivo.', right: chevronVal(bp ? 'Desactivado' : RG_LABELS[s.replayGain]), act: bp ? '' : 'data-act="pick-rg"' })}
        ${row({ ico: 'wave', title: 'DSD nativo (DoP)', sub: 'Envía DSF/DFF sin convertir a DACs compatibles. Requiere modo exclusivo, sin EQ y volumen al 100 %; si no, se convierte a PCM de alta resolución.', right: toggle(s.dsdDop, 'set-dsd') })}
      </div>
      ${renderPlaybackSettings()}
    </div>
    <div>
      <div class="section-label">Biblioteca</div>
      <div class="card">
        ${row({ ico: 'folder', title: 'Carpetas de música', sub: `${folders} ${folders === 1 ? 'carpeta' : 'carpetas'} · ${S.lib.tracks.length} pistas`, right: `<div class="val">${icon('chevronRight')}</div>`, act: 'data-act="folders-sheet"' })}
        ${row({ ico: 'refresh', title: 'Reescanear', sub: S.scan ? `Leyendo… ${S.scan.done} de ${S.scan.total}` : 'Vuelve a leer las carpetas para encontrar cambios.', act: 'data-act="rescan"' })}
      </div>
      <div class="section-label">Acerca de</div>
      <div class="card">
        ${renderAboutRows()}
      </div>
    </div></div></div></section>`;
}

// ------------------------------------------------------------------ menús y hojas

function closeOverlay() { $('#overlay').innerHTML = ''; }

function showMenu(anchor, items) {
  const r = anchor.getBoundingClientRect();
  $('#overlay').innerHTML = `<div class="sheet-back" style="background:transparent" data-act="overlay-close"></div>
    <div class="menu" style="top:${Math.min(r.bottom + 6, innerHeight - 40 * items.length - 20)}px;left:${Math.max(10, Math.min(r.right - 240, innerWidth - 250))}px">
    ${items.map((it, i) => it === '-' ? '<div class="sep"></div>' : `<button data-menu="${i}" class="${it.sel ? 'sel' : ''}">${it.icon ? icon(it.icon) : ''}${esc(it.label)}</button>`).join('')}</div>`;
  $('#overlay').querySelectorAll('[data-menu]').forEach((b) => b.addEventListener('click', (e) => {
    e.stopPropagation();
    const it = items[+b.dataset.menu];
    closeOverlay();
    it.run();
  }));
}

function showSheet(title, options, footer = '') {
  $('#overlay').innerHTML = `<div class="sheet-back" data-act="overlay-close"><div class="sheet">
    <h3>${esc(title)}</h3><div class="opts">${options.map((o, i) => `<div class="opt" data-opt="${i}">${o.icon ? icon(o.icon) : ''}<div style="min-width:0"><div class="ellipsis">${esc(o.label)}</div>${o.sub ? `<div class="sub">${esc(o.sub)}</div>` : ''}</div>
      ${o.sel ? `<span class="chk">${icon('seal')}</span>` : ''}${o.remove ? `<button class="icon-btn" data-remove="${i}" style="margin-left:auto">${icon('trash')}</button>` : ''}</div>`).join('')}</div>${footer}</div></div>`;
  $('#overlay').querySelectorAll('[data-opt]').forEach((el) => el.addEventListener('click', (e) => {
    const o = options[+el.dataset.opt];
    if (e.target.closest('[data-remove]')) { o.remove(); return; }
    if (o.run) { closeOverlay(); o.run(); }
  }));
}

async function pickDevice() {
  S.devices = await invoke('list_devices');
  const cur = S.settings.device || 'default';
  showSheet('Dispositivo de salida', S.devices.map((d) => ({
    label: d.name.split(' · ')[0], sub: d.name.includes(' · ') ? d.name.split(' · ').slice(1).join(' · ') : (d.exclusiveCapable && S.platform === 'linux' ? d.id : ''),
    icon: 'device', sel: d.id === cur, run: () => updateSettings({ device: d.id === 'default' ? null : d.id }),
  })));
}
function pickRg() {
  showSheet('ReplayGain', Object.entries(RG_LABELS).map(([k, l]) => ({ label: l, sel: S.settings.replayGain === k, run: () => updateSettings({ replayGain: k }) })));
}
function pickPreset() {
  showSheet('Preajustes', EQ_PRESETS.map(([name, gains]) => ({
    label: name, sel: S.settings.eqPreset === name,
    run: () => updateSettings({ eqPreset: name, eqGains: gains, eqEnabled: name !== 'Plano' || S.settings.eqEnabled }),
  })));
}
function foldersSheet() {
  showSheet('Carpetas de música', S.lib.folders.map((f) => ({
    label: f.split(/[\\/]/).filter(Boolean).pop() || f, sub: f, icon: 'folder',
    remove: async () => { await invoke('remove_folder', { path: f }); S.lib.folders = S.lib.folders.filter((x) => x !== f); foldersSheet(); },
  })), `<div class="foot"><button class="btn small outline" data-act="overlay-close">Listo</button><button class="btn small fill" data-act="add-folder">${icon('plus')} Agregar carpeta</button></div>`);
}

function trackMenu(anchor, list, i) {
  const t = list[i];
  showMenu(anchor, [
    { label: 'Reproducir', icon: 'play', run: () => invoke('play', { ids: list.map((x) => x.id), index: i }) },
    { label: 'Reproducir a continuación', icon: 'playNext', run: () => invoke('enqueue', { ids: [t.id], next: true }) },
    { label: 'Agregar a la cola', icon: 'queueAdd', run: () => invoke('enqueue', { ids: [t.id], next: false }) },
    '-',
    { label: 'Agregar a una lista', icon: 'playlist', run: () => setTimeout(() => addToPlaylistMenu(anchor, [t.id])) },
    { label: 'Editar etiquetas…', icon: 'edit', run: () => openTagEditor([t]) },
    '-',
    { label: 'Ir al álbum', icon: 'album', run: () => go({ type: 'album', key: `${t.albumArtist.toLowerCase()}\u0001${t.album.toLowerCase()}` }) },
    { label: 'Ir al artista', icon: 'person', run: () => go({ type: 'artist', key: t.albumArtist.toLowerCase() }) },
    { label: 'Ir a la carpeta', icon: 'folder', run: () => go({ type: 'folder', key: t.folder }) },
  ]);
}

function go(route) {
  S.nav = 'library'; S.route = route; S.nowPlaying = false; render();
  $('.scroll')?.scrollTo(0, 0);
}

// Imagen que no carga (carátula o logo de radio): se reemplaza por un ícono.
// Va aquí y no en atributos onerror porque la política de contenido (CSP) no permite código en línea.
document.addEventListener('error', (e) => {
  const img = e.target;
  if (img.tagName !== 'IMG' || !img.dataset.fallback) return;
  const kind = img.dataset.fallback;
  const el = document.createElement(kind === 'note' ? 'div' : 'span');
  if (kind === 'note') el.className = 'ph';
  el.innerHTML = icon(kind);
  img.replaceWith(el);
}, true);

// ------------------------------------------------------------------ acciones

async function updateSettings(patch, rerender = true) {
  S.settings = await invoke('update_settings', { patch });
  if (rerender) render();
}

function groupFromEl(el) {
  const list = S.visibleGroups || [];
  return list[+el.dataset.i];
}

const actions = {
  nav: (el) => {
    if (el.dataset.v === 'network' && S.net.section === 'radio' && !S.net.radio.results && !S.net.radio.loading) setTimeout(() => radioSearch({}, 'Populares'));
    S.nav = el.dataset.v; S.nowPlaying = false; S.volumeOpen = false; if (S.nav === 'library' && S.lastNav === 'library') S.route = null; S.lastNav = S.nav; render(); },
  tab: (el) => { S.tab = el.dataset.v; S.route = null; saveUi(); render(); },
  'search-open': () => { S.searchOpen = true; render(); },
  'search-close': () => { S.searchOpen = false; S.search = ''; render(); },
  'sort-menu': (el) => showMenu(el, SORTS.map(([k, l]) => ({ label: l, sel: S.sort === k, run: () => { S.sort = k; saveUi(); render(); } }))),
  'lib-menu': (el) => showMenu(el, [
    { label: 'Agregar carpeta…', icon: 'plus', run: addFolder },
    { label: 'Carpetas de música', icon: 'folder', run: foldersSheet },
    { label: 'Reescanear', icon: 'refresh', run: rescan },
  ]),
  'add-folder': () => { closeOverlay(); addFolder(); },
  'folders-sheet': foldersSheet,
  rescan,
  open: (el) => { const g = groupFromEl(el); if (g) go({ type: el.dataset.type, key: g.key }); },
  'play-group': (el) => { const g = groupFromEl(el); if (g) invoke('play', { ids: g.tracks.map((t) => t.id), index: 0 }); },
  'play-track': (el) => { const list = S.visibleTracks || []; invoke('play', { ids: list.map((t) => t.id), index: +el.dataset.i }); },
  'track-menu': (el) => trackMenu(el, S.visibleTracks || [], +el.dataset.i),
  'group-menu': (el) => {
    const g = currentGroup(); if (!g) return;
    const ids = g.tracks.map((t) => t.id);
    showMenu(el, [
      { label: 'Reproducir a continuación', icon: 'playNext', run: () => invoke('enqueue', { ids, next: true }) },
      { label: 'Agregar a la cola', icon: 'queueAdd', run: () => invoke('enqueue', { ids, next: false }) },
      { label: 'Agregar a una lista', icon: 'playlist', run: () => setTimeout(() => addToPlaylistMenu(el, ids)) },
      '-',
      { label: 'Editar etiquetas…', icon: 'edit', run: () => openTagEditor(g.tracks) },
    ]);
  },
  back: () => { S.route = S.prevRoute || null; S.prevRoute = null; render(); },
  'goto-artist': (el) => { S.prevRoute = S.route; S.route = { type: 'artist', key: el.dataset.v }; render(); },
  'play-all': () => { const g = currentGroup(); if (g) invoke('play', { ids: g.tracks.map((t) => t.id), index: 0 }); },
  'shuffle-all': () => { const g = currentGroup(); if (g) invoke('play_shuffled', { ids: g.tracks.map((t) => t.id) }); },
  ...flowActions,
  az: (el) => {
    if (flowActive()) {
      const i = FLOW.groups.findIndex((g) => letterOf(g.title) === el.dataset.v);
      if (i >= 0) flowTo(i);
      return;
    }
    const target = document.querySelector(`#scroller [data-letter="${el.dataset.v}"]`);
    if (target) target.scrollIntoView({ block: 'start' });
  },
  'open-np': () => { S.nowPlaying = true; render(); },
  'close-np': () => { S.nowPlaying = false; S.volumeOpen = false; render(); },
  'volume-pop': () => { S.volumeOpen = !S.volumeOpen; render(); },
  toggle: () => invoke('toggle_pause').then(refreshStatus),
  prev: () => invoke('prev').then(refreshStatus),
  next: () => invoke('next').then(refreshStatus),
  shuffle: () => invoke('set_shuffle', { on: !S.status?.shuffle }).then(refreshStatus),
  repeat: () => {
    const nextMode = { off: 'all', all: 'one', one: 'off' }[S.status?.repeat || 'off'];
    invoke('set_repeat', { mode: nextMode }).then(refreshStatus);
  },
  queue: async () => { S.queueOpen = !S.queueOpen; if (S.queueOpen) await refreshQueue(); render(); },
  'queue-jump': (el) => invoke('queue_jump', { index: +el.dataset.i }),
  'queue-remove': (el, e) => { e.stopPropagation(); invoke('queue_remove', { index: +el.dataset.i }); },
  'queue-clear': () => invoke('queue_clear'),
  'pick-device': pickDevice,
  'pick-rg': pickRg,
  'pick-preset': pickPreset,
  'set-bitperfect': () => updateSettings({ bitPerfect: !S.settings.bitPerfect }),
  'set-direct': () => updateSettings({ directOutput: !S.settings.directOutput }),
  'set-dsd': () => updateSettings({ dsdDop: !S.settings.dsdDop }),
  'set-exclusive': () => updateSettings({ exclusive: !S.settings.exclusive }),
  'set-eq': () => updateSettings({ eqEnabled: !S.settings.eqEnabled }),
  'eq-reset': () => updateSettings({ eqGains: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], preamp: 0, eqPreset: 'Plano' }),
  'overlay-close': closeOverlay,
  'np-album': () => { const t = S.status?.track; if (t) go({ type: 'album', key: `${t.albumArtist.toLowerCase()}\u0001${t.album.toLowerCase()}` }); },
  'np-artist': () => { const t = S.status?.track; if (t) go({ type: 'artist', key: t.albumArtist.toLowerCase() }); },
  'rate-menu': (el) => {
    const counts = new Map();
    for (const a of S.albums) for (const r of a.rates) counts.set(r, (counts.get(r) || 0) + 1);
    const order = (x) => (x.startsWith('DSD') ? 1e7 + parseFloat(x.slice(3)) : parseFloat(x.replace(',', '.')));
    const labels = [...counts.keys()].sort((x, y) => order(x) - order(y));
    showMenu(el, [
      { label: 'Todas las frecuencias', sel: !S.rateFilter, run: () => { S.rateFilter = null; saveUi(); render(); } },
      '-',
      ...labels.map((l) => ({ label: `${l}  ·  ${counts.get(l)} ${counts.get(l) === 1 ? 'álbum' : 'álbumes'}`, sel: S.rateFilter === l, run: () => { S.rateFilter = l; S.route = null; saveUi(); render(); } })),
    ]);
  },
  'rate-clear': () => { S.rateFilter = null; saveUi(); render(); },
  'net-section': (el) => {
    S.net.section = el.dataset.v; render();
    if (S.net.section === 'dlna' && !S.net.dlna.servers && !S.net.dlna.loading) actions['dlna-discover']();
  },
  'radio-chip': (el) => { const [l, p] = RADIO_CHIPS[+el.dataset.i]; radioSearch(p, l); },
  'radio-play': (el) => { invoke('radio_play', { stations: stationList(el.dataset.k), index: +el.dataset.i }); },
  'radio-fav': (el, e) => {
    e.stopPropagation();
    const st = stationList(el.dataset.k)[+el.dataset.i]; if (!st) return;
    const f = S.net.favorites;
    const at = f.findIndex((x) => x.url === st.url);
    if (at >= 0) f.splice(at, 1); else f.push(st);
    invoke('radio_set_favorites', { list: f });
    render();
  },
  'dlna-discover': async () => {
    const d = S.net.dlna; d.loading = true; d.stack = []; render();
    try { d.servers = await invoke('upnp_discover'); } catch (e) { d.servers = []; toast(esc(e), 4000); }
    d.loading = false; render();
  },
  'dlna-server': (el) => { const sv = S.net.dlna.servers[+el.dataset.i]; if (sv) dlnaBrowse({ server: sv, id: '0', title: sv.name }); },
  'dlna-open': (el) => {
    const d = S.net.dlna, top = d.stack[d.stack.length - 1], c = d.listing?.containers[+el.dataset.i];
    if (c) dlnaBrowse({ server: top.server, id: c.id, title: c.title });
  },
  'dlna-back': () => {
    const d = S.net.dlna; d.stack.pop();
    if (d.stack.length) { const top = d.stack.pop(); dlnaBrowse(top); } else { d.listing = null; render(); }
  },
  'dlna-play': (el) => invoke('play_tracks', { tracks: S.net.dlna.listing.tracks, index: +el.dataset.i }),
  'dlna-play-all': () => invoke('play_tracks', { tracks: S.net.dlna.listing.tracks, index: 0 }),
  'dlna-menu': (el, e) => {
    e.stopPropagation();
    const t = S.net.dlna.listing.tracks[+el.dataset.i];
    showMenu(el, [
      { label: 'Reproducir a continuación', icon: 'playNext', run: () => invoke('enqueue_tracks', { tracks: [t], next: true }) },
      { label: 'Agregar a la cola', icon: 'queueAdd', run: () => invoke('enqueue_tracks', { tracks: [t], next: false }) },
    ]);
  },
  'smb-connect': async () => {
    const m = S.net.smb;
    for (const k of ['server', 'user', 'password', 'domain']) m[k] = $(`#smb-${k}`)?.value || '';
    if (!m.server.trim()) { m.msg = 'Escribe la dirección de la carpeta compartida.'; render(); return; }
    m.busy = true; m.msg = ''; render();
    try {
      const path = await invoke('smb_connect', { req: { server: m.server, user: m.user, password: m.password, domain: m.domain } });
      m.msg = `Agregada: ${path}. Leyendo la música…`;
      m.password = '';
      S.lib.folders = [...new Set([...S.lib.folders, path])];
    } catch (e) { m.msg = String(e); }
    m.busy = false; render();
  },
};

document.addEventListener('click', (e) => {
  const el = e.target.closest('[data-act]');
  if (!el) return;
  // El fondo de una hoja solo la cierra si se hace clic en el fondo mismo.
  if (el.classList.contains('sheet-back') && e.target !== el) return;
  const fn = actions[el.dataset.act];
  if (!fn) return;
  if (el.dataset.act === 'play-group' || el.dataset.act === 'track-menu') e.stopPropagation();
  fn(el, e);
});

document.addEventListener('input', (e) => {
  const t = e.target;
  if (t.id === 'search-input') {
    S.search = t.value;
    clearTimeout(S.searchTimer);
    S.searchTimer = setTimeout(() => { const pos = t.selectionStart; render(); const i = $('#search-input'); if (i) i.setSelectionRange(pos, pos); }, 150);
  } else if (t.id === 'seek') {
    S.seeking = true;
    t.style.setProperty('--p', `${(t.value / t.max) * 100}%`);
    $('#np-pos').textContent = fmtTime(+t.value);
  } else if (t.id === 'vol' || t.id === 'vol2') {
    t.style.setProperty('--p', `${t.value}%`);
    const lbl = $(t.id === 'vol' ? '#vol-val' : '#vol2-val');
    if (lbl) lbl.textContent = `${t.value} %`;
    clearTimeout(S.volTimer);
    S.volTimer = setTimeout(() => updateSettings({ volume: +t.value / 100 }, false), 60);
  }
});
document.addEventListener('change', (e) => {
  if (e.target.id === 'seek') {
    invoke('seek', { seconds: +e.target.value }).then(() => setTimeout(() => { S.seeking = false; }, 300));
  }
});

document.addEventListener('keydown', (e) => {
  if (e.target.tagName === 'INPUT' && e.target.type !== 'range') {
    if (e.key === 'Escape') actions['search-close']();
    return;
  }
  const mod = e.ctrlKey || e.metaKey;
  if (e.key === ' ') { e.preventDefault(); actions.toggle(); }
  else if (mod && e.key === 'ArrowRight') { e.preventDefault(); actions.next(); }
  else if (mod && e.key === 'ArrowLeft') { e.preventDefault(); actions.prev(); }
  else if (e.key === 'ArrowRight' && S.status?.track) invoke('seek', { seconds: S.status.position + 10 });
  else if (e.key === 'ArrowLeft' && S.status?.track) invoke('seek', { seconds: Math.max(0, S.status.position - 10) });
  else if (mod && e.key.toLowerCase() === 'f') { e.preventDefault(); S.nav = 'library'; S.nowPlaying = false; S.searchOpen = true; render(); }
  else if (e.key === 'Escape') { if ($('#overlay').innerHTML) closeOverlay(); else if (S.queueOpen) actions.queue(); else if (S.nowPlaying) actions['close-np'](); }
});

async function addFolder() {
  const p = await invoke('add_folder');
  if (p && !S.lib.folders.includes(p)) S.lib.folders.push(p);
  render();
}
async function rescan() { await invoke('rescan'); S.scan = { done: 0, total: 0 }; render(); }

function saveUi() { invoke('update_settings', { patch: { ui: { tab: S.tab, sort: S.sort, rateFilter: S.rateFilter || null, albumView: S.albumView } } }).then((s) => { S.settings = s; }); }

// ------------------------------------------------------------------ estado en vivo

let lastKey = '';
function refreshStatus() {
  return invoke('status').then((st) => {
    S.status = st;
    const key = `${st.state}|${st.track?.id}|${st.streamTitle}|${st.shuffle}|${st.repeat}|${st.output?.rate}|${st.output?.bits}|${st.signal.state}|${st.signal.reasons.join()}|${st.error}`;
    if (key !== lastKey) {
      const prevTrack = lastKey.split('|')[1];
      lastKey = key;
      if (st.error) toast(st.error, 5000);
      if (S.nowPlaying || S.nav === 'sound' || S.nav === 'settings' || prevTrack !== String(st.track?.id)) {
        // No re-renderizar mientras se arrastra un control.
        if (!document.querySelector('.vtrack[style], :active')) render(); else renderMini();
      } else renderMini();
      if (flowActive()) drawFlow(); // el vinilo gira solo mientras suena
      document.querySelectorAll('.tracks tr.row').forEach((r) => {
        const t = (S.visibleTracks || [])[+r.dataset.i];
        r.classList.toggle('playing', !!t && t.id === st.track?.id);
      });
    }
    if (S.nowPlaying && !S.seeking) {
      const sk = $('#seek');
      if (sk) {
        sk.max = Math.max(st.duration, 0.001); sk.value = st.position;
        sk.style.setProperty('--p', `${st.duration ? (st.position / st.duration) * 100 : 0}%`);
        $('#np-pos').textContent = fmtTime(st.position);
        $('#np-dur').textContent = fmtTime(st.duration);
      }
    }
    if (S.queueOpen && st.queueVersion !== S.queue.version) refreshQueue().then(render);
    else if (S.queueOpen && st.index !== S.queue.current) { S.queue.current = st.index; render(); }
  }).catch(() => {});
}
async function refreshQueue() {
  S.queue = await invoke('get_queue');
  for (const t of S.queue.remote || []) S.byId.set(t.id, t);
}

let toastTimer;
function toast(msg, ms = 2500) {
  let el = $('#toast');
  if (!el) { el = document.createElement('div'); el.id = 'toast'; el.className = 'toast'; document.body.appendChild(el); }
  el.innerHTML = msg;
  clearTimeout(toastTimer);
  if (ms) toastTimer = setTimeout(() => el.remove(), ms);
}

async function loadLibrary() {
  S.lib = await invoke('get_library');
  indexLibrary();
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.target.id === 'radio-q') {
    const q = e.target.value.trim();
    radioSearch({ query: q }, q ? `«${q}»` : 'Populares');
  }
});

async function init() {
  S.platform = await invoke('platform');
  document.body.dataset.platform = S.platform;
  S.settings = await invoke('get_settings');
  const ui = S.settings.ui || {};
  if (ui.tab) S.tab = ui.tab;
  if (ui.sort) S.sort = ui.sort;
  if (ui.albumView) S.albumView = ui.albumView;
  if (ui.rateFilter) S.rateFilter = ui.rateFilter;
  await loadLibrary();
  invoke('radio_favorites').then((f) => { S.net.favorites = f; });
  invoke('list_devices').then((d) => { S.devices = d; });
  if (await invoke('is_scanning')) S.scan = { done: 0, total: 0 };
  render();
  await listen('scan-progress', (ev) => {
    S.scan = ev.payload;
    toast(`Leyendo biblioteca <span class="tech">${ev.payload.done} / ${ev.payload.total}</span>`, 0);
    if (S.nav === 'settings') render();
  });
  await listen('library-updated', async () => {
    S.scan = null;
    $('#toast')?.remove();
    await loadLibrary();
    render();
  });
  refreshStatus();
  setInterval(refreshStatus, 300);
}

init();
