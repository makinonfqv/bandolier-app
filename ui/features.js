// Bandolier 1.3: editor de etiquetas, listas de reproducción, fundido cruzado y donaciones.
// Se carga después de app.js y se engancha en su objeto `actions`.

// ------------------------------------------------------------------ listas

S.playlists = [];
S.coverBust = 0;

async function loadPlaylists() {
  try { S.playlists = await invoke('playlists_get'); } catch { S.playlists = []; }
}
function savePlaylists() { return invoke('playlists_save', { list: S.playlists }).catch((e) => toast(esc(e), 4000)); }
function playlistById(id) { return S.playlists.find((p) => p.id === id); }
function plTracks(pl) { return pl.tracks.map((id) => S.byId.get(id)).filter(Boolean); }
function newPlaylistId() { return `pl${Date.now().toString(16)}${Math.floor(Math.random() * 1e8).toString(16)}`; }

function promptName(title, initial = '', okLabel = 'Guardar') {
  return new Promise((resolve) => {
    $('#overlay').innerHTML = `<div class="sheet-back"><div class="sheet" onclick="event.stopPropagation()">
      <h3>${esc(title)}</h3>
      <div class="field" style="padding-bottom:18px"><input id="name-input" value="${esc(initial)}" spellcheck="false" maxlength="120"></div>
      <div class="foot"><button class="btn small outline" id="name-cancel">Cancelar</button><button class="btn small fill" id="name-ok">${esc(okLabel)}</button></div></div></div>`;
    const input = $('#name-input');
    const done = (v) => { closeOverlay(); resolve(v); };
    input.focus(); input.select();
    $('#name-ok').onclick = () => { const v = input.value.trim(); if (v) done(v); else input.focus(); };
    $('#name-cancel').onclick = () => done(null);
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === 'Enter') $('#name-ok').click();
      else if (e.key === 'Escape') done(null);
    });
  });
}

function confirmSheet(title, text, okLabel) {
  return new Promise((resolve) => {
    $('#overlay').innerHTML = `<div class="sheet-back"><div class="sheet" onclick="event.stopPropagation()">
      <h3>${esc(title)}</h3><div class="sheet-text">${esc(text)}</div>
      <div class="foot"><button class="btn small outline" id="cf-no">Cancelar</button><button class="btn small fill danger" id="cf-yes">${esc(okLabel)}</button></div></div></div>`;
    $('#cf-no').onclick = () => { closeOverlay(); resolve(false); };
    $('#cf-yes').onclick = () => { closeOverlay(); resolve(true); };
  });
}

async function createPlaylist(ids = []) {
  const name = await promptName('Nueva lista', '', 'Crear');
  if (!name) return null;
  const pl = { id: newPlaylistId(), name, tracks: [...ids] };
  S.playlists.push(pl);
  await savePlaylists();
  toast(ids.length ? `${ids.length === 1 ? 'Agregada' : `${ids.length} pistas agregadas`} a «${esc(name)}»` : `Lista «${esc(name)}» creada`);
  render();
  return pl;
}

function addToPlaylistMenu(anchor, ids) {
  const items = S.playlists.map((pl) => ({
    label: pl.name, icon: 'playlist',
    run: async () => {
      pl.tracks.push(...ids);
      await savePlaylists();
      toast(`${ids.length === 1 ? 'Agregada' : `${ids.length} pistas agregadas`} a «${esc(pl.name)}»`);
      if (S.route?.type === 'playlist') render();
    },
  }));
  showMenu(anchor, [{ label: 'Nueva lista…', icon: 'plus', run: () => createPlaylist(ids) }, ...(items.length ? ['-', ...items] : [])]);
}

