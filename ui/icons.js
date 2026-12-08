// Iconos propios en SVG de trazo fino (24×24). Equivalentes visuales a los
// SF Symbols que usa la versión macOS; dibujados para esta app.
const ICON_PATHS = {
  search: '<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/>',
  list: '<path d="M8 6h13M8 12h13M8 18h13"/><circle cx="3.5" cy="6" r=".6"/><circle cx="3.5" cy="12" r=".6"/><circle cx="3.5" cy="18" r=".6"/>',
  grid: '<rect x="3.5" y="3.5" width="7" height="7" rx="1"/><rect x="13.5" y="3.5" width="7" height="7" rx="1"/><rect x="3.5" y="13.5" width="7" height="7" rx="1"/><rect x="13.5" y="13.5" width="7" height="7" rx="1"/>',
  sort: '<path d="M7 20V4M3.5 7.5 7 4l3.5 3.5M17 4v16M13.5 16.5 17 20l3.5-3.5"/>',
  more: '<circle cx="5" cy="12" r="1" class="dot"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
  chevronLeft: '<path d="M15 4.5 7.5 12l7.5 7.5"/>',
  chevronRight: '<path d="M9 4.5 16.5 12 9 19.5"/>',
  chevronDown: '<path d="M4.5 8.5 12 16l7.5-7.5"/>',
  play: '<path d="M7 4.5v15l12.5-7.5z" class="f"/>',
  pause: '<path d="M7 4.5h3.2v15H7zM13.8 4.5H17v15h-3.2z" class="f"/>',
  prev: '<path d="M5 4.5v15M19.5 4.5v15L7.5 12z" class="f"/>',
  next: '<path d="M19 4.5v15M4.5 4.5v15L16.5 12z" class="f"/>',
  shuffle: '<path d="M3 7h3.5c4.5 0 6.5 10 11 10H21M3 17h3.5c1.8 0 3-1.6 4.2-3.6M13.3 9.6C14.5 8 15.7 7 17.5 7H21M18.5 4.5 21 7l-2.5 2.5M18.5 14.5 21 17l-2.5 2.5"/>',
  repeat: '<path d="M4 11V9.5A2.5 2.5 0 0 1 6.5 7H20M17 4l3 3-3 3M20 13v1.5a2.5 2.5 0 0 1-2.5 2.5H4M7 20l-3-3 3-3"/>',
  repeatOne: '<path d="M4 11V9.5A2.5 2.5 0 0 1 6.5 7H20M17 4l3 3-3 3M20 13v1.5a2.5 2.5 0 0 1-2.5 2.5H4M7 20l-3-3 3-3"/><path d="M11.3 10.5 12.5 9.8v4.7" stroke-width="1.4"/>',
  speaker: '<path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/><path d="M15.5 9.2a4 4 0 0 1 0 5.6M18 7a7 7 0 0 1 0 10"/>',
  library: '<rect x="3.5" y="3.5" width="7" height="7" rx="1"/><rect x="13.5" y="3.5" width="7" height="7" rx="1"/><rect x="3.5" y="13.5" width="7" height="7" rx="1"/><rect x="13.5" y="13.5" width="7" height="7" rx="1"/>',
  sliders: '<path d="M6 3v5M6 12v9M12 3v11M12 18v3M18 3v2M18 9v12"/><circle cx="6" cy="10" r="2"/><circle cx="12" cy="16" r="2"/><circle cx="18" cy="7" r="2"/>',
  antenna: '<circle cx="12" cy="10" r="1.3"/><path d="M12 11.5V21M8.5 6.5a5 5 0 0 0 0 7M15.5 6.5a5 5 0 0 1 0 7M5.5 4a9 9 0 0 0 0 12M18.5 4a9 9 0 0 1 0 12"/>',
  gear: '<circle cx="12" cy="12" r="3"/><path d="M12 2.8l1.6 2.3 2.7-.7.6 2.7 2.6 1-1 2.6 1.7 2.3-2.3 1.6.4 2.8-2.8.2-1 2.6-2.5-1.3L9.5 21l-1-2.6-2.8-.2.4-2.8-2.3-1.6L5.5 11.5l-1-2.6 2.6-1 .6-2.7 2.7.7z"/>',
  folder: '<path d="M3 6.5A1.5 1.5 0 0 1 4.5 5h4.3l2 2.2h8.7A1.5 1.5 0 0 1 21 8.7v9.8a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z"/><path d="M3 10h18"/>',
  star: '<path d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9l-5.2 2.8 1-5.9-4.3-4.1 5.9-.8z"/>',
  starFill: '<path d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9l-5.2 2.8 1-5.9-4.3-4.1 5.9-.8z" class="f"/>',
  radio: '<rect x="3" y="8" width="18" height="12" rx="2"/><path d="M7 8 17 3.5"/><circle cx="8.5" cy="14" r="2.5"/><path d="M14 12.5h4M14 15.5h4"/>',
  server: '<rect x="4" y="4" width="16" height="7" rx="1.5"/><rect x="4" y="13" width="16" height="7" rx="1.5"/><path d="M7.5 7.5h.2M7.5 16.5h.2M11 7.5h5M11 16.5h5"/>',
  folderFill: '<path d="M3 6.5A1.5 1.5 0 0 1 4.5 5h4.3l2 2.2h8.7A1.5 1.5 0 0 1 21 8.7v9.8a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z" class="f"/>',
  refresh: '<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3M19.5 4v4.5H15"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5v.2"/>',
  doc: '<rect x="5" y="3" width="14" height="18" rx="2"/><path d="M8.5 7.5h3M8.5 10.5h7M8 17l2.5-3 2 2 1.5-1.5 2 2.5"/>',
  seal: '<path d="M12 2.8l2.2 1.6 2.7-.2.8 2.6 2.3 1.4-.9 2.6.9 2.6-2.3 1.4-.8 2.6-2.7-.2L12 21.2l-2.2-1.6-2.7.2-.8-2.6L4 15.8l.9-2.6L4 10.6l2.3-1.4.8-2.6 2.7.2z"/><path d="M8.7 12.2 11 14.4l4.3-4.6"/>',
  wave: '<path d="M2 12h3M19 12h3M6 9v6M8.5 5v14M11 8v8M13.5 3v18M16 7v10M18.5 10v4"/>',
  lock: '<rect x="5" y="10.5" width="14" height="10" rx="2"/><path d="M8 10.5V7.5a4 4 0 0 1 8 0v3"/>',
  gauge: '<circle cx="12" cy="13" r="7"/><path d="M12 13V9.5M9.5 3.5h5M12 3.5V6M19.5 6l-1.5 1.5"/>',
  undo: '<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>',
  note: '<path d="M9 18.5V5.5l10-2v13" /><circle cx="6.5" cy="18.5" r="2.5"/><circle cx="16.5" cy="16.5" r="2.5"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  trash: '<path d="M4.5 6.5h15M9.5 6.5V4.5h5v2M6.5 6.5l1 13.5h9l1-13.5"/>',
  route: '<circle cx="6" cy="5" r="2"/><circle cx="18" cy="19" r="2"/><path d="M6 7v3a3 3 0 0 0 3 3h6a3 3 0 0 1 3 3v1"/>',
  device: '<rect x="6" y="2.5" width="12" height="19" rx="2"/><circle cx="12" cy="14.5" r="3.2"/><circle cx="12" cy="7" r="1"/>',
  queueAdd: '<path d="M3 6h12M3 12h12M3 18h7M18 14v7M14.5 17.5h7"/>',
  playNext: '<path d="M3 6h12M3 12h8M3 18h8M15 13v8l6-4z"/>',
  person: '<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>',
  album: '<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/>',
};

function icon(name, cls = '') {
  const p = ICON_PATHS[name] || '';
  // Las piezas marcadas con class="f" se rellenan (play, pausa...).
  const body = p.replace(/class="f"/g, 'fill="currentColor" stroke="none"');
  return `<svg class="i ${cls}" viewBox="0 0 24 24" aria-hidden="true">${body}</svg>`;
}
