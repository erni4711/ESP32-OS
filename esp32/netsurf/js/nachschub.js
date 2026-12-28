// Selten gebrauchte Schnittstellen. js/vorspann.js übersetzt diese Datei erst,
// wenn eine Seite eine davon anfasst (N.nachschub), so kosten sie sonst nichts.
(function (G, feldArt) {
  'use strict';
  const { document, URLSearchParams, DOMException, navigator, CSS, EventTarget, Event, setTimeout } = G;
  const ELEMENT = 1, TEXT = 3;

  // <form>-Daten; geht wie URLSearchParams als urlencoded auf den Weg
  class FormData extends URLSearchParams {
    constructor(f) {
      super();
      for (const e of f ? f.elements : []) {
        const k = e.name, a = e.nodeName === 'INPUT' ? feldArt(e) : '';
        if (!k || e.disabled || e.nodeName === 'BUTTON' || ['submit', 'button', 'reset', 'image', 'file'].includes(a) ||
          ((a === 'checkbox' || a === 'radio') && !e.checked)) continue;
        if (e.nodeName === 'SELECT' && e.multiple) { for (const o of e.options) if (o.selected) this.append(k, o.value); }
        else this.append(k, e.value);
      }
    }
  }

  const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xFFFFFFFF, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128 };
  class TreeWalker {
    constructor(w, was = -1, f = null) { this.root = this.currentNode = w; this.whatToShow = was; this.filter = f; }
    _art(n) {
      if (!(this.whatToShow >> (n.nodeType - 1) & 1)) return 3;
      return this.filter ? Number(this.filter.acceptNode ? this.filter.acceptNode(n) : this.filter(n)) : 1;
    }
    _reihe(n, weiter) { while (n && this._art(n) !== 1) n = n[weiter]; if (n) this.currentNode = n; return n; }
    nextNode() {
      for (let n = this.currentNode, tief = true; ;) {
        let k = tief ? n.firstChild : null;
        while (!k) { if (!n || n === this.root) return null; k = n.nextSibling; if (!k) n = n.parentNode; }
        const a = this._art(n = k);
        if (a === 1) return this.currentNode = n;
        tief = a !== 2;
      }
    }
    previousNode() {
      for (let n = this.currentNode; n && n !== this.root;) {
        const k = n.previousSibling;
        if (k) for (n = k; n.lastChild && this._art(n) !== 2;) n = n.lastChild; else n = n.parentNode;
        if (n && this._art(n) === 1) return this.currentNode = n;
      }
      return null;
    }
    parentNode() { return this.currentNode === this.root ? null : this._reihe(this.currentNode.parentNode, 'parentNode'); }
    firstChild() { return this._reihe(this.currentNode.firstChild, 'nextSibling'); }
    lastChild() { return this._reihe(this.currentNode.lastChild, 'previousSibling'); }
    nextSibling() { return this._reihe(this.currentNode.nextSibling, 'nextSibling'); }
    previousSibling() { return this._reihe(this.currentNode.previousSibling, 'previousSibling'); }
  }
  class NodeIterator extends TreeWalker {
    nextNode() {
      if (!this._an) { this._an = true; if (this._art(this.root) === 1) return this.root; }
      return super.nextNode();
    }
  }

  // Bereich: Anfang und Ende, HTML zerlegen, Text; keine Auswahl am Bildschirm
  const platz = (n) => { let i = 0; while ((n = n.previousSibling)) i++; return i; };
  class Range {
    constructor() { this.startContainer = this.endContainer = document; this.startOffset = this.endOffset = 0; }
    setStart(n, i) { this.startContainer = n; this.startOffset = i; }
    setEnd(n, i) { this.endContainer = n; this.endOffset = i; }
    setStartBefore(n) { this.setStart(n.parentNode, platz(n)); }
    setStartAfter(n) { this.setStart(n.parentNode, platz(n) + 1); }
    setEndBefore(n) { this.setEnd(n.parentNode, platz(n)); }
    setEndAfter(n) { this.setEnd(n.parentNode, platz(n) + 1); }
    selectNode(n) { this.setStartBefore(n); this.setEndAfter(n); }
    selectNodeContents(n) { this.setStart(n, 0); this.setEnd(n, n.nodeType === TEXT ? n.length : n.childNodes.length); }
    collapse(vorn) { if (vorn) this.setEnd(this.startContainer, this.startOffset); else this.setStart(this.endContainer, this.endOffset); }
    get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
    get commonAncestorContainer() { let a = this.startContainer; while (a && !a.contains(this.endContainer)) a = a.parentNode; return a; }
    cloneRange() { return Object.assign(new Range(), this); }
    detach() { }
    insertNode(n) { const c = this.startContainer; if (c.nodeType === ELEMENT) c.insertBefore(n, c.childNodes[this.startOffset] || null); else c.after(n); }
    createContextualFragment(h) {
      const f = document.createDocumentFragment(), d = document.createElement('div');
      d.innerHTML = h;
      f.append(...d.childNodes);
      return f;
    }
    _kinder() { const c = this.startContainer; return c === this.endContainer && c.nodeType !== TEXT ? c.childNodes.slice(this.startOffset, this.endOffset) : null; }
    deleteContents() { const k = this._kinder(), c = this.startContainer; if (k) k.forEach(n => c.removeChild(n)); else if (c === this.endContainer) c.data = c.data.slice(0, this.startOffset) + c.data.slice(this.endOffset); }
    toString() {
      const k = this._kinder(), c = this.startContainer;
      return k ? k.map(n => n.textContent).join('') : c === this.endContainer ? c.data.slice(this.startOffset, this.endOffset) : (this.commonAncestorContainer || c).textContent || '';
    }
    getBoundingClientRect() { const c = this.commonAncestorContainer; return ((c && (c.nodeType === ELEMENT ? c : c.parentElement)) || document.documentElement).getBoundingClientRect(); }
    getClientRects() { return [this.getBoundingClientRect()]; }
  }

  function structuredClone(wert) {
    const da = new Map();
    const k = (v) => {
      if (typeof v === 'function' || typeof v === 'symbol') throw new DOMException('Nicht kopierbar', 'DataCloneError');
      if (v === null || typeof v !== 'object') return v;
      if (da.has(v)) return da.get(v);
      const m = (x) => { da.set(v, x); return x; };
      if (v instanceof Date) return m(new Date(+v));
      if (v instanceof RegExp) return m(new RegExp(v.source, v.flags));
      if (v instanceof ArrayBuffer) return m(v.slice(0));
      if (ArrayBuffer.isView(v)) return m(new v.constructor(v));
      if (v instanceof Map) { const n = m(new Map()); v.forEach((w, s) => n.set(k(s), k(w))); return n; }
      if (v instanceof Set) { const n = m(new Set()); v.forEach(w => n.add(k(w))); return n; }
      const n = m(Array.isArray(v) ? [] : {});
      for (const s of Object.keys(v)) n[s] = k(v[s]);
      return n;
    };
    return k(wert);
  }

  // Intl im Kleinen: Zahlen und Daten auf Deutsch, Französisch, Italienisch, Englisch
  const NAMEN = {
    de: 'Januar Februar März April Mai Juni Juli August September Oktober November Dezember Sonntag Montag Dienstag Mittwoch Donnerstag Freitag Samstag',
    fr: 'janvier février mars avril mai juin juillet août septembre octobre novembre décembre dimanche lundi mardi mercredi jeudi vendredi samedi',
    it: 'gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre domenica lunedì martedì mercoledì giovedì venerdì sabato',
    en: 'January February March April May June July August September October November December Sunday Monday Tuesday Wednesday Thursday Friday Saturday',
  };
  const ort = (l) => String((Array.isArray(l) ? l[0] : l) || navigator.language || 'de');
  const zwei = (z) => String(z).padStart(2, '0');
  class Format {
    constructor(l, o) { this._l = ort(l); this._s = this._l.slice(0, 2); this._o = { ...o }; this.format = this.format.bind(this); }
    format(v) { return this.formatToParts(v).map(t => t.value).join(''); }
    resolvedOptions() { return { locale: this._l, numberingSystem: 'latn', ...this._o }; }
  }
  class NumberFormat extends Format {
    formatToParts(z) {
      const o = this._o, s = this._s, ch = /CH|LI/.test(this._l), geld = o.style === 'currency', proz = o.style === 'percent', aus = [];
      const t = (type, value) => { if (value) aus.push({ type, value }); };
      z = Number(z) * (proz ? 100 : 1);
      const min = o.minimumFractionDigits ?? (geld ? Math.min(2, o.maximumFractionDigits ?? 2) : 0), max = Math.max(min, o.maximumFractionDigits ?? (geld ? 2 : proz ? 0 : 3));
      let [g, b = ''] = Math.abs(z).toFixed(max).split('.');
      while (b.length > min && b.endsWith('0')) b = b.slice(0, -1);
      g = g.padStart(o.minimumIntegerDigits || 1, '0');
      if (o.useGrouping !== false) g = g.replace(/\B(?=(\d{3})+$)/g, ch ? '’' : s === 'en' ? ',' : s === 'fr' ? '\u00a0' : '.');
      const w = geld ? { EUR: '€', USD: '$', GBP: '£' }[o.currency] || o.currency : '', vorn = geld && (ch || s === 'en');
      if (z < 0) t('minusSign', '-');
      if (vorn) { t('currency', w); if (w.length > 1 || ch) t('literal', '\u00a0'); }
      t('integer', g);
      if (b) { t('decimal', ch || s === 'en' ? '.' : ','); t('fraction', b); }
      if (geld && !vorn) { t('literal', '\u00a0'); t('currency', w); }
      if (proz) t('percentSign', s === 'en' || ch ? '%' : '\u00a0%');
      return aus;
    }
  }
  class DateTimeFormat extends Format {
    constructor(l, o, tag = true, zeit = false) {
      super(l, o);
      const p = this._o, ds = p.dateStyle, ts = p.timeStyle;
      if (ds) { p.day = ds === 'full' || ds === 'long' ? 'numeric' : '2-digit'; p.month = ds === 'full' || ds === 'long' ? 'long' : '2-digit'; p.year = 'numeric'; if (ds === 'full') p.weekday = 'long'; }
      if (ts) { p.hour = p.minute = '2-digit'; if (ts !== 'short') p.second = '2-digit'; }
      if (!['weekday', 'year', 'month', 'day', 'hour', 'minute', 'second'].some(k => p[k])) {
        if (tag) p.day = p.month = p.year = 'numeric';
        if (zeit) p.hour = p.minute = p.second = '2-digit';
      }
    }
    formatToParts(d) {
      const o = this._o, s = this._s, us = s === 'en' && !/GB|CH|AU/.test(this._l), u = o.timeZone === 'UTC' ? 'getUTC' : 'get', aus = [];
      d = d === undefined ? new Date() : new Date(d);
      if (isNaN(d)) throw new RangeError('Invalid time value');
      const namen = (NAMEN[s] || NAMEN.en).split(' '), text = o.month === 'long' || o.month === 'short' || o.month === 'narrow';
      const kurz = (n, w) => w === 'long' ? n : w === 'narrow' ? n[0] : n.slice(0, s === 'de' && n.endsWith('tag') || n === 'Mittwoch' ? 2 : 3);
      const t = (type, value, davor) => { if (value === undefined) return; if (aus.length && davor) aus.push({ type: 'literal', value: davor }); aus.push({ type, value: String(value) }); };
      const breit = !text && (s === 'fr' || s === 'it' || (s === 'en' && !us)), z = (w, v) => w && (w === '2-digit' || breit ? zwei(v) : v);
      const tag = z(o.day, d[u + 'Date']()), monat = o.month && (text ? kurz(namen[d[u + 'Month']()], o.month) : z(o.month, d[u + 'Month']() + 1));
      const jahr = o.year && (o.year === '2-digit' ? zwei(d[u + 'FullYear']() % 100) : d[u + 'FullYear']());
      const st = d[u + 'Hours'](), zwoelf = o.hour12 ?? (o.hourCycle ? o.hourCycle < 'h2' : us);
      t('weekday', o.weekday && kurz(namen[12 + d[u + 'Day']()], o.weekday));
      const strich = text ? ' ' : s === 'de' || /CH/.test(this._l) ? '.' : '/', nachTag = s === 'fr' || s === 'it' ? ' ' : ', ';
      if (us) { t('month', monat, ', '); t('day', tag, monat ? strich : ', '); t('year', jahr, text ? (tag ? ', ' : ' ') : strich); }
      else { t('day', tag, nachTag); t('month', monat, tag ? (text && s === 'de' ? '. ' : strich) : nachTag); t('year', jahr, monat ? strich : nachTag); }
      t('hour', o.hour && (zwoelf ? st % 12 || 12 : zwei(st)), nachTag);
      t('minute', o.minute && zwei(d[u + 'Minutes']()), ':');
      t('second', o.second && zwei(d[u + 'Seconds']()), ':');
      if (o.hour && zwoelf) t('dayPeriod', st < 12 ? 'AM' : 'PM', ' ');
      return aus;
    }
    formatRange(a, b) { return this.format(a) + ' – ' + this.format(b); }
    resolvedOptions() {
      const v = new Date(), w = -new Date(v.getFullYear(), 0, 1).getTimezoneOffset() / 60;
      return { calendar: 'gregory', timeZone: w === 1 ? 'Europe/Zurich' : w === 0 ? 'UTC' : `Etc/GMT${w > 0 ? '-' : '+'}${Math.abs(w)}`, ...super.resolvedOptions() };
    }
  }
  class PluralRules extends Format { select(n) { return n === 1 || (n === 0 && this._s === 'fr') ? 'one' : 'other'; } }
  class Collator extends Format { compare(a, b) { return String(a).localeCompare(String(b)); } }
  class ListFormat extends Format {
    format(l) { l = [...l]; const e = l.pop(); return l.length ? `${l.join(', ')} ${{ de: 'und', fr: 'et', it: 'e' }[this._s] || 'and'} ${e}` : e || ''; }
  }
  const Intl = {};
  for (const K of [NumberFormat, DateTimeFormat, PluralRules, Collator, ListFormat]) {
    // auch ohne `new` erlaubt
    const f = function (l, o) { return new K(l, o); };
    f.prototype = K.prototype;
    f.supportedLocalesOf = (l) => [].concat(l || []);
    Intl[K.name] = f;
  }

  // Auswahl am Bildschirm: Skripte sehen immer eine leere
  const auswahl = {
    rangeCount: 0, isCollapsed: true, type: 'None', anchorNode: null, focusNode: null, anchorOffset: 0, focusOffset: 0,
    getRangeAt() { throw new DOMException('Keine Auswahl', 'IndexSizeError'); },
    removeAllRanges() { }, addRange() { }, removeRange() { }, empty() { }, collapse() { }, selectAllChildren() { },
    containsNode() { return false; }, toString() { return ''; },
  };

  // Tabellen, Formularprüfung, Bewegungen: Eigenschaften der Elemente, die
  // js/vorspann.js unter ihrem Namen weiterreicht
  const kinder = (e, ...namen) => [...e.children].filter(k => namen.includes(k.nodeName));
  const liste = (l) => Object.setPrototypeOf(l, G.NodeList.prototype);
  const zeilen = (t) => t.nodeName === 'TABLE' ? [...kinder(t, 'THEAD').flatMap(zeilen), ...[...t.children].flatMap(k => k.nodeName === 'TR' ? [k] : k.nodeName === 'TBODY' ? zeilen(k) : []), ...kinder(t, 'TFOOT').flatMap(zeilen)] : kinder(t, 'TR');
  const einbau = (p, l, i, art) => {
    const n = document.createElement(art), vor = i === undefined || i < 0 || i >= l.length ? null : l[i];
    (vor ? vor.parentNode : p).insertBefore(n, vor);
    return n;
  };
  const teil = (t, art, neu) => kinder(t, art)[0] || (neu ? t.appendChild(document.createElement(art)) : null);
  const mangel = (f) => {
    const w = f.value || '', a = feldArt(f), m = {};
    m.customError = !!f._fehler;
    m.valueMissing = f.required && (a === 'checkbox' || a === 'radio' ? !(a === 'radio' && f.form && f.name ? f.form.elements[f.name].value : f.checked) : !w);
    m.typeMismatch = !!w && ((a === 'email' && !/^[^\s@]+@[^\s@]+$/.test(w)) || (a === 'url' && !/^\w+:/.test(w)));
    const p = f.getAttribute('pattern');
    m.patternMismatch = !!(w && p && !new RegExp(`^(?:${p})$`).test(w));
    m.tooShort = !!w && w.length < (f.minLength || 0);
    m.valid = !Object.values(m).some(Boolean);
    return m;
  };
  const el = {
    get rows() { return this.nodeName === 'TEXTAREA' ? +this.getAttribute('rows') || 2 : liste(zeilen(this)); },
    get tBodies() { return liste(kinder(this, 'TBODY')); },
    get tHead() { return teil(this, 'THEAD'); },
    get tFoot() { return teil(this, 'TFOOT'); },
    get caption() { return teil(this, 'CAPTION'); },
    get cells() { return liste(kinder(this, 'TD', 'TH')); },
    get rowIndex() { return zeilen(this.closest('table')).indexOf(this); },
    get sectionRowIndex() { return kinder(this.parentNode, 'TR').indexOf(this); },
    get cellIndex() { return kinder(this.parentNode, 'TD', 'TH').indexOf(this); },
    createTHead() { return teil(this, 'THEAD') || this.insertBefore(document.createElement('thead'), this.firstChild); },
    createTBody() { return this.appendChild(document.createElement('tbody')); },
    createTFoot() { return teil(this, 'TFOOT', true); },
    insertRow(i) { return einbau(this.nodeName === 'TABLE' ? teil(this, 'TBODY', true) : this, zeilen(this), i, 'tr'); },
    deleteRow(i) { const l = zeilen(this); (i < 0 ? l[l.length - 1] : l[i]).remove(); },
    insertCell(i) { return einbau(this, kinder(this, 'TD', 'TH'), i, 'td'); },
    deleteCell(i) { const l = kinder(this, 'TD', 'TH'); (i < 0 ? l[l.length - 1] : l[i]).remove(); },
    get validity() { return mangel(this); },
    get validationMessage() { const m = mangel(this); return m.valid ? '' : this._fehler || 'Bitte prüfen'; },
    get willValidate() { return !this.disabled; },
    setCustomValidity(t) { Object.defineProperty(this, '_fehler', { value: String(t), configurable: true }); },
    checkValidity() {
      if (this.nodeName === 'FORM') return [...this.elements].map(f => f.checkValidity()).every(Boolean);
      return mangel(this).valid || (this.dispatchEvent(new Event('invalid', { cancelable: true })), false);
    },
    reportValidity() { return this.checkValidity(); },
    get labels() { return liste([...(this.id ? document.querySelectorAll(`label[for="${CSS.escape(this.id)}"]`) : []), ...[this.closest('label')].filter(Boolean)]); },
    isEqualNode(o) { return !!o && o.nodeType === this.nodeType && (this.nodeType === ELEMENT ? o.outerHTML === this.outerHTML : o.nodeValue === this.nodeValue); },
    // Eine Bewegung ist hier sofort am Ziel; ihr letztes Bild bleibt stehen,
    // wenn sie es verlangt
    animate(bilder, o) {
      const l = Array.isArray(bilder) ? bilder[bilder.length - 1] : Object.fromEntries(Object.entries(bilder || {}).map(([k, v]) => [k, Array.isArray(v) ? v[v.length - 1] : v]));
      const b = new EventTarget(), fertig = Promise.resolve(b);
      if (o && /forwards|both/.test(o.fill)) for (const [k, v] of Object.entries(l || {})) if (k !== 'offset' && k !== 'easing') this.style[k] = v;
      Object.assign(b, { playState: 'finished', currentTime: 0, finished: fertig, ready: fertig, effect: null, onfinish: null, play() { }, pause() { }, cancel() { }, finish() { }, reverse() { }, commitStyles() { }, updatePlaybackRate() { } });
      setTimeout(() => { const ev = new Event('finish'); b.dispatchEvent(ev); if (typeof b.onfinish === 'function') b.onfinish(ev); }, 0);
      return b;
    },
    play() { return Promise.reject(new DOMException('Ohne Abspieler', 'NotSupportedError')); },
  };

  // Was nur bestimmte Elemente haben, ist an allen anderen `undefined`
  const FELD = 'INPUT SELECT TEXTAREA BUTTON', TAB = 'TABLE', FUER = {
    rows: 'TABLE THEAD TBODY TFOOT TEXTAREA', tBodies: TAB, tHead: TAB, tFoot: TAB, caption: TAB, cells: 'TR', rowIndex: 'TR', sectionRowIndex: 'TR', cellIndex: 'TD TH',
    validity: FELD, validationMessage: FELD, willValidate: FELD, labels: FELD,
  };
  const teilVon = (k, e) => FUER[k] && !FUER[k].split(' ').includes(e.nodeName) ? undefined : Reflect.get(el, k, e);

  class TextEncoder {
    get encoding() { return 'utf-8'; }
    encode(t = '') { const b = unescape(encodeURIComponent(String(t).replace(/[\ud800-\udbff](?![\udc00-\udfff])|(^|[^\ud800-\udbff])[\udc00-\udfff]/g, '$1\ufffd'))); return Uint8Array.from(b, z => z.charCodeAt(0)); }
    encodeInto(t, z) { const b = this.encode(t).subarray(0, z.length); z.set(b); return { read: t.length, written: b.length }; }
  }
  class TextDecoder {
    constructor(art = 'utf-8') { this.encoding = String(art).toLowerCase().replace('utf8', 'utf-8'); }
    decode(q) {
      if (!q) return '';
      const b = ArrayBuffer.isView(q) ? new Uint8Array(q.buffer, q.byteOffset, q.byteLength) : new Uint8Array(q);
      let t = '', i = 0;
      if (this.encoding === 'utf-16le') { for (; i + 1 < b.length; i += 2) t += String.fromCharCode(b[i] | b[i + 1] << 8); return t; }
      if (this.encoding !== 'utf-8') { for (const z of b) t += String.fromCharCode(z); return t; }
      if (b[0] === 0xEF && b[1] === 0xBB && b[2] === 0xBF) i = 3;
      while (i < b.length) {
        const c = b[i++];
        let n = c < 0x80 ? 0 : c >= 0xC2 && c < 0xE0 ? 1 : c >= 0xE0 && c < 0xF0 ? 2 : c >= 0xF0 && c < 0xF5 ? 3 : -1, z = n > 0 ? c & 0x3F >> n : c;
        if (n < 0) { t += '\ufffd'; continue; }
        for (; n > 0 && (b[i] & 0xC0) === 0x80; n--) z = z << 6 | b[i++] & 0x3F;
        t += n || z > 0x10FFFF ? '\ufffd' : String.fromCodePoint(z);
      }
      return t;
    }
  }

  return {
    FormData, NodeFilter, TreeWalker, NodeIterator, Range, structuredClone, Intl, TextEncoder, TextDecoder, auswahl, el, teilVon,
    zahl: (z, l, o) => new NumberFormat(l, o).format(z),
    datum: (d, l, o, tag, zeit) => new DateTimeFormat(l, o, tag, zeit).format(d),
  };
})