function renderPlaylistsTab() {
  const list = S.playlists.filter((p) => matches(S.search, p.name));
  S.visibleGroups = list;
  const tools = `<div class="pl-tools"><button class="btn small fill" data-act="pl-new">${icon('plus')} Nueva lista</button>
    <button class="btn small outline" data-act="pl-import">${icon('importIco')} Importar M3U</button></div>`;
  if (!list.length) {
    return `${tools}<div class="empty-lib"><div>${S.playlists.length ? 'Sin resultados.' : 'Todavía no tienes listas. Crea una, o usa «Agregar a una lista» en el menú de cualquier canción o álbum.'}</div></div>`;
  }
  return `${tools}<div class="grid-wrap"><div class="scroll" id="scroller"><div class="grid">${list.map((pl, i) => {
    const tr = plTracks(pl);
    return `<div class="cell" data-act="pl-open" data-i="${i}" data-letter="${letterOf(pl.name)}">
      <div class="art">${tr[0] ? artHtml(tr[0].cover) : `<div class="ph">${icon('playlist')}</div>`}
        ${tr.length ? `<div class="play-badge" data-act="pl-play-cell" data-i="${i}">${icon('play')}</div>` : ''}</div>
      <div class="t1 ellipsis">${esc(pl.name)}</div><div class="t2 ellipsis">${tr.length} ${tr.length === 1 ? 'pista' : 'pistas'}</div></div>`;
  }).join('')}</div></div>${azIndex(list.map((p) => p.name))}</div>`;
}

function renderPlaylist() {
  const pl = playlistById(S.route.key);
  if (!pl) { S.route = null; return renderLibrary(); }
  const tracks = plTracks(pl);
  const missing = pl.tracks.length - tracks.length;
  const total = tracks.reduce((s, t) => s + t.duration, 0);
  S.plView = pl.tracks.map((id, pos) => ({ id, pos })).filter((x) => S.byId.has(x.id));
  const cur = S.status?.track?.id;
  const rows = tracks.map((t, i) => `<tr class="row ${t.id === cur ? 'playing' : ''}" draggable="true" data-act="pl-play" data-i="${i}" data-letter="${letterOf(t.title)}">
      <td class="num"><div class="mini-art">${artHtml(t.cover)}</div></td>
      <td class="title"><div class="ellipsis">${esc(t.title)}</div></td>
      <td class="sub"><div class="ellipsis">${esc(t.artist)} · ${esc(t.album)}</div></td>
      <td class="fmt tech" style="color:#bdbdbd">${esc(fmtLabel(t))}</td>
      <td class="dur">${fmtTime(t.duration)}</td>
      <td class="more"><button class="icon-btn" data-act="pl-track-menu" data-i="${i}">${icon('more')}</button></td></tr>`).join('');
  S.visibleTracks = tracks;
  return `<section class="page"><div class="scroll">
    <h2 class="page-title"><button class="back icon-btn" data-act="back">${icon('chevronLeft')}</button>Lista
      <span style="flex:1"></span><button class="icon-btn" data-act="pl-menu">${icon('more')}</button></h2>
    <div class="detail-head"><div class="cover">${tracks[0] ? artHtml(tracks[0].cover) : `<div class="ph">${icon('playlist')}</div>`}</div>
      <div class="info"><h1>${esc(pl.name)}</h1>
        <div class="meta">${tracks.length} ${tracks.length === 1 ? 'pista' : 'pistas'} • ${fmtTime(total)}</div>
        ${missing ? `<div class="meta" style="font-size:14px">${missing} ${missing === 1 ? 'pista ya no está' : 'pistas ya no están'} en la biblioteca</div>` : ''}
        <div class="buttons"><button class="btn fill" data-act="pl-play-all" ${tracks.length ? '' : 'disabled'}>${icon('play')} Reproducir todo</button>
        <button class="btn outline" data-act="pl-shuffle" ${tracks.length ? '' : 'disabled'}>${icon('shuffle')} Aleatorio</button></div></div></div>
    <div class="detail-body">${tracks.length ? `<table class="tracks pl-table"><thead><tr><th class="num">#</th><th>Título</th><th>Artista</th><th class="fmt">Formato</th><th class="dur">Duración</th><th></th></tr></thead><tbody>${rows}</tbody></table>
      <div class="muted pl-hint">Arrastra las canciones para cambiar el orden.</div>`
      : '<div class="empty-lib"><div>Esta lista está vacía. Usa «Agregar a una lista» en el menú de una canción o un álbum.</div></div>'}</div>
  </div></section>`;
}

function movePlaylistItem(pl, from, to) {
  // from/to son índices visibles; se traducen a posiciones reales en pl.tracks.
  const view = S.plView || [];
  if (!view[from] || from === to) return;
  const [item] = pl.tracks.splice(view[from].pos, 1);
  const visible = view.map((v) => v.pos).filter((p) => p !== view[from].pos).map((p) => (p > view[from].pos ? p - 1 : p));
  const at = to >= visible.length ? pl.tracks.length : visible[to];
  pl.tracks.splice(at, 0, item);
  savePlaylists();
  render();
}

// Reordenar arrastrando filas de la lista.
document.addEventListener('dragstart', (e) => {
  const tr = e.target.closest?.('.pl-table tr.row');
  if (!tr) return;
  S.dragFrom = +tr.dataset.i;
  e.dataTransfer.effectAllowed = 'move';
  e.dataTransfer.setData('text/plain', String(S.dragFrom));
  tr.classList.add('dragging');
});
document.addEventListener('dragover', (e) => {
  const tr = e.target.closest?.('.pl-table tr.row');
  if (!tr || S.dragFrom == null) return;
  e.preventDefault();
  document.querySelectorAll('.pl-table tr.drop-before, .pl-table tr.drop-after').forEach((r) => r.classList.remove('drop-before', 'drop-after'));
  const r = tr.getBoundingClientRect();
  tr.classList.add(e.clientY < r.top + r.height / 2 ? 'drop-before' : 'drop-after');
});
document.addEventListener('drop', (e) => {
  const tr = e.target.closest?.('.pl-table tr.row');
  if (!tr || S.dragFrom == null) return;
  e.preventDefault();
  const r = tr.getBoundingClientRect();
  let to = +tr.dataset.i + (e.clientY < r.top + r.height / 2 ? 0 : 1);
  const from = S.dragFrom;
  S.dragFrom = null;
  if (to > from) to -= 1;
  const pl = playlistById(S.route?.key);
  if (pl) movePlaylistItem(pl, from, to);
});
document.addEventListener('dragend', () => {
  S.dragFrom = null;
  document.querySelectorAll('.pl-table tr').forEach((r) => r.classList.remove('dragging', 'drop-before', 'drop-after'));
});

// ------------------------------------------------------------------ editor de etiquetas

const TAG_FIELDS = [
  ['title', 'Título'], ['artist', 'Artista'], ['album', 'Álbum'], ['albumArtist', 'Artista del álbum'],
  ['composer', 'Compositor'], ['genre', 'Género'], ['year', 'Año', 'short'], ['track', 'Pista', 'short'], ['trackTotal', 'de', 'short'],
  ['disc', 'Disco', 'short'], ['discTotal', 'de', 'short'], ['bpm', 'BPM', 'short'], ['compilation', 'Compilación', 'check'],
  ['comment', 'Comentario', 'area'], ['lyrics', 'Letra', 'area'],
];
const PIC_KINDS = [['front', 'Portada'], ['back', 'Contraportada'], ['artist', 'Artista'], ['media', 'Disco'], ['leaflet', 'Folleto'], ['other', 'Otra']];
const MIXED = 'Varios';

async function openTagEditor(tracks) {
  tracks = tracks.filter((t) => t && S.byId.has(t.id));
  if (!tracks.length) return;
  const cue = tracks.filter((t) => t.start != null);
  if (cue.length === tracks.length) {
    toast('Las pistas de una hoja CUE toman sus datos de la hoja; edita el archivo .cue.', 4500);
    return;
  }
  tracks = tracks.filter((t) => t.start == null);
  const paths = [...new Set(tracks.map((t) => t.path))];
  toast('Leyendo etiquetas…', 0);
  let infos;
  try { infos = await invoke('tags_read', { paths }); } catch (e) { toast(`No se pudieron leer las etiquetas: ${esc(e)}`, 5000); return; }
  $('#toast')?.remove();
  const single = infos.length === 1;
  const fields = {};
  for (const [k] of TAG_FIELDS) {
    const vals = new Set(infos.map((i) => i.fields[k] || ''));
    fields[k] = vals.size === 1 ? { value: [...vals][0], mixed: false } : { value: '', mixed: true };
  }
  const picKey = (i) => i.pictures.map((p) => `${p.kind}:${p.data.length}:${p.data.slice(0, 64)}`).join('|');
  const picsSame = new Set(infos.map(picKey)).size === 1;
  S.tagEd = {
    ids: tracks.map((t) => t.id), single, infos, fields,
    pictures: picsSame ? infos[0].pictures.map((p) => ({ ...p })) : null,
    picsChanged: false,
    raw: single ? infos[0].raw.map((r) => ({ ...r })) : null,
    rawChanged: false,
    view: 'main',
    formats: [...new Set(infos.map((i) => i.format))].join(' · '),
    names: tracks.length === 1 ? tracks[0].title : `${tracks.length} pistas`,
    cueSkipped: cue.length,
    saving: false,
  };
  renderTagEditor();
}

function picSrc(p) { return `data:${p.mime || 'image/jpeg'};base64,${p.data}`; }

function renderTagEditor() {
  const ed = S.tagEd;
  if (!ed) return;
  const f = ed.fields;
  const input = ([k, label, kind]) => {
    const v = f[k];
    const ph = v.mixed ? MIXED : '';
    if (kind === 'check') {
      const on = v.value === '1' || v.value.toLowerCase?.() === 'true';
      return `<label class="tf check"><span>${label}</span><input type="checkbox" data-tag="${k}" ${on && !v.mixed ? 'checked' : ''}>${v.mixed ? `<em class="muted">${MIXED}</em>` : ''}</label>`;
    }
    if (kind === 'area') return `<label class="tf wide"><span>${label}</span><textarea data-tag="${k}" placeholder="${ph}" rows="${k === 'lyrics' ? 5 : 2}">${esc(v.value)}</textarea></label>`;
    return `<label class="tf ${kind || ''}"><span>${label}</span><input data-tag="${k}" value="${esc(v.value)}" placeholder="${ph}" spellcheck="false" ${kind === 'short' ? 'inputmode="numeric"' : ''}></label>`;
  };
  const pics = ed.pictures == null
    ? `<div class="muted">Las pistas tienen imágenes distintas (${MIXED}). Puedes reemplazarlas todas por una nueva.</div>`
    : ed.pictures.length
      ? ed.pictures.map((p, i) => `<div class="pic"><img src="${picSrc(p)}" alt="">
          <select data-pic-kind="${i}">${PIC_KINDS.map(([k, l]) => `<option value="${k}" ${p.kind === k ? 'selected' : ''}>${l}</option>`).join('')}</select>
          <div class="pic-btns"><button class="icon-btn" title="Exportar" data-act="tag-pic-export" data-i="${i}">${icon('exportIco')}</button>
          <button class="icon-btn" title="Quitar" data-act="tag-pic-remove" data-i="${i}">${icon('trash')}</button></div></div>`).join('')
      : '<div class="muted">Sin imágenes.</div>';
  const main = `<div class="tag-grid">${TAG_FIELDS.map(input).join('')}</div>
    <div class="section-label" style="margin:18px 0 8px">Imágenes</div>
    <div class="pics">${pics}</div>
    <div class="pic-actions"><button class="btn small outline" data-act="tag-pic-add">${icon('image')} ${ed.pictures && ed.pictures.length ? 'Agregar imagen' : 'Agregar portada'}</button>
      ${ed.pictures == null || ed.pictures.length ? `<button class="btn small outline" data-act="tag-pic-replace">${icon('image')} Reemplazar todas</button>` : ''}
      ${ed.pictures == null || ed.pictures.length ? `<button class="btn small outline" data-act="tag-pic-clear">${icon('trash')} Quitar todas</button>` : ''}</div>`;
  const raw = ed.single ? `<div class="muted" style="margin-bottom:10px">Todos los campos de texto de la etiqueta (${esc(ed.formats)}), incluidas las claves propias. Deja el valor vacío para borrar un campo.</div>
    <div class="raw">${ed.raw.map((r, i) => `<div class="raw-row"><input data-raw-key="${i}" value="${esc(r.key)}" spellcheck="false"><input data-raw-val="${i}" value="${esc(r.value)}" spellcheck="false">
      <button class="icon-btn" data-act="tag-raw-del" data-i="${i}">${icon('x')}</button></div>`).join('')}</div>
    <button class="btn small outline" data-act="tag-raw-add" style="margin-top:10px">${icon('plus')} Agregar campo</button>` : '';
  $('#overlay').innerHTML = `<div class="sheet-back"><div class="sheet tag-sheet" onclick="event.stopPropagation()">
    <h3>Editar etiquetas <span class="muted" style="font-size:16px">· ${esc(ed.names)}</span></h3>
    <div class="tag-sub muted">${esc(ed.formats)}${ed.cueSkipped ? ` · ${ed.cueSkipped} pistas de hoja CUE no se editan` : ''}</div>
    ${ed.single ? `<div class="tabs tag-tabs"><button class="tab ${ed.view === 'main' ? 'active' : ''}" data-act="tag-view" data-v="main">Etiquetas</button><button class="tab ${ed.view === 'raw' ? 'active' : ''}" data-act="tag-view" data-v="raw">Todos los campos</button></div>` : ''}
    <div class="tag-body">${ed.view === 'raw' ? raw : main}</div>
    <div class="foot"><button class="btn small outline" data-act="tag-cancel">Cancelar</button>
      <button class="btn small fill" data-act="tag-save" ${ed.saving ? 'disabled' : ''}>${ed.saving ? 'Guardando…' : 'Guardar'}</button></div></div></div>`;
}

// Copia lo escrito en el formulario al estado (antes de volver a dibujarlo).
function syncTagForm() {
  const ed = S.tagEd;
  if (!ed) return;
  document.querySelectorAll('#overlay [data-tag]').forEach((el) => {
    const f = ed.fields[el.dataset.tag];
    if (el.type === 'checkbox') {
      const v = el.checked ? '1' : '';
      if (el.dataset.touched) { f.value = v; f.mixed = false; f.dirty = true; }
    } else if (el.value !== f.value) { f.value = el.value; f.mixed = false; f.dirty = true; }
  });
  document.querySelectorAll('#overlay [data-pic-kind]').forEach((el) => {
    const p = ed.pictures?.[+el.dataset.picKind];
    if (p && p.kind !== el.value) { p.kind = el.value; ed.picsChanged = true; }
  });
  document.querySelectorAll('#overlay [data-raw-key]').forEach((el) => {
    const r = ed.raw[+el.dataset.rawKey];
    if (r && r.key !== el.value) { r.key = el.value; ed.rawChanged = true; }
  });
  document.querySelectorAll('#overlay [data-raw-val]').forEach((el) => {
    const r = ed.raw[+el.dataset.rawVal];
    if (r && r.value !== el.value) { r.value = el.value; ed.rawChanged = true; }
  });
}
document.addEventListener('change', (e) => {
  if (e.target.matches?.('#overlay input[type=checkbox][data-tag]')) e.target.dataset.touched = '1';
});

async function saveTags() {
  const ed = S.tagEd;
  syncTagForm();
  const patch = { fields: {} };
  for (const [k] of TAG_FIELDS) if (ed.fields[k].dirty) patch.fields[k] = ed.fields[k].value;
  if (ed.picsChanged) patch.pictures = ed.pictures || [];
  if (ed.rawChanged) patch.raw = ed.raw.filter((r) => r.key.trim());
  if (!Object.keys(patch.fields).length && !patch.pictures && !patch.raw) { closeOverlay(); S.tagEd = null; return; }
  ed.saving = true; renderTagEditor();
  try {
    const res = await invoke('tags_write', { ids: ed.ids, patch });
    if (patch.pictures) S.coverBust = Date.now();
    closeOverlay(); S.tagEd = null;
    if (res.errors.length) toast(`Guardadas ${res.saved}; con error ${res.errors.length}:<br>${res.errors.slice(0, 4).map(esc).join('<br>')}`, 8000);
    else toast(res.saved === 1 ? 'Etiquetas guardadas' : `Etiquetas guardadas en ${res.saved} pistas`);
  } catch (e) {
    ed.saving = false; renderTagEditor();
    toast(`No se pudo guardar: ${esc(e)}`, 6000);
  }
}

// ------------------------------------------------------------------ ajustes

function renderPlaybackSettings() {
  const s = S.settings, bp = s.bitPerfect;
  const secs = Math.round(s.crossfadeSecs || 4);
  return `<div class="section-label">Reproducción</div>
    <div class="card">
      ${row({ ico: 'shuffle', title: 'Fundido cruzado', sub: bp ? 'No disponible en modo bit-perfect.' : 'Mezcla el final de cada pista con el comienzo de la siguiente. Si cambia la frecuencia de muestreo, o con DSD nativo, se reproducen sin pausa.', right: toggle(s.crossfade && !bp, 'set-crossfade', bp) })}
      ${s.crossfade && !bp ? `<div class="card-row"><div class="ico">${icon('wave')}</div><div class="body"><div class="rt">Duración del fundido</div>
          <input type="range" class="white" id="xfade" min="1" max="12" step="1" value="${secs}" style="--p:${((secs - 1) / 11) * 100}%;width:100%;margin-top:10px"></div>
          <div class="val tech" id="xfade-val">${secs} s</div></div>
        ${row({ ico: 'album', title: 'No fundir pistas del mismo álbum', sub: 'Los álbumes continuos (en vivo, conceptuales) suenan sin cortes.', right: toggle(s.crossfadeSkipAlbum, 'set-xfade-album') })}` : ''}
    </div>
    <div class="section-label">Etiquetas</div>
    <div class="card">
      ${row({ ico: 'edit', title: 'ID3v2 para archivos sin etiqueta', sub: 'Versión que se crea en MP3, WAV, AIFF y DSD que no tenían ID3v2. Los que ya la tienen conservan la suya (v2.2 se guarda como v2.3).', right: chevronVal(`v${s.id3Default || '2.3'}`), act: 'data-act="pick-id3"' })}
    </div>`;
}

function renderAboutRows() {
  const plat = S.platform === 'windows' ? 'Windows' : S.platform === 'linux' ? 'Linux' : S.platform;
  return `${row({ ico: 'info', title: 'Bandolier HIFI Player', sub: `Versión 1.3 · ${plat} · Gratis, sin licencia de pago`, right: '<img src="logo.png" alt="" style="width:38px;height:38px">' })}
    ${row({ ico: 'doc', title: 'Formatos soportados', sub: 'FLAC, ALAC, WAV, AIFF, APE, WavPack, MP3, AAC, OGG Vorbis, Opus y DSD (DSF/DFF), más hojas CUE · hasta 32 bit / 384 kHz y DSD256 según el DAC.' })}
    ${row({ ico: 'heart', title: 'Donar con PayPal', sub: 'Bandolier es gratis. Si te gusta, puedes apoyar su desarrollo con una donación.', right: `<div class="val">${icon('chevronRight')}</div>`, act: 'data-act="donate"', cls: 'donate' })}
    ${row({ ico: 'person', title: 'Créditos', sub: '© 2026 @pipebomb' })}`;
}

// ------------------------------------------------------------------ acciones

Object.assign(actions, {
  'pl-new': () => createPlaylist(),
  'pl-import': async () => {
    try {
      const r = await invoke('playlist_import');
      if (!r) return;
      S.playlists.push(r.playlist);
      toast(`Importada «${esc(r.playlist.name)}»: ${r.playlist.tracks.length} pistas${r.missing ? `, ${r.missing} no están en la biblioteca` : ''}`, 5000);
      render();
    } catch (e) { toast(`No se pudo importar: ${esc(e)}`, 5000); }
  },
  'pl-open': (el) => { const pl = S.visibleGroups?.[+el.dataset.i]; if (pl) go({ type: 'playlist', key: pl.id }); },
  'pl-play-cell': (el, e) => {
    e.stopPropagation();
    const pl = S.visibleGroups?.[+el.dataset.i];
    const ids = pl ? plTracks(pl).map((t) => t.id) : [];
    if (ids.length) invoke('play', { ids, index: 0 });
  },
  'pl-play': (el) => { const list = S.visibleTracks || []; invoke('play', { ids: list.map((t) => t.id), index: +el.dataset.i }); },
  'pl-play-all': () => { const pl = playlistById(S.route?.key); const ids = pl ? plTracks(pl).map((t) => t.id) : []; if (ids.length) invoke('play', { ids, index: 0 }); },
  'pl-shuffle': () => { const pl = playlistById(S.route?.key); const ids = pl ? plTracks(pl).map((t) => t.id) : []; if (ids.length) invoke('play_shuffled', { ids }); },
  'pl-menu': (el) => {
    const pl = playlistById(S.route?.key); if (!pl) return;
    const ids = plTracks(pl).map((t) => t.id);
    showMenu(el, [
      { label: 'Reproducir a continuación', icon: 'playNext', run: () => ids.length && invoke('enqueue', { ids, next: true }) },
      { label: 'Agregar a la cola', icon: 'queueAdd', run: () => ids.length && invoke('enqueue', { ids, next: false }) },
      '-',
      { label: 'Renombrar…', icon: 'edit', run: async () => { const n = await promptName('Renombrar lista', pl.name); if (n) { pl.name = n; await savePlaylists(); render(); } } },
      { label: 'Duplicar', icon: 'copy', run: async () => { const copy = { id: newPlaylistId(), name: `${pl.name} (copia)`, tracks: [...pl.tracks] }; S.playlists.push(copy); await savePlaylists(); go({ type: 'playlist', key: copy.id }); } },
      { label: 'Exportar M3U8…', icon: 'exportIco', run: async () => {
        try { const p = await invoke('playlist_export', { id: pl.id }); if (p) toast(`Exportada a ${esc(p)}`, 4000); } catch (e) { toast(`No se pudo exportar: ${esc(e)}`, 5000); }
      } },
      '-',
      { label: 'Eliminar lista…', icon: 'trash', run: async () => {
        if (!(await confirmSheet('Eliminar lista', `¿Eliminar «${pl.name}»? Las canciones siguen en tu biblioteca.`, 'Eliminar'))) return;
        S.playlists = S.playlists.filter((x) => x.id !== pl.id); await savePlaylists(); S.route = null; render();
      } },
    ]);
  },
  'pl-track-menu': (el, e) => {
    e.stopPropagation();
    const pl = playlistById(S.route?.key); if (!pl) return;
    const i = +el.dataset.i, t = (S.visibleTracks || [])[i], view = S.plView || [];
    if (!t) return;
    showMenu(el, [
      { label: 'Reproducir a continuación', icon: 'playNext', run: () => invoke('enqueue', { ids: [t.id], next: true }) },
      { label: 'Agregar a la cola', icon: 'queueAdd', run: () => invoke('enqueue', { ids: [t.id], next: false }) },
      '-',
      ...(i > 0 ? [{ label: 'Subir', icon: 'up', run: () => movePlaylistItem(pl, i, i - 1) }] : []),
      ...(i < view.length - 1 ? [{ label: 'Bajar', icon: 'down', run: () => movePlaylistItem(pl, i, i + 1) }] : []),
      { label: 'Quitar de la lista', icon: 'x', run: async () => { pl.tracks.splice(view[i].pos, 1); await savePlaylists(); render(); } },
      '-',
      { label: 'Agregar a otra lista', icon: 'playlist', run: () => setTimeout(() => addToPlaylistMenu(el, [t.id])) },
      { label: 'Editar etiquetas…', icon: 'edit', run: () => openTagEditor([t]) },
      { label: 'Ir al álbum', icon: 'album', run: () => go({ type: 'album', key: `${t.albumArtist.toLowerCase()}\u0001${t.album.toLowerCase()}` }) },
    ]);
  },
  'tag-view': (el) => { syncTagForm(); S.tagEd.view = el.dataset.v; renderTagEditor(); },
  'tag-cancel': () => { S.tagEd = null; closeOverlay(); },
  'tag-save': saveTags,
  'tag-pic-add': async () => {
    syncTagForm();
    try {
      const p = await invoke('pick_image'); if (!p) return;
      const ed = S.tagEd; if (!ed) return;
      if (ed.pictures == null) ed.pictures = [];
      p.kind = ed.pictures.some((x) => x.kind === 'front') ? 'back' : 'front';
      ed.pictures.push(p); ed.picsChanged = true; renderTagEditor();
    } catch (e) { toast(esc(e), 4000); }
  },
  'tag-pic-replace': async () => {
    syncTagForm();
    try {
      const p = await invoke('pick_image'); if (!p) return;
      const ed = S.tagEd; if (!ed) return;
      ed.pictures = [{ ...p, kind: 'front' }]; ed.picsChanged = true; renderTagEditor();
    } catch (e) { toast(esc(e), 4000); }
  },
  'tag-pic-clear': () => { syncTagForm(); S.tagEd.pictures = []; S.tagEd.picsChanged = true; renderTagEditor(); },
  'tag-pic-remove': (el) => { syncTagForm(); S.tagEd.pictures.splice(+el.dataset.i, 1); S.tagEd.picsChanged = true; renderTagEditor(); },
  'tag-pic-export': async (el) => {
    const p = S.tagEd?.pictures?.[+el.dataset.i]; if (!p) return;
    try { const out = await invoke('export_image', { picture: p }); if (out) toast(`Imagen guardada en ${esc(out)}`, 4000); } catch (e) { toast(esc(e), 4000); }
  },
  'tag-raw-add': () => { syncTagForm(); S.tagEd.raw.push({ key: '', value: '' }); S.tagEd.rawChanged = true; renderTagEditor(); const ins = document.querySelectorAll('#overlay [data-raw-key]'); ins[ins.length - 1]?.focus(); },
  'tag-raw-del': (el) => { syncTagForm(); S.tagEd.raw.splice(+el.dataset.i, 1); S.tagEd.rawChanged = true; renderTagEditor(); },
  'set-crossfade': () => updateSettings({ crossfade: !S.settings.crossfade }),
  'set-xfade-album': () => updateSettings({ crossfadeSkipAlbum: !S.settings.crossfadeSkipAlbum }),
  'pick-id3': () => showSheet('ID3v2 para archivos sin etiqueta', [
    { label: 'ID3v2.3', sub: 'La más compatible (autos, equipos antiguos, Windows).', sel: (S.settings.id3Default || '2.3') === '2.3', run: () => updateSettings({ id3Default: '2.3' }) },
    { label: 'ID3v2.4', sub: 'Más moderna: UTF-8 y varios valores por campo.', sel: S.settings.id3Default === '2.4', run: () => updateSettings({ id3Default: '2.4' }) },
  ]),
  donate: () => invoke('open_donate').catch((e) => toast(`No se pudo abrir el navegador: ${esc(e)}`, 5000)),
});

document.addEventListener('input', (e) => {
  if (e.target.id === 'xfade') {
    const v = +e.target.value;
    e.target.style.setProperty('--p', `${((v - 1) / 11) * 100}%`);
    const l = $('#xfade-val'); if (l) l.textContent = `${v} s`;
    clearTimeout(S.xfTimer);
    S.xfTimer = setTimeout(() => updateSettings({ crossfadeSecs: v }, false), 120);
  }
});

// Las teclas dentro del editor no deben controlar la reproducción.
document.addEventListener('keydown', (e) => {
  if (e.target.closest?.('.tag-sheet') && (e.target.tagName === 'TEXTAREA' || e.target.tagName === 'SELECT')) e.stopPropagation();
}, true);

loadPlaylists().then(() => { if (S.settings) render(); });
