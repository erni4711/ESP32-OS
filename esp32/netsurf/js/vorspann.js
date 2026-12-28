// ESP32-OS, Browser (B7): DOM- und Web-Schicht für QuickJS-ng über den
// Grundfunktionen `__ns` (c/js_quickjs.c, libdom). Wird in jedem Dokument
// vor den Skripten der Seite ausgeführt.
(function () {
  'use strict';
  const N = globalThis.__ns;
  delete globalThis.__ns;
  const G = globalThis;
  const ELEMENT = 1, TEXT = 3, CDATA = 4, COMMENT = 8, DOCUMENT = 9, DOCTYPE = 10, FRAGMENT = 11;
  const HOERER = Symbol('hoerer');
  const ANGEMELDET = Symbol('angemeldet');
  const HANDLER = Symbol('handler');

  function melden(e) {
    N.protokoll('Fehler', (e && e.stack) ? `${e}\n${e.stack}` : String(e));
  }

  // ------------------------------------------------------------ Ereignisse
  // Hörer je Ziel: Map "typ|capture" → [{fn, once}]
  function hoererListe(ziel, typ, capture, anlegen) {
    let m = ziel[HOERER];
    if (!m) {
      if (!anlegen) return null;
      m = new Map();
      Object.defineProperty(ziel, HOERER, { value: m });
    }
    const k = `${typ}|${capture ? 1 : 0}`;
    let l = m.get(k);
    if (!l && anlegen) { l = []; m.set(k, l); }
    return l;
  }

  // „load“ der Bilder: NetSurf meldet es nicht, und Seiten zeigen manches Bild
  // erst danach. Es kommt darum bald nach dem Setzen von `src`, für Bilder im
  // HTML vor dem „load“ der Seite.
  const bilder = new Set();
  function bildDa(el) { bilder.delete(el); stellen(() => el.dispatchEvent(new Event('load')), 0, [], false); }

  // Bei libdom je (Knoten, Typ) einmal für beide Phasen anmelden; Hörer
  // am Fenster laufen über das Dokument (Ende des libdom-Pfads).
  function anmelden(ziel, typ) {
    if (ziel === G) ziel = document;
    if (!(ziel instanceof Node)) return;
    if (typ === 'load' && ziel.nodeName === 'IMG' && bereit !== 'complete') bilder.add(ziel);
    let s = ziel[ANGEMELDET];
    if (!s) { s = new Set(); Object.defineProperty(ziel, ANGEMELDET, { value: s }); }
    if (s.has(typ)) return;
    const a = N.anmelden(ziel, typ, true);
    const b = N.anmelden(ziel, typ, false);
    if (a && b) s.add(typ);
  }

  function aufrufen(ziel, liste, ev) {
    if (!liste) return;
    for (const h of liste.slice()) {
      if (h.once) {
        const i = liste.indexOf(h);
        if (i >= 0) liste.splice(i, 1);
      }
      try {
        if (typeof h.fn === 'function') h.fn.call(ziel, ev);
        else if (h.fn && typeof h.fn.handleEvent === 'function') h.fn.handleEvent(ev);
      } catch (e) { melden(e); }
      if (ev[STOPP_SOFORT]) break;
    }
  }

  function handlerAufrufen(ziel, ev) {
    const f = ziel[HANDLER] && ziel[HANDLER][ev.type];
    if (typeof f === 'function') {
      try {
        const r = f.call(ziel, ev);
        if (r === false) ev.preventDefault();
      } catch (e) { melden(e); }
    }
  }

  const STOPP_SOFORT = Symbol('stoppSofort');

  class EventTarget {
    // ohne „window.“ gerufen (addEventListener('load', …)) ist this
    // undefined – dann gilt das Fenster
    addEventListener(typ, fn, opt) {
      if (this == null) return EventTarget.prototype.addEventListener.call(G, typ, fn, opt);
      if (!fn) return;
      const capture = typeof opt === 'boolean' ? opt : !!(opt && opt.capture);
      const once = !!(opt && typeof opt === 'object' && opt.once);
      const l = hoererListe(this, String(typ), capture, true);
      if (l.some(h => h.fn === fn)) return;
      l.push({ fn, once });
      anmelden(this, String(typ));
    }
    removeEventListener(typ, fn, opt) {
      if (this == null) return EventTarget.prototype.removeEventListener.call(G, typ, fn, opt);
      const capture = typeof opt === 'boolean' ? opt : !!(opt && opt.capture);
      const l = hoererListe(this, String(typ), capture, false);
      if (!l) return;
      const i = l.findIndex(h => h.fn === fn);
      if (i >= 0) l.splice(i, 1);
    }
    dispatchEvent(ev) {
      if (this == null) return EventTarget.prototype.dispatchEvent.call(G, ev);
      if (!(ev instanceof Event) && !(ev instanceof NativesEreignis)) throw new TypeError('dispatchEvent: kein Event');
      if (this === G || !(this instanceof Node)) {
        ev.target = this; ev.currentTarget = this; ev.eventPhase = 2;
        aufrufen(this, hoererListe(this, ev.type, true, false), ev);
        if (!ev[STOPP_SOFORT]) aufrufen(this, hoererListe(this, ev.type, false, false), ev);
        if (!ev[STOPP_SOFORT]) handlerAufrufen(this, ev);
        ev.currentTarget = null; ev.eventPhase = 0;
        return !ev.defaultPrevented;
      }
      ev.target = this;
      const ok = N.ausloesen(this, ev.type, !!ev.bubbles, !!ev.cancelable, ev);
      if (!ok && ev.cancelable) ev.defaultPrevented = true;
      return ok;
    }
  }

  // Ereignisse, die ein Skript selbst baut
  class Event {
    constructor(typ, init) {
      init = init || {};
      this.type = String(typ);
      this.bubbles = !!init.bubbles;
      this.cancelable = !!init.cancelable;
      this.composed = !!init.composed;
      this.defaultPrevented = false;
      this.timeStamp = performance.now();
      this.isTrusted = false;
      this.target = null;
      this.currentTarget = null;
      this.eventPhase = 0;
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this[STOPP] = true; }
    stopImmediatePropagation() { this[STOPP] = true; this[STOPP_SOFORT] = true; }
    composedPath() { return []; }
  }
  const STOPP = Symbol('stopp');
  Event.NONE = 0; Event.CAPTURING_PHASE = 1; Event.AT_TARGET = 2; Event.BUBBLING_PHASE = 3;
  class CustomEvent extends Event {
    constructor(typ, init) { super(typ, init); this.detail = init && 'detail' in init ? init.detail : null; }
  }
  class UIEvent extends Event { constructor(t, i) { super(t, i); this.detail = (i && i.detail) || 0; this.view = (i && i.view) || null; } }
  class MouseEvent extends UIEvent {
    constructor(t, i) {
      super(t, i); i = i || {};
      for (const k of ['clientX', 'clientY', 'screenX', 'screenY', 'pageX', 'pageY', 'button', 'buttons']) this[k] = i[k] || 0;
      for (const k of ['ctrlKey', 'shiftKey', 'altKey', 'metaKey']) this[k] = !!i[k];
      this.relatedTarget = i.relatedTarget || null;
    }
  }
  class KeyboardEvent extends UIEvent {
    constructor(t, i) {
      super(t, i); i = i || {};
      this.key = i.key || ''; this.code = i.code || ''; this.repeat = !!i.repeat;
      for (const k of ['ctrlKey', 'shiftKey', 'altKey', 'metaKey']) this[k] = !!i[k];
    }
  }
  class FocusEvent extends UIEvent {}
  class InputEvent extends UIEvent { constructor(t, i) { super(t, i); this.data = (i && i.data) || null; this.inputType = (i && i.inputType) || ''; } }

  // Hülle eines libdom-Ereignisses (Klasse aus C, Prototyp von hier)
  class NativesEreignis {
    get type() { return N.ereignis(this, 0); }
    get target() { return N.ereignis(this, 1); }
    get srcElement() { return N.ereignis(this, 1); }
    get currentTarget() { return this[AKTUELL] !== undefined ? this[AKTUELL] : N.ereignis(this, 2); }
    get eventPhase() { return N.ereignis(this, 3); }
    get bubbles() { return N.ereignis(this, 4); }
    get cancelable() { return N.ereignis(this, 5); }
    get defaultPrevented() { return N.ereignis(this, 6); }
    get isTrusted() { return true; }
    get timeStamp() { return performance.now(); }
    stopPropagation() { this[STOPP] = true; N.ereignis(this, 7); }
    stopImmediatePropagation() { this[STOPP] = true; this[STOPP_SOFORT] = true; N.ereignis(this, 8); }
    preventDefault() { N.ereignis(this, 9); }
    composedPath() { const p = []; for (let n = this.target; n; n = n.parentNode) p.push(n); p.push(G); return p; }
  }
  const AKTUELL = Symbol('aktuell');
  G.__ns_ereignis_proto = () => NativesEreignis.prototype;

  // MutationObserver: meldet in einer Mikroaufgabe, was Skripte umbauen. Erst
  // der erste Beobachter legt sich vor N.baum und die anderen, ohne ihn kostet
  // es nichts. Was der Parser anhängt, kommt zusammen bei DOMContentLoaded.
  const beobachter = new Set();
  let geplant = false, davor = false;
  function umbau(type, target, mehr) {
    for (const b of beobachter) for (const [k, o] of b._z) {
      if (!o[type] || !(k === target || o.subtree && k.contains(target)) || (o.attributeFilter && mehr.attributeName && !o.attributeFilter.includes(mehr.attributeName))) continue;
      b._l.push({ type, target, addedNodes: nodeList([]), removedNodes: nodeList([]), previousSibling: null, nextSibling: null, attributeName: null, oldValue: null, ...mehr });
      break;
    }
    if (geplant || !beobachter.size) return;
    geplant = true;
    Promise.resolve().then(() => {
      geplant = false;
      for (const b of [...beobachter]) {
        const l = b.takeRecords();
        if (l.length) try { b._f.call(b, l, b); } catch (e) { melden(e); }
      }
    });
  }
  function davorLegen() {
    const { baum, attrSetzen, textSetzen, wertSetzen } = N, kinder = (n) => nodeList(N.kinder(n, false));
    davor = true;
    N.baum = (art, p, c, r) => {
      const neu = art === 2 ? [] : c.nodeType === FRAGMENT ? N.kinder(c, false) : [c], weg = art === 2 ? [c] : art === 3 ? [r] : [];
      baum(art, p, c, r);
      umbau('childList', p, { addedNodes: nodeList(neu), removedNodes: nodeList(weg) });
    };
    N.attrSetzen = (...a) => { const oldValue = N.attr(a[0], a[1]); attrSetzen(...a); umbau('attributes', a[0], { attributeName: a[1], oldValue }); };
    N.textSetzen = (n, t) => { const removedNodes = kinder(n); textSetzen(n, t); umbau('childList', n, { addedNodes: kinder(n), removedNodes }); };
    N.wertSetzen = (n, t) => { const oldValue = N.wert(n); wertSetzen(n, t); umbau('characterData', n, { oldValue }); };
  }
  class MutationObserver {
    constructor(f) { this._f = f; this._z = new Map(); this._l = []; }
    observe(ziel, o) {
      this._z.set(ziel, { attributes: !!(o.attributeFilter || o.attributeOldValue), characterData: !!o.characterDataOldValue, ...o });
      beobachter.add(this);
      if (!davor) davorLegen();
    }
    disconnect() { this._z.clear(); this._l = []; beobachter.delete(this); }
    takeRecords() { return this._l.splice(0); }
  }

  // Eigene Felder des Skript-Ereignisses (detail, key …) aufs native übertragen
  G.__ns_neues_ereignis = (nativ, eigen) => {
    if (!eigen || typeof eigen !== 'object') return;
    for (const k of Object.keys(eigen)) {
      if (['type', 'bubbles', 'cancelable', 'target', 'currentTarget', 'eventPhase', 'defaultPrevented', 'isTrusted', 'timeStamp'].includes(k)) continue;
      try { Object.defineProperty(nativ, k, { value: eigen[k], configurable: true, writable: true }); } catch (e) { melden(e); }
    }
  };

  // Fenster als Ende des Ereignispfads (libdom endet am Dokument)
  function fensterAufrufen(ev, phase) {
    const skript = ev instanceof Event;
    const alt = skript ? ev.currentTarget : ev[AKTUELL];
    if (skript) ev.currentTarget = G; else ev[AKTUELL] = G;
    if (phase === 1 || phase === 2) aufrufen(G, hoererListe(G, ev.type, true, false), ev);
    if (phase === 2 || phase === 3) {
      if (!ev[STOPP_SOFORT]) aufrufen(G, hoererListe(G, ev.type, false, false), ev);
      if (!ev[STOPP_SOFORT]) handlerAufrufen(G, ev);
    }
    if (skript) ev.currentTarget = alt; else ev[AKTUELL] = alt;
  }

  // Von C (libdom-Hörer) je Knoten und Phase gerufen. libdom führt das
  // Ziel selbst auch im Fang- und Sprudelpfad (Phase 1 und 3) und ruft es
  // in Phase 2 je Anmeldung; ausserdem sprudelt libdom auch Ereignisse mit
  // bubbles = false. Hier wird das auf die DOM-Regeln gebracht.
  const AM_ZIEL = Symbol('amZiel');
  let getippt = -1e4;
  G.__ns_feuern = (knoten, ev, phase) => {
    if (ev.type === 'click') getippt = performance.now();
    if (knoten === ev.target) {
      if (phase !== 2 || ev[AM_ZIEL]) return;
      Object.defineProperty(ev, AM_ZIEL, { value: true });
      if (knoten instanceof Document) fensterAufrufen(ev, 1);
      if (ev[STOPP]) return;
      aufrufen(knoten, hoererListe(knoten, ev.type, true, false), ev);
      if (!ev[STOPP_SOFORT]) aufrufen(knoten, hoererListe(knoten, ev.type, false, false), ev);
      if (!ev[STOPP_SOFORT]) handlerAufrufen(knoten, ev);
      if (knoten instanceof Document && ev.bubbles && !ev[STOPP]) fensterAufrufen(ev, 3);
      return;
    }
    if (phase === 1) {
      if (knoten instanceof Document) fensterAufrufen(ev, 1);
      if (!ev[STOPP]) aufrufen(knoten, hoererListe(knoten, ev.type, true, false), ev);
    } else if (phase === 3 && ev.bubbles) {
      aufrufen(knoten, hoererListe(knoten, ev.type, false, false), ev);
      if (!ev[STOPP_SOFORT]) handlerAufrufen(knoten, ev);
      if (knoten instanceof Document && !ev[STOPP]) fensterAufrufen(ev, 3);
    }
  };

  // on<typ>-Eigenschaften
  const ON = ['click', 'dblclick', 'mousedown', 'mouseup', 'mouseover', 'mouseout', 'mousemove', 'mouseenter', 'mouseleave',
    'keydown', 'keyup', 'keypress', 'input', 'change', 'submit', 'reset', 'focus', 'blur', 'load', 'error', 'scroll', 'resize',
    'touchstart', 'touchend', 'touchmove', 'pointerdown', 'pointerup', 'pointermove', 'select', 'contextmenu', 'wheel', 'popstate'];
  function onDefinieren(proto) {
    for (const typ of ON) {
      Object.defineProperty(proto, 'on' + typ, {
        configurable: true,
        get() { return (this[HANDLER] && this[HANDLER][typ]) || null; },
        set(f) {
          if (!this[HANDLER]) Object.defineProperty(this, HANDLER, { value: Object.create(null) });
          this[HANDLER][typ] = typeof f === 'function' ? f : null;
          anmelden(this, typ);
        },
      });
    }
  }

  // ------------------------------------------------------------ Selektoren
  // Unterstützt: * typ #id .klasse [a] [a=w] [a~=w] [a|=w] [a^=w] [a$=w]
  // [a*=w] :first-child :last-child :only-child :nth-child() :nth-last-child()
  // :first-of-type :last-of-type :only-of-type :not() :is() :where() :has()
  // :checked :disabled :enabled :empty :root :scope, Kombinatoren " " > + ~ und Listen mit ",".
  const selCache = new Map();
  // Gültig, aber hier nie erfüllt. Alles andere Unbekannte ist ein Fehler, wie
  // im Standard: jQuery wertet :visible, :first, :eq() … dann selbst aus.
  const NIE = new Set(('hover focus active visited focus-within focus-visible target lang dir indeterminate required optional read-only read-write ' +
    'valid invalid in-range out-of-range placeholder-shown default defined autofill -webkit-autofill fullscreen modal open popover-open host host-context ' +
    'user-valid user-invalid playing paused target-within before after first-line first-letter').split(' '));
  const KENNT = new Set(('not is where has first-child last-child only-child first-of-type last-of-type only-of-type nth-child nth-last-child ' +
    'nth-of-type nth-last-of-type checked disabled enabled empty root scope link any-link').split(' '));
  function selParsen(text) {
    let c = selCache.get(text);
    if (c) return c;
    let i = 0;
    const s = text.trim();
    const liste = [];
    function leer() { while (i < s.length && /\s/.test(s[i])) i++; }
    function name() {
      let n = '';
      while (i < s.length && /[\w\- -￿\\]/.test(s[i])) {
        if (s[i] === '\\') { n += s[i + 1]; i += 2; } else n += s[i++];
      }
      return n;
    }
    function wert() {
      leer();
      if (s[i] === '"' || s[i] === "'") {
        const q = s[i++];
        let w = '';
        while (i < s.length && s[i] !== q) { if (s[i] === '\\') i++; w += s[i++]; }
        i++;
        return w;
      }
      return name();
    }
    function nth(arg) {
      arg = arg.replace(/\s+/g, '').toLowerCase();
      if (arg === 'odd') return [2, 1];
      if (arg === 'even') return [2, 0];
      const m = /^([+-]?\d*)n([+-]\d+)?$/.exec(arg);
      if (m) return [m[1] === '' || m[1] === '+' ? 1 : m[1] === '-' ? -1 : +m[1], m[2] ? +m[2] : 0];
      return [0, +arg];
    }
    function einfach() {
      const t = { tag: null, id: null, klassen: [], attr: [], pseudo: [] };
      let irgendwas = false;
      for (;;) {
        if (s[i] === '*') { i++; irgendwas = true; continue; }
        if (s[i] === '#') { i++; t.id = name(); irgendwas = true; continue; }
        if (s[i] === '.') { i++; t.klassen.push(name()); irgendwas = true; continue; }
        if (s[i] === '[') {
          i++; leer();
          const a = name().toLowerCase();
          leer();
          let op = null, w = null;
          if (s[i] === ']') { i++; } else {
            op = s[i] === '=' ? '=' : s.substr(i, 2);
            i += op.length;
            w = wert();
            leer();
            if (/[is]/i.test(s[i]) && s[i + 1] === ']') i++;
            if (s[i] === ']') i++;
          }
          t.attr.push([a, op, w]);
          irgendwas = true;
          continue;
        }
        if (s[i] === ':') {
          i++;
          const teil = s[i] === ':';
          if (teil) i++;
          const p = name().toLowerCase();
          if (!teil && !NIE.has(p) && !KENNT.has(p)) throw new SyntaxError(`Selektor nicht verstanden: ${text}`);
          let arg = null;
          if (s[i] === '(') {
            let tiefe = 1, a = '';
            i++;
            while (i < s.length && tiefe > 0) {
              if (s[i] === '(') tiefe++;
              if (s[i] === ')') { tiefe--; if (tiefe === 0) break; }
              a += s[i++];
            }
            i++;
            arg = a;
          }
          if (teil) t.pseudo.push(['', null]);
          else if (p === 'not' || p === 'is' || p === 'where') t.pseudo.push([p, selParsen(arg)]);
          else if (p === 'has') t.pseudo.push([p, selParsen(arg.replace(/(^|,)\s*(?=[>+~])/g, '$1:scope'))]);
          else if (p.startsWith('nth')) t.pseudo.push([p, nth(arg)]);
          else t.pseudo.push([p, arg]);
          irgendwas = true;
          continue;
        }
        if (i < s.length && /[\w\- -￿]/.test(s[i])) { t.tag = name().toUpperCase(); irgendwas = true; continue; }
        break;
      }
      if (!irgendwas) throw new SyntaxError(`Selektor nicht verstanden: ${text}`);
      return t;
    }
    for (;;) {
      leer();
      const kette = [{ komb: null, t: einfach() }];
      for (;;) {
        const vor = i;
        leer();
        if (i >= s.length || s[i] === ',') break;
        let komb = ' ';
        if ('>+~'.includes(s[i])) { komb = s[i++]; leer(); } else if (i === vor) break;
        kette.push({ komb, t: einfach() });
      }
      liste.push(kette);
      leer();
      if (s[i] === ',') { i++; continue; }
      if (i < s.length) throw new SyntaxError(`Selektor nicht verstanden: ${text}`);
      break;
    }
    selCache.set(text, liste);
    return liste;
  }

  function geschwisterIndex(el, gleicherTyp, vonHinten) {
    let n = 1;
    for (let x = vonHinten ? el.nextSibling : el.previousSibling; x; x = vonHinten ? x.nextSibling : x.previousSibling)
      if (x.nodeType === ELEMENT && (!gleicherTyp || x.nodeName === el.nodeName)) n++;
    return n;
  }
  function passtNth([a, b], i) { return a === 0 ? i === b : (i - b) / a >= 0 && (i - b) % a === 0; }

  function passtEinfach(el, t) {
    if (t.tag && t.tag !== '*' && el.nodeName !== t.tag) return false;
    if (t.id && el.getAttribute('id') !== t.id) return false;
    if (t.klassen.length) {
      const k = (el.getAttribute('class') || '').split(/\s+/);
      for (const c of t.klassen) if (!k.includes(c)) return false;
    }
    for (const [a, op, w] of t.attr) {
      const v = el.getAttribute(a);
      if (v === null) return false;
      if (op === null) continue;
      if (op === '=' && v !== w) return false;
      if (op === '~=' && !v.split(/\s+/).includes(w)) return false;
      if (op === '|=' && v !== w && !v.startsWith(w + '-')) return false;
      if (op === '^=' && !(w && v.startsWith(w))) return false;
      if (op === '$=' && !(w && v.endsWith(w))) return false;
      if (op === '*=' && !(w && v.includes(w))) return false;
    }
    for (const [p, arg] of t.pseudo) {
      switch (p) {
        case 'not': if (passtListe(el, arg)) return false; break;
        case 'is': case 'where': if (!passtListe(el, arg)) return false; break;
        case 'first-child': if (el.previousElementSibling) return false; break;
        case 'last-child': if (el.nextElementSibling) return false; break;
        case 'only-child': if (el.previousElementSibling || el.nextElementSibling) return false; break;
        case 'first-of-type': if (geschwisterIndex(el, true, false) !== 1) return false; break;
        case 'last-of-type': if (geschwisterIndex(el, true, true) !== 1) return false; break;
        case 'nth-child': if (!passtNth(arg, geschwisterIndex(el, false, false))) return false; break;
        case 'nth-last-child': if (!passtNth(arg, geschwisterIndex(el, false, true))) return false; break;
        case 'nth-of-type': if (!passtNth(arg, geschwisterIndex(el, true, false))) return false; break;
        case 'nth-last-of-type': if (!passtNth(arg, geschwisterIndex(el, true, true))) return false; break;
        case 'only-of-type': if (geschwisterIndex(el, true, false) !== 1 || geschwisterIndex(el, true, true) !== 1) return false; break;
        case 'scope': if (el !== bezug) return false; break;
        case 'has': if (!enthaelt(el, arg)) return false; break;
        case 'checked': if (el.getAttribute('checked') === null && el.getAttribute('selected') === null) return false; break;
        case 'disabled': if (el.getAttribute('disabled') === null) return false; break;
        case 'enabled': if (el.getAttribute('disabled') !== null) return false; break;
        case 'empty': if (el.firstChild) return false; break;
        case 'root': if (el.parentNode !== document) return false; break;
        case 'link': case 'any-link': if (el.nodeName !== 'A' || el.getAttribute('href') === null) return false; break;
        default: return false;
      }
    }
    return true;
  }

  function passtKette(el, kette, k) {
    if (!passtEinfach(el, kette[k].t)) return false;
    if (k === 0) return true;
    const komb = kette[k].komb;
    if (komb === '>') { const p = el.parentNode; return !!p && p.nodeType === ELEMENT && passtKette(p, kette, k - 1); }
    if (komb === '+') { const p = el.previousElementSibling; return !!p && passtKette(p, kette, k - 1); }
    if (komb === '~') { for (let p = el.previousElementSibling; p; p = p.previousElementSibling) if (passtKette(p, kette, k - 1)) return true; return false; }
    for (let p = el.parentNode; p && p.nodeType === ELEMENT; p = p.parentNode) if (passtKette(p, kette, k - 1)) return true;
    return false;
  }
  function passtListe(el, liste) { return liste.some(kette => passtKette(el, kette, kette.length - 1)); }
  // :scope beim Prüfen; :has() sucht in el und bei + und ~ auch dahinter
  let bezug = null;
  function mitBezug(b, f) { const alt = bezug; bezug = b; try { return f(); } finally { bezug = alt; } }
  function enthaelt(el, liste) {
    return mitBezug(el, () => {
      const in_ = (x) => { for (let c = x.firstElementChild; c; c = c.nextElementSibling) if (passtListe(c, liste) || in_(c)) return true; return false; };
      if (in_(el)) return true;
      if (liste.some(k => k.some(g => g.komb === '+' || g.komb === '~')))
        for (let n = el.nextElementSibling; n; n = n.nextElementSibling) if (passtListe(n, liste) || in_(n)) return true;
      return false;
    });
  }

  // Was N.suchen von einem Selektor prüfen kann: je Kette vom letzten Glied
  // Name, id, Klassen und das erste Attribut. `genau`: Mehr steht nicht darin.
  function vorauswahl(liste) {
    if (liste.length > 16) return { genau: false, f: ['', '', '', ''] };
    let genau = true;
    const f = [];
    for (const kette of liste) {
      const t = kette[kette.length - 1].t;
      f.push(t.tag && t.tag !== '*' ? t.tag : '', t.id || '', t.klassen.join(' '), t.attr.length ? t.attr[0][0] : '');
      if (kette.length > 1 || t.pseudo.length || t.klassen.length > 8 || t.attr.length > 1 || t.attr.length && t.attr[0][1] !== null) genau = false;
    }
    return { genau, f };
  }
  function abfragen(wurzel, sel, alle) { return mitBezug(wurzel.nodeType === ELEMENT ? wurzel : document.documentElement, () => suchen(wurzel, sel, alle)); }
  function suchen(wurzel, sel, alle) {
    const liste = selParsen(String(sel)), { genau, f } = liste.wahl ??= vorauswahl(liste);
    if (genau) { const r = N.suchen(wurzel, null, f, alle ? 0 : 1); return alle ? r : r.length ? r[0] : null; }
    const r = [];
    for (let nach = null, n = alle ? 0 : 8; ; n *= 4) {
      const da = N.suchen(wurzel, nach, f, n);
      for (const el of da) if (passtListe(el, liste)) { if (!alle) return el; r.push(el); }
      if (alle || da.length < n) return alle ? r : null;
      nach = da[n - 1];
    }
  }

  // ------------------------------------------------------------ Serialisieren
  const LEER = new Set(['AREA', 'BASE', 'BR', 'COL', 'EMBED', 'HR', 'IMG', 'INPUT', 'LINK', 'META', 'PARAM', 'SOURCE', 'TRACK', 'WBR']);
  const ROH = new Set(['SCRIPT', 'STYLE', 'XMP', 'IFRAME', 'NOEMBED', 'NOFRAMES', 'PLAINTEXT', 'NOSCRIPT']);
  const esc = (t, attr) => t.replace(/&/g, '&amp;').replace(/ /g, '&nbsp;')
    .replace(attr ? /"/g : /</g, attr ? '&quot;' : '&lt;').replace(attr ? /\u0000/g : />/g, attr ? '' : '&gt;');
  function serialisieren(n, eltern) {
    switch (n.nodeType) {
      case ELEMENT: {
        const tag = n.nodeName.toLowerCase();
        let s = '<' + tag;
        for (const [k, v] of N.attrs(n)) s += ` ${k}="${esc(v, true)}"`;
        s += '>';
        if (LEER.has(n.nodeName)) return s;
        for (let c = n.firstChild; c; c = c.nextSibling) s += serialisieren(c, n);
        return s + `</${tag}>`;
      }
      case TEXT: case CDATA: {
        const t = n.nodeValue || '';
        return eltern && ROH.has(eltern.nodeName) ? t : esc(t, false);
      }
      case COMMENT: return `<!--${n.nodeValue || ''}-->`;
      case DOCTYPE: return `<!DOCTYPE ${n.nodeName}>`;
      default: { let s = ''; for (let c = n.firstChild; c; c = c.nextSibling) s += serialisieren(c, n); return s; }
    }
  }

  // ------------------------------------------------------------ Knoten
  function knotenAus(x) {
    return x instanceof Node ? x : document.createTextNode(String(x));
  }

  class NodeList extends Array {
    item(i) { return this[i] ?? null; }
  }
  // (eine frische Liste, die sonst niemand hat)
  const LISTE = NodeList.prototype, vererben = Object.setPrototypeOf;
  function nodeList(a) { return vererben(a, LISTE); }

  class Node extends EventTarget {
    get nodeType() { return N.typ(this); }
    get nodeName() { return N.name(this); }
    get nodeValue() { return N.wert(this); }
    set nodeValue(v) { N.wertSetzen(this, v === null ? '' : String(v)); }
    get textContent() { const t = this.nodeType; return t === DOCUMENT || t === DOCTYPE ? null : N.text(this); }
    set textContent(v) { N.textSetzen(this, v === null || v === undefined ? '' : String(v)); }
    get parentNode() { return N.nachbar(this, 0); }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === ELEMENT ? p : null; }
    get firstChild() { return N.nachbar(this, 1); }
    get lastChild() { return N.nachbar(this, 2); }
    get nextSibling() { return N.nachbar(this, 3); }
    get previousSibling() { return N.nachbar(this, 4); }
    get childNodes() { return nodeList(N.kinder(this, false)); }
    get ownerDocument() {
      if (this instanceof Document) return null;
      // nur wenn es Dokumente neben der Seite gibt, danach suchen
      const w = nebenher ? this.getRootNode() : null;
      return w instanceof Document ? w : document;
    }
    get isConnected() { for (let n = this; n; n = n.parentNode) if (n.nodeType === DOCUMENT) return true; return false; }
    hasChildNodes() { return this.firstChild !== null; }
    appendChild(c) { N.baum(0, this, c); return c; }
    insertBefore(c, ref) { if (ref) N.baum(1, this, c, ref); else N.baum(0, this, c); return c; }
    removeChild(c) { N.baum(2, this, c); return c; }
    replaceChild(neu, alt) { N.baum(3, this, neu, alt); return alt; }
    cloneNode(tief) { return N.klonen(this, !!tief); }
    contains(o) { for (; o; o = o.parentNode) if (o === this) return true; return false; }
    isSameNode(o) { return o === this; }
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; }
    // 1 getrennt, 2 davor, 4 dahinter, 8 enthält mich, 16 in mir
    compareDocumentPosition(o) {
      if (o === this) return 0;
      const weg = (n) => { const w = []; for (; n; n = n.parentNode) w.unshift(n); return w; };
      const a = weg(this), b = weg(o);
      if (a[0] !== b[0]) return 37;
      let i = 1;
      while (i < a.length && i < b.length && a[i] === b[i]) i++;
      if (i === a.length) return 20;
      if (i === b.length) return 10;
      for (let n = a[i]; n; n = n.nextSibling) if (n === b[i]) return 4;
      return 2;
    }
    // benachbarte Textknoten zusammenlegen, leere entfernen (rekursiv)
    normalize() {
      let k = this.firstChild;
      while (k) {
        const n = k.nextSibling;
        if (k.nodeType === TEXT) {
          if (k.data === '') { this.removeChild(k); k = n; continue; }
          let m = n;
          while (m && m.nodeType === TEXT) { const w = m.nextSibling; k.data += m.data; this.removeChild(m); m = w; }
          k = m;
          continue;
        }
        if (k.nodeType === ELEMENT) k.normalize();
        k = n;
      }
    }
  }
  Node.ELEMENT_NODE = ELEMENT; Node.TEXT_NODE = TEXT; Node.COMMENT_NODE = COMMENT;
  Node.DOCUMENT_NODE = DOCUMENT; Node.DOCUMENT_FRAGMENT_NODE = FRAGMENT; Node.DOCUMENT_TYPE_NODE = DOCTYPE;

  // ParentNode/ChildNode-Ergänzungen
  const Eltern = {
    get children() { return nodeList(N.kinder(this, true)); },
    get childElementCount() { return this.children.length; },
    get firstElementChild() { return N.nachbar(this, 5); },
    get lastElementChild() { return N.nachbar(this, 6); },
    append(...x) { for (const n of x) this.appendChild(knotenAus(n)); },
    prepend(...x) { const f = this.firstChild; for (const n of x) this.insertBefore(knotenAus(n), f); },
    replaceChildren(...x) { while (this.firstChild) this.removeChild(this.firstChild); this.append(...x); },
    querySelector(s) { return abfragen(this, s, false); },
    querySelectorAll(s) { return nodeList(abfragen(this, s, true)); },
    getElementsByTagName(t) { t = String(t).toUpperCase(); return nodeList(N.suchen(this, null, [t === '*' ? '' : t, '', '', ''], 0)); },
    getElementsByClassName(k) { const ks = String(k).trim().split(/\s+/).join(' '); return nodeList(ks ? N.suchen(this, null, ['', '', ks, ''], 0) : []); },
  };
  const Kind = {
    get nextElementSibling() { return N.nachbar(this, 7); },
    get previousElementSibling() { return N.nachbar(this, 8); },
    remove() { const p = this.parentNode; if (p) p.removeChild(this); },
    before(...x) { const p = this.parentNode; if (p) for (const n of x) p.insertBefore(knotenAus(n), this); },
    after(...x) { const p = this.parentNode; if (!p) return; const r = this.nextSibling; for (const n of x) p.insertBefore(knotenAus(n), r); },
    replaceWith(...x) { const p = this.parentNode; if (!p) return; const r = this.nextSibling; p.removeChild(this); for (const n of x) p.insertBefore(knotenAus(n), r); },
  };
  function mischen(ziel, quelle) { Object.defineProperties(ziel, Object.getOwnPropertyDescriptors(quelle)); }

  class CharacterData extends Node {
    get data() { return this.nodeValue; }
    set data(v) { this.nodeValue = v; }
    get length() { return (this.nodeValue || '').length; }
    appendData(d) { this.data += d; }
  }
  class Text extends CharacterData {
    get wholeText() { return this.data; }
    splitText(o) { const d = this.data; this.data = d.slice(0, o); const t = document.createTextNode(d.slice(o)); this.after(t); return t; }
  }
  class Comment extends CharacterData {}
  mischen(CharacterData.prototype, Kind);

  // DOMTokenList über ein Attribut
  class DOMTokenList {
    constructor(el, attr) { this._el = el; this._a = attr; }
    _liste() { return (this._el.getAttribute(this._a) || '').split(/\s+/).filter(Boolean); }
    _setzen(l) { this._el.setAttribute(this._a, l.join(' ')); }
    get length() { return this._liste().length; }
    get value() { return this._el.getAttribute(this._a) || ''; }
    item(i) { return this._liste()[i] ?? null; }
    contains(t) { return this._liste().includes(t); }
    add(...t) { const l = this._liste(); for (const x of t) if (!l.includes(x)) l.push(x); this._setzen(l); }
    remove(...t) { this._setzen(this._liste().filter(x => !t.includes(x))); }
    toggle(t, erzwingen) {
      const da = this.contains(t);
      const soll = erzwingen === undefined ? !da : !!erzwingen;
      if (soll && !da) this.add(t); else if (!soll && da) this.remove(t);
      return soll;
    }
    replace(a, b) { const l = this._liste(); const i = l.indexOf(a); if (i < 0) return false; l[i] = b; this._setzen(l); return true; }
    forEach(f, t) { this._liste().forEach(f, t); }
    [Symbol.iterator]() { return this._liste()[Symbol.iterator](); }
    toString() { return this.value; }
  }

  // style: Deklarationen des style-Attributs
  const zuKebab = n => n.startsWith('--') ? n : n.replace(/[A-Z]/g, m => '-' + m.toLowerCase()).replace(/^(webkit|moz|ms)-/, '-$1-');
  function stilLesen(el) {
    const m = new Map();
    let s = '';
    for (const d of (el.getAttribute('style') || '').split(';')) {
      s = s ? s + ';' + d : d;
      // „;“ in einer Zeichenkette oder Klammer (data:…;base64) trennt nicht
      const o = s.replace(/"[^"]*"|'[^']*'/g, '');
      if (/["']/.test(o) || o.split('(').length > o.split(')').length) continue;
      const i = s.indexOf(':');
      if (i > 0) m.set(s.slice(0, i).trim().toLowerCase(), s.slice(i + 1).trim());
      s = '';
    }
    return m;
  }
  function stilSchreiben(el, m) {
    el.setAttribute('style', [...m].map(([k, v]) => `${k}: ${v};`).join(' '));
  }
  function stilObjekt(el) {
    const ziel = {
      getPropertyValue(n) { return (stilLesen(el).get(zuKebab(n)) || '').replace(/\s*!important$/i, ''); },
      getPropertyPriority(n) { return /!important$/i.test(stilLesen(el).get(zuKebab(n))) ? 'important' : ''; },
      setProperty(n, v, vorrang) { const m = stilLesen(el); const k = zuKebab(n); if (v === null || v === '') m.delete(k); else m.set(k, v + (vorrang ? ' !important' : '')); stilSchreiben(el, m); },
      removeProperty(n) { const m = stilLesen(el); const k = zuKebab(n); const alt = m.get(k) || ''; m.delete(k); stilSchreiben(el, m); return alt; },
      get cssText() { return el.getAttribute('style') || ''; },
      set cssText(t) { el.setAttribute('style', String(t)); },
      get length() { return stilLesen(el).size; },
      item(i) { return [...stilLesen(el).keys()][i] || ''; },
    };
    return new Proxy(ziel, {
      get(t, k) { return k in t || typeof k === 'symbol' ? t[k] : t.getPropertyValue(k); },
      set(t, k, v) { if (k === 'cssText') t.cssText = v; else t.setProperty(k, v); return true; },
    });
  }
  function datasetObjekt(el) {
    const zuAttr = k => 'data-' + k.replace(/[A-Z]/g, m => '-' + m.toLowerCase());
    return new Proxy({}, {
      get(_, k) { if (typeof k !== 'string') return undefined; const v = el.getAttribute(zuAttr(k)); return v === null ? undefined : v; },
      set(_, k, v) { el.setAttribute(zuAttr(String(k)), String(v)); return true; },
      deleteProperty(_, k) { el.removeAttribute(zuAttr(String(k))); return true; },
      has(_, k) { return el.getAttribute(zuAttr(String(k))) !== null; },
      ownKeys() { return N.attrs(el).map(([k]) => k).filter(k => k.startsWith('data-')).map(k => k.slice(5).replace(/-([a-z])/g, (m, c) => c.toUpperCase())); },
      getOwnPropertyDescriptor(_, k) { const v = el.getAttribute(zuAttr(String(k))); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
    });
  }

  function rechteck(x, y, w, h) {
    return { x, y, width: w, height: h, top: y, left: x, right: x + w, bottom: y + h, toJSON() { return { x, y, width: w, height: h, top: y, left: x, right: x + w, bottom: y + h }; } };
  }
  class Element extends Node {
    get tagName() { return this.nodeName; }
    get localName() { return this.nodeName.toLowerCase(); }
    get namespaceURI() { return 'http://www.w3.org/1999/xhtml'; }
    getAttribute(n) { return N.attr(this, String(n).toLowerCase()); }
    setAttribute(n, v) {
      n = String(n).toLowerCase();
      N.attrSetzen(this, n, String(v));
      if (n === 'src' && this.nodeName === 'IMG') bildDa(this);
    }
    setAttributeNS(raum, n, v) { this.setAttribute(n, v); }
    getAttributeNS(raum, n) { return this.getAttribute(n); }
    hasAttributeNS(raum, n) { return this.hasAttribute(n); }
    removeAttributeNS(raum, n) { this.removeAttribute(n); }
    getAttributeNode(n) { const v = this.getAttribute(n); return v === null ? null : { name: n, nodeName: n, value: v, specified: true }; }
    webkitMatchesSelector(s) { return this.matches(s); }
    checkVisibility() { return angezeigt(this); }
    get clientTop() { return 0; }
    get clientLeft() { return 0; }
    get prefix() { return null; }
    get shadowRoot() { return null; }
    getAnimations() { return []; }
    scrollTo() { }
    scrollBy() { }
    scroll() { }
    setPointerCapture() { }
    releasePointerCapture() { }
    hasPointerCapture() { return false; }
    removeAttribute(n) { N.attrSetzen(this, String(n).toLowerCase()); }
    hasAttribute(n) { return this.getAttribute(n) !== null; }
    hasAttributes() { return N.attrs(this).length > 0; }
    toggleAttribute(n, erzwingen) {
      const da = this.hasAttribute(n);
      const soll = erzwingen === undefined ? !da : !!erzwingen;
      if (soll && !da) this.setAttribute(n, ''); else if (!soll && da) this.removeAttribute(n);
      return soll;
    }
    getAttributeNames() { return N.attrs(this).map(([k]) => k); }
    get attributes() {
      const a = N.attrs(this).map(([name, value]) => ({ name, value, nodeName: name, nodeValue: value }));
      const fest = (n, value) => { if (!(n in a)) Object.defineProperty(a, n, { value }); };
      fest('item', i => a[i] || null);
      fest('getNamedItem', n => a.find(x => x.name === n) || null);
      fest('setNamedItem', x => { this.setAttribute(x.name, x.value); });
      fest('removeNamedItem', n => { this.removeAttribute(n); });
      for (const x of a) fest(x.name, x); // attributes.lang.value
      return a;
    }
    get id() { return this.getAttribute('id') || ''; }
    set id(v) { this.setAttribute('id', v); }
    get className() { return this.getAttribute('class') || ''; }
    set className(v) { this.setAttribute('class', v); }
    get classList() { return new DOMTokenList(this, 'class'); }
    set classList(v) { this.className = v; }
    get innerHTML() { let s = ''; for (let c = this.firstChild; c; c = c.nextSibling) s += serialisieren(c, this); return s; }
    set innerHTML(h) {
      while (this.firstChild) this.removeChild(this.firstChild);
      if (h !== null && h !== undefined && h !== '') this.appendChild(N.fragment(String(h), this.nodeName));
    }
    get outerHTML() { return serialisieren(this, this.parentNode); }
    set outerHTML(h) { const p = this.parentNode; if (!p) return; p.insertBefore(N.fragment(String(h), p.nodeName), this); p.removeChild(this); }
    insertAdjacentHTML(wo, h) {
      const aussen = /^(beforebegin|afterend)$/i.test(wo);
      const kontext = aussen ? (this.parentNode ? this.parentNode.nodeName : 'BODY') : this.nodeName;
      this.insertAdjacentElement(wo, N.fragment(String(h), kontext));
    }
    insertAdjacentText(wo, t) { this.insertAdjacentElement(wo, document.createTextNode(String(t))); }
    insertAdjacentElement(wo, n) {
      switch (String(wo).toLowerCase()) {
        case 'beforebegin': if (this.parentNode) this.parentNode.insertBefore(n, this); break;
        case 'afterbegin': this.insertBefore(n, this.firstChild); break;
        case 'beforeend': this.appendChild(n); break;
        case 'afterend': if (this.parentNode) this.parentNode.insertBefore(n, this.nextSibling); break;
        default: throw new SyntaxError('insertAdjacent: ' + wo);
      }
      return n;
    }
    get style() { return stilObjekt(this); }
    set style(t) { this.setAttribute('style', String(t)); }
    get dataset() { return datasetObjekt(this); }
    matches(s) { return passtListe(this, selParsen(String(s))); }
    closest(s) { const l = selParsen(String(s)); for (let e = this; e && e.nodeType === ELEMENT; e = e.parentNode) if (passtListe(e, l)) return e; return null; }
    get innerText() { return this.textContent; }
    set innerText(v) { this.textContent = v; }
    get outerText() { return this.textContent; }
    get hidden() { return this.hasAttribute('hidden'); }
    set hidden(v) { this.toggleAttribute('hidden', !!v); }
    get title() { return this.getAttribute('title') || ''; }
    set title(v) { this.setAttribute('title', v); }
    get lang() { return this.getAttribute('lang') || ''; }
    set lang(v) { this.setAttribute('lang', v); }
    get dir() { return this.getAttribute('dir') || ''; }
    set dir(v) { this.setAttribute('dir', v); }
    get tabIndex() { return +(this.getAttribute('tabindex') ?? (/^(A|BUTTON|INPUT|SELECT|TEXTAREA|IFRAME|SUMMARY)$/.test(this.nodeName) ? 0 : -1)); }
    set tabIndex(v) { this.setAttribute('tabindex', v); }
    click() { this.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })); }
    // Textfelder bekommen bzw. verlieren NetSurfs Schreibmarke (B7)
    focus() { if (N.aktivesFeld() === this) return; N.feldFokus(this, true); this.dispatchEvent(new FocusEvent('focus')); }
    blur() { N.feldFokus(this, false); this.dispatchEvent(new FocusEvent('blur')); }
    // Masse aus NetSurfs Layout (B7, c/js_quickjs.c: N.masse, N.ansicht);
    // ohne Box (noch nicht gesetzt, display:none, entfernt) 0
    getBoundingClientRect() {
      const m = N.masse(this), a = N.ansicht();
      return m ? rechteck(m[0] - a[2], m[1] - a[3], m[2], m[3]) : rechteck(0, 0, 0, 0);
    }
    getClientRects() { return angezeigt(this) ? [this.getBoundingClientRect()] : []; }
    get offsetWidth() { const m = N.masse(this); return m ? m[2] : 0; }
    get offsetHeight() { const m = N.masse(this); return m ? m[3] : 0; }
    get offsetLeft() { const m = N.masse(this); return m ? m[0] : 0; }
    get offsetTop() { const m = N.masse(this); return m ? m[1] : 0; }
    get offsetParent() { return N.masse(this) ? document.body : null; }
    get clientWidth() { if (this === document.documentElement) return N.ansicht()[0]; const m = N.masse(this); return m ? m[4] : 0; }
    get clientHeight() { if (this === document.documentElement) return N.ansicht()[1]; const m = N.masse(this); return m ? m[5] : 0; }
    get scrollWidth() { const m = N.masse(this); return m ? m[4] : 0; }
    get scrollHeight() { const m = N.masse(this); return m ? m[5] : 0; }
    get scrollTop() { return this === document.documentElement || this === document.body ? N.ansicht()[3] : 0; }
    set scrollTop(v) { if (this === document.documentElement || this === document.body) N.rollenNach(N.ansicht()[2], Number(v) || 0); }
    get scrollLeft() { return this === document.documentElement || this === document.body ? N.ansicht()[2] : 0; }
    set scrollLeft(v) { if (this === document.documentElement || this === document.body) N.rollenNach(Number(v) || 0, N.ansicht()[3]); }
    scrollIntoView() { const m = N.masse(this); if (m) N.rollenNach(N.ansicht()[2], m[1]); }
  }
  mischen(Element.prototype, Eltern);
  mischen(Element.prototype, Kind);
  onDefinieren(Element.prototype);

  // HTML-Eigenschaften, die Seiten oft direkt lesen/setzen
  function attrEigenschaft(proto, name, attr, art) {
    Object.defineProperty(proto, name, {
      configurable: true,
      get() {
        const v = this.getAttribute(attr);
        if (art === 'bool') return v !== null;
        if (art === 'url') return v === null ? '' : new URL(v, document.baseURI).href;
        if (art === 'zahl') return v === null ? 0 : +v;
        if (art === 'eins') return +v || 1;
        return v === null ? '' : v;
      },
      set(v) {
        if (art === 'bool') this.toggleAttribute(attr, !!v);
        else this.setAttribute(attr, v);
      },
    });
  }
  // Hat el eine Box oder bekäme es eine? Vor dem ersten Layout zählt der Stil.
  function angezeigt(el) {
    if (!el.isConnected) return false;
    for (let e = el; e && e.nodeType === ELEMENT; e = e.parentNode) {
      if (N.masse(e)) return true;
      if ((N.stil(e) || e.style).display === 'none') return false;
    }
    return true;
  }
  // Listen, aus denen man auch mit id oder name greift; gleichnamige
  // Optionsfelder zusammen, mit dem Wert des gewählten
  function benannt(l) {
    for (const e of [...l]) for (const a of ['id', 'name']) {
      const k = e.getAttribute(a);
      if (!k || /^\d+$/.test(k)) continue;
      const da = Object.getOwnPropertyDescriptor(l, k);
      if (!da) { if (!(k in l)) Object.defineProperty(l, k, { value: e, configurable: true }); continue; }
      if (da.value === e || !da.value || a === 'id') continue;
      if (Array.isArray(da.value)) { if (!da.value.includes(e)) da.value.push(e); continue; }
      const g = nodeList([da.value, e]);
      Object.defineProperty(g, 'value', {
        get() { const o = this.find(x => x.checked); return o ? o.value : ''; },
        set(v) { const o = this.find(x => x.value === String(v)); if (o) o.checked = true; },
      });
      Object.defineProperty(l, k, { value: g, configurable: true });
    }
    return l;
  }
  class HTMLElement extends Element {}
  const P = HTMLElement.prototype;
  for (const [n, a, t] of [['href', 'href', 'url'], ['src', 'src', 'url'], ['action', 'action', 'url'], ['name', 'name'], ['type', 'type'],
    ['alt', 'alt'], ['rel', 'rel'], ['target', 'target'], ['placeholder', 'placeholder'], ['htmlFor', 'for'],
    ['disabled', 'disabled', 'bool'], ['readOnly', 'readonly', 'bool'], ['required', 'required', 'bool'], ['open', 'open', 'bool'],
    ...['srcset', 'sizes', 'loading', 'decoding', 'fetchPriority', 'crossOrigin', 'media', 'as', 'integrity', 'nonce', 'poster', 'download', 'rel', 'hreflang', 'pattern', 'min', 'max', 'step',
      'autocomplete', 'inputMode', 'enctype', 'label', 'scope', 'headers', 'align', 'accessKey', 'role', 'popover', 'slot', 'draggable', 'spellcheck', 'translate'].map(n => [n, n.toLowerCase()]),
    ...['ariaLabel', 'ariaExpanded', 'ariaHidden', 'ariaSelected', 'ariaPressed', 'ariaCurrent', 'ariaDisabled'].map(n => [n, 'aria-' + n.slice(4).toLowerCase()]),
    ...['noValidate', 'autofocus', 'autoplay', 'controls', 'loop', 'inert', 'async', 'defer', 'noModule'].map(n => [n, n.toLowerCase(), 'bool']),
    ['colSpan', 'colspan', 'eins'], ['rowSpan', 'rowspan', 'eins'], ['maxLength', 'maxlength', 'zahl'], ['minLength', 'minlength', 'zahl'], ['size', 'size', 'zahl'],
    ['multiple', 'multiple', 'bool'], ['width', 'width', 'zahl'], ['height', 'height', 'zahl'], ['method', 'method'], ['content', 'content']])
    attrEigenschaft(P, n, a, t);
  // Formularfelder (B7): libdom hält den aktuellen Wert eines input im
  // Attribut value (NetSurf schreibt Getipptes dorthin), den eines
  // textarea gesondert; Setzen zieht NetSurfs Feld nach (N.feldSetzen,
  // N.anhaken), die Vorgaben (defaultValue/defaultChecked) bleiben
  const feldArt = (el) => (el.getAttribute('type') || 'text').toLowerCase();
  Object.defineProperty(P, 'defaultValue', {
    configurable: true,
    get() {
      if (this.nodeName === 'TEXTAREA') return this.textContent; // Vorgabe = Inhalt (Standard)
      return this.nodeName === 'INPUT' ? N.vorgabe(this)[0] : (this.getAttribute('value') || '');
    },
    set(v) {
      if (this.nodeName === 'TEXTAREA') { this.textContent = v; return; }
      if (this.nodeName !== 'INPUT') { this.setAttribute('value', v); return; }
      // neue Vorgabe; ein noch nicht geänderter Wert folgt ihr (Standard)
      const unveraendert = this.value === N.vorgabe(this)[0];
      N.vorgabeSetzen(this, String(v));
      if (unveraendert) N.feldSetzen(this, String(v));
    },
  });
  Object.defineProperty(P, 'defaultChecked', {
    configurable: true,
    get() { return this.nodeName === 'INPUT' ? N.vorgabe(this)[1] : false; },
    set(v) { this.toggleAttribute('checked', !!v); },
  });
  // Auswahllisten: selected der option-Elemente ist der Stand (libdom),
  // NetSurfs Liste zieht nach (N.auswahlNachziehen)
  const liste = (o) => o.closest && o.closest('select');
  Object.defineProperty(P, 'selected', {
    configurable: true,
    get() { return this.getAttribute('selected') !== null; },
    set(v) {
      const s = this.nodeName === 'OPTION' ? liste(this) : null;
      if (v && s && !s.multiple) for (const o of s.querySelectorAll('option')) if (o !== this) o.removeAttribute('selected');
      this.toggleAttribute('selected', !!v);
      if (s) N.auswahlNachziehen(s, false);
    },
  });
  Object.defineProperty(P, 'selectedIndex', {
    configurable: true,
    get() {
      if (this.nodeName !== 'SELECT') return -1;
      const o = [...this.querySelectorAll('option')];
      const i = o.findIndex(x => x.getAttribute('selected') !== null);
      return i >= 0 || this.multiple ? i : (o.length ? 0 : -1);
    },
    set(i) {
      if (this.nodeName !== 'SELECT') return;
      const o = [...this.querySelectorAll('option')];
      o.forEach((x, j) => x.toggleAttribute('selected', j === Number(i)));
      N.auswahlNachziehen(this, false);
    },
  });
  Object.defineProperty(P, 'checked', {
    configurable: true,
    get() { return this.getAttribute('checked') !== null; },
    set(v) {
      if (this.nodeName !== 'INPUT') return;
      if (v && feldArt(this) === 'radio' && this.name) {
        // nur ein Optionsfeld je Gruppe (gleiches Formular, gleicher Name)
        const f = this.form;
        for (const o of (f || document).querySelectorAll('input[type=radio]'))
          if (o !== this && o.name === this.name && o.form === f && o.checked) N.anhaken(o, false);
      }
      N.anhaken(this, !!v);
    },
  });
  Object.defineProperty(P, 'value', {
    configurable: true,
    get() {
      if (this.nodeName === 'TEXTAREA') return N.textareaWert(this);
      if (this.nodeName === 'INPUT') {
        const v = this.getAttribute('value');
        if (v !== null) return v;
        return feldArt(this) === 'checkbox' || feldArt(this) === 'radio' ? 'on' : '';
      }
      if (this.nodeName === 'SELECT') { const o = this.querySelector('option[selected]') || this.querySelector('option'); return o ? (o.getAttribute('value') ?? o.textContent) : ''; }
      return this.getAttribute('value') ?? (this.nodeName === 'OPTION' ? this.textContent : '');
    },
    set(v) {
      if (this.nodeName === 'TEXTAREA' || this.nodeName === 'INPUT') N.feldSetzen(this, String(v ?? ''));
      else if (this.nodeName === 'SELECT') {
        for (const o of this.querySelectorAll('option')) o.toggleAttribute('selected', (o.getAttribute('value') ?? o.textContent) === String(v));
        N.auswahlNachziehen(this, false);
      }
      else this.setAttribute('value', v);
    },
  });
  // `options.length = 0` leert die Liste, `options[0] = new Option(…)` füllt sie
  Object.defineProperty(P, 'options', {
    configurable: true,
    get() {
      const s = this;
      return new Proxy(s.querySelectorAll('option'), {
        set(l, k, v) {
          if (k === 'length') { for (const o of l.slice(v)) o.remove(); } else if (k === 'selectedIndex') s.selectedIndex = v; else if (l[k]) { if (v) l[k].replaceWith(v); else l[k].remove(); } else if (v) s.appendChild(v);
          return Reflect.set(l, k, v);
        },
        get(l, k) { return k === 'selectedIndex' ? s.selectedIndex : k === 'add' ? (o, vor) => s.add(o, vor) : k === 'remove' ? (i) => s.remove(i) : l[k]; },
      });
    },
  });
  Object.defineProperty(P, 'elements', { configurable: true, get() { return benannt(this.querySelectorAll('input,select,textarea,button')); } });
  // form.feld: Felder auch unter ihrem Namen (alte Seiten)
  const formular = new Proxy(Object.create(P, { length: { get() { return this.elements.length; } } }), {
    get(z, k, wer) { return typeof k !== 'string' || k in z ? Reflect.get(z, k, wer) : wer.elements[k]; },
  });
  Object.defineProperty(P, 'form', { configurable: true, get() { return this.closest('form'); } });
  const auswahlliste = Object.create(P, Object.getOwnPropertyDescriptors({
    get length() { return this.options.length; },
    set length(n) { this.options.length = n; },
    get selectedOptions() { return nodeList([...this.options].filter(o => o.selected)); },
    item(i) { return this.options[i] || null; },
    namedItem(n) { return benannt(this.options)[n] || null; },
    remove(i) { if (i === undefined) Kind.remove.call(this); else if (this.options[i]) this.options[i].remove(); },
  }));
  Object.defineProperty(P, 'text', {
    configurable: true,
    get() { return this.nodeName === 'OPTION' ? this.textContent.trim().replace(/\s+/g, ' ') : ['A', 'SCRIPT', 'TITLE'].includes(this.nodeName) ? this.textContent : undefined; },
    set(v) { if (this.text !== undefined) this.textContent = v; else Object.defineProperty(this, 'text', { value: v, writable: true, configurable: true }); },
  });
  Object.defineProperty(P, 'index', { configurable: true, get() { const s = this.nodeName === 'OPTION' && liste(this); return s ? [...s.options].indexOf(this) : this.nodeName === 'OPTION' ? 0 : undefined; } });
  for (const [k, f] of Object.entries({
    complete: () => true, decode: () => () => Promise.resolve(), currentSrc: (b) => b.src,
    naturalWidth: (b) => { const m = N.masse(b); return (m && m[6]) || b.width || 1; },
    naturalHeight: (b) => { const m = N.masse(b); return (m && m[7]) || b.height || 1; },
  })) Object.defineProperty(P, k, { configurable: true, get() { return this.nodeName === 'IMG' ? f(this) : undefined; } });
  for (const [k, w] of Object.entries({ paused: true, currentTime: 0, readyState: 0, ended: false, muted: true, pause() { }, load() { }, canPlayType: () => '' }))
    Object.defineProperty(P, k, { configurable: true, get() { return this.nodeName === 'VIDEO' || this.nodeName === 'AUDIO' ? w : undefined; }, set() { } });
  // Seltenes: js/nachschub.js, erst beim ersten Zugriff
  for (const k of ('rows tBodies tHead tFoot caption cells rowIndex sectionRowIndex cellIndex createTHead createTBody createTFoot insertRow deleteRow insertCell deleteCell ' +
    'validity validationMessage willValidate setCustomValidity checkValidity reportValidity labels animate play').split(' ')) Object.defineProperty(P, k, {
    configurable: true,
    get() { return mehr('teilVon')(k, this); },
    set(v) { if (k === 'rows') this.setAttribute(k, v); else Object.defineProperty(this, k, { value: v, writable: true, configurable: true }); },
  });
  Node.prototype.isEqualNode = function (o) { return mehr('el').isEqualNode.call(this, o); };
  // submit() schickt ohne Ereignis ab (wie im Standard), requestSubmit()
  // erst nach „submit“, das ein Skript abbrechen kann
  P.submit = function () { if (this.nodeName === 'FORM') N.absenden(this); };
  P.requestSubmit = function () {
    if (this.nodeName === 'FORM' && this.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))) N.absenden(this);
  };
  // reset(): nach „reset“ (abbrechbar) alle Felder auf ihre Vorgabe
  P.reset = function () {
    if (this.nodeName !== 'FORM' || !this.dispatchEvent(new Event('reset', { bubbles: true, cancelable: true }))) return;
    for (const el of this.querySelectorAll('input,textarea')) {
      const art = feldArt(el), [wert, an] = N.vorgabe(el);
      if (el.nodeName === 'TEXTAREA') { N.feldSetzen(el, el.textContent); continue; }
      if (art === 'checkbox' || art === 'radio') N.anhaken(el, an);
      else if (!['submit', 'button', 'reset', 'image', 'file'].includes(art)) N.feldSetzen(el, wert);
    }
    for (const s of this.querySelectorAll('select')) N.auswahlNachziehen(s, true);
  };
  // ganzen Text eines Textfelds auswählen (mit Fokus)
  P.select = function () { if (N.feldAuswahl(this)) this.dispatchEvent(new Event('select', { bubbles: true })); };

  // Teile der Adresse eines Verweises (`a.pathname`)
  for (const k of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin']) Object.defineProperty(P, k, {
    configurable: true,
    get() { if (this.nodeName === 'A') try { return new URL(this.href)[k]; } catch (e) { return ''; } },
    set(v) {
      if (this.nodeName !== 'A') { Object.defineProperty(this, k, { value: v, writable: true, configurable: true }); return; }
      if (!this.href) return;
      const u = new URL(this.href); u[k] = v; this.href = u.href;
    },
  });
  P.add = function (o, vor = null) { this.insertBefore(o, typeof vor === 'number' ? this.options[vor] || null : vor); };
  // <template>: Sein Inhalt gehört nicht zur Seite, sondern in ein Fragment
  // (libdom hängt ihn an das Element)
  const INHALT = Symbol('inhalt'), inhalt = Object.getOwnPropertyDescriptor(P, 'content');
  Object.defineProperty(P, 'content', {
    ...inhalt,
    get() {
      if (this.nodeName !== 'TEMPLATE') return inhalt.get.call(this);
      if (!this[INHALT] || this.firstChild) {
        const f = document.createDocumentFragment();
        f.append(...this.childNodes);
        Object.defineProperty(this, INHALT, { value: f, configurable: true });
      }
      return this[INHALT];
    },
  });
  // <dialog>: zu ist er unsichtbar (res/default.css)
  P.show = function () { this.open = true; };
  P.showModal = function () { this.setAttribute('ns-modal', ''); this.open = true; };
  P.close = function (wert) {
    if (!this.open) return;
    this.open = false;
    this.removeAttribute('ns-modal');
    if (wert !== undefined) this.returnValue = String(wert);
    this.dispatchEvent(new Event('close'));
  };

  class DocumentFragment extends Node {}
  mischen(DocumentFragment.prototype, Eltern);
  DocumentFragment.prototype.getElementById = function (id) { return this.querySelector('#' + CSS.escape(id)); };

  class DocumentType extends Node { get name() { return this.nodeName; } }

  let bereit = 'loading';
  const cookies = new Map();
  class Document extends Node {
    get documentElement() { return this.firstElementChild; }
    get head() { return this.querySelector('head'); }
    get body() { return this.querySelector('body'); }
    get title() { const t = this.querySelector('title'); return t ? t.textContent.trim() : ''; }
    set title(v) { let t = this.querySelector('title'); if (!t) { t = this.createElement('title'); (this.head || this.documentElement).appendChild(t); } t.textContent = v; }
    get URL() { return adresse(); }
    get documentURI() { return adresse(); }
    get baseURI() { const b = this.querySelector('base[href]'); return b ? new URL(b.getAttribute('href'), adresse()).href : adresse(); }
    get location() { return location; }
    set location(v) { location.href = v; }
    get defaultView() { return G; }
    get readyState() { return bereit; }
    get characterSet() { return 'UTF-8'; }
    get charset() { return 'UTF-8'; }
    get contentType() { return 'text/html'; }
    get compatMode() { return 'CSS1Compat'; }
    get implementation() { return { hasFeature: () => true, createHTMLDocument: neuesDokument }; }
    // Q3: document.currentScript – das <script>-Element des laufenden
    // externen Skripts (js_quickjs.c setzt __ns_skript während js_exec).
    // Bundler (webpack/rspack) bestimmen damit ihren Pfad für Nachlade-
    // Teile („chunk path empty but not in a worker“, DuckDuckGo). Inline-
    // Skripte: null (Name ohne http).
    get currentScript() {
      const n = G.__ns_skript;
      if (typeof n !== 'string' || !/^https?:/.test(n)) return null;
      const l = this.getElementsByTagName('script');
      for (let i = l.length - 1; i >= 0; i--) {
        const a = l[i].getAttribute('src');
        if (!a) continue;
        let ganz = a;
        try { ganz = new URL(a, adresse()).href; } catch (e) { }
        if (ganz === n || a === n) return l[i];
      }
      return { tagName: 'SCRIPT', nodeName: 'SCRIPT', nodeType: 1, src: n, dataset: {}, getAttribute: (k) => (k === 'src' ? n : null), hasAttribute: (k) => k === 'src' };
    }
    get visibilityState() { return 'visible'; }
    get hidden() { return false; }
    get activeElement() { return N.aktivesFeld() || this.body; }
    get referrer() { return ''; }
    get domain() { try { return new URL(adresse()).hostname; } catch (e) { return ''; } }
    set domain(v) { }
    // http(s): NetSurfs Cookie-Ablage (B7; $Version/$Path
    // der RFC-2965-Form weglassen); sonst nur für diese Seite
    get cookie() {
      const c = N.cookie();
      if (c === null) return [...cookies].map(([k, v]) => `${k}=${v}`).join('; ');
      return c.split(';').map(x => x.trim()).filter(x => x && x[0] !== '$').join('; ');
    }
    set cookie(s) {
      if (N.cookieSetzen(String(s)) !== null) return;
      const [kv] = String(s).split(';'); const i = kv.indexOf('='); if (i > 0) cookies.set(kv.slice(0, i).trim(), kv.slice(i + 1).trim());
    }
    get forms() { return benannt(this.querySelectorAll('form')); }
    get images() { return benannt(this.querySelectorAll('img')); }
    get links() { return this.querySelectorAll('a[href],area[href]'); }
    get scripts() { return this.querySelectorAll('script'); }
    get styleSheets() { return []; }
    getElementById(id) { return N.nachId(String(id)); }
    getElementsByName(n) { return this.querySelectorAll(`[name="${String(n).replace(/"/g, '\\"')}"]`); }
    createElement(t) { return N.erzeugen(0, String(t).toLowerCase()); }
    createElementNS(ns, t) { return this.createElement(String(t).split(':').pop()); }
    createTextNode(t) { return N.erzeugen(1, String(t)); }
    createComment(t) { return N.erzeugen(2, String(t)); }
    createDocumentFragment() { return N.erzeugen(3); }
    importNode(n, tief) { return n.cloneNode(tief); }
    adoptNode(n) { if (n.parentNode) n.parentNode.removeChild(n); return n; }
    createEvent(t) { return new (/Mouse/.test(t) ? MouseEvent : /Key/.test(t) ? KeyboardEvent : /Custom/.test(t) ? CustomEvent : Event)(''); }
    createRange() { return new G.Range(); }
    createTreeWalker(w, was, f) { return new G.TreeWalker(w, was, f); }
    createNodeIterator(w, was, f) { return new G.NodeIterator(w, was, f); }
    getSelection() { return mehr('auswahl'); }
    get scrollingElement() { return this.documentElement; }
    get doctype() { return null; }
    get fullscreenElement() { return null; }
    get fullscreenEnabled() { return false; }
    get anchors() { return this.querySelectorAll('a[name]'); }
    get dir() { return this.documentElement.dir; }
    set dir(v) { this.documentElement.dir = v; }
    get lastModified() { return new Date().toLocaleString('en-US'); }
    get fonts() { return { ready: Promise.resolve(this), status: 'loaded', size: 0, load: () => Promise.resolve([]), check: () => true, add() { }, forEach() { }, addEventListener() { }, removeEventListener() { } }; }
    execCommand() { return false; }
    queryCommandSupported() { return false; }
    elementsFromPoint() { return []; }
    hasFocus() { return true; }
    write(...t) { const b = this.body || this.documentElement; if (b) b.insertAdjacentHTML('beforeend', t.join('')); }
    writeln(...t) { this.write(...t, '\n'); }
    open() { return this; }
    // write() fügt sofort ein (oben), close() hat nichts mehr zu leeren
    close() { return undefined; }
    elementFromPoint() { return null; }
  }
  mischen(Document.prototype, Eltern);
  onDefinieren(Document.prototype);
  // Ein Dokument neben der Seite, zum Zerlegen von HTML: ein Fragment, das sich
  // wie ein Dokument benimmt. (Ohne läuft jQuery 3 gar nicht erst an.)
  let nebenher = false;
  function neuesDokument(titel) {
    nebenher = true;
    const d = Object.setPrototypeOf(document.createDocumentFragment(), Document.prototype), h = d.createElement('html');
    h.append(d.createElement('head'), d.createElement('body'));
    d.append(h);
    d.getElementById = DocumentFragment.prototype.getElementById;
    if (titel !== undefined) d.title = titel;
    return d;
  }
  class DOMParser { parseFromString(t) { const d = neuesDokument(); d.body.innerHTML = t; return d; } }

  Event.prototype.initEvent = function (t, b, c) { this.type = String(t); this.bubbles = !!b; this.cancelable = !!c; };
  CustomEvent.prototype.initCustomEvent = function (t, b, c, d) { this.initEvent(t, b, c); this.detail = d; };

  G.__ns_proto = (typ, name) => {
    switch (typ) {
      case ELEMENT: return name === 'FORM' ? formular : name === 'SELECT' ? auswahlliste : HTMLElement.prototype;
      case TEXT: case CDATA: return Text.prototype;
      case COMMENT: return Comment.prototype;
      case DOCUMENT: return Document.prototype;
      case DOCTYPE: return DocumentType.prototype;
      case FRAGMENT: return DocumentFragment.prototype;
      default: return Node.prototype;
    }
  };

  const document = N.dokument();

  // Inline-Handler (onclick="…") beim Einfügen eines Elements (Parser)
  G.__ns_neues_element = (el) => {
    for (const [k, v] of N.attrs(el)) {
      if (!k.startsWith('on') || k.length < 3) continue;
      const typ = k.slice(2);
      try {
        // `onclick="dlg.showModal()"`: Elemente mit `id` heissen auch so
        for (const n of v.match(/(?<![\w$.])[A-Za-z_$][\w$]*(?=\s*\.)/g) || []) {
          if (n in G || n === 'this' || n === 'event') continue;
          Object.defineProperty(G, n, {
            configurable: true,
            get: () => document.getElementById(n) || undefined,
            set(w) { Object.defineProperty(G, n, { value: w, writable: true, configurable: true, enumerable: true }); },
          });
        }
        const f = new Function('event', v);
        if (el.nodeName === 'BODY' && (typ === 'load' || typ === 'unload' || typ === 'resize' || typ === 'scroll')) G['on' + typ] = f;
        else {
          if (!el[HANDLER]) Object.defineProperty(el, HANDLER, { value: Object.create(null) });
          el[HANDLER][typ] = f;
          anmelden(el, typ);
        }
      } catch (e) { melden(e); }
    }
  };

  // Fensterereignisse von NetSurf (load)
  // DOMContentLoaded kommt nach dem Parsen und den aufgeschobenen Skripten
  // (html.c-Kopie, B7), load danach; ohne DCL holt load es nach
  let dclGefeuert = false;
  function dclFeuern() {
    if (dclGefeuert) return;
    dclGefeuert = true;
    if (document.body) umbau('childList', document.body, { addedNodes: document.body.childNodes });
    bereit = 'interactive';
    document.dispatchEvent(new Event('readystatechange'));
    document.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }));
  }
  G.__ns_fenster_ereignis = (typ) => {
    if (typ === 'DOMContentLoaded') dclFeuern();
    if (typ === 'load') {
      dclFeuern();
      for (const b of bilder) if (b.isConnected) b.dispatchEvent(new Event('load'));
      bilder.clear();
      bereit = 'complete';
      document.dispatchEvent(new Event('readystatechange'));
      const ev = new Event('load');
      ev.target = document;
      fensterAufrufen(ev, 2);
    }
  };

  // Einträge, die ein Skript in den Verlauf legt (pushState): Sie gehören zur
  // geladenen Seite, NetSurfs eigener Verlauf kennt sie nicht.
  const besuche = [{ s: null, u: '' }];
  let stelle = 0;
  function adresse() { return besuche[stelle].u || N.adresse(); }
  const anzeigen = (u, i, n) => N.adresszeile(u, i, n - 1 - i, !document.querySelector('base[href]'));
  // Eintrag i von danach n
  const eintragen = (s, u, i, n) => {
    u = u === undefined || u === null ? adresse() : new URL(String(u), document.baseURI).href;
    if (!anzeigen(u, i, n)) throw new Error('SecurityError: Adresse einer fremden Herkunft');
    besuche.length = n;
    besuche[i] = { s: s === undefined ? null : s, u };
    stelle = i;
  };
  // n Einträge weiter; false: so weit reichen die der Seite nicht
  G.__ns_verlauf = (n) => {
    const i = stelle + n;
    if (!besuche[i]) return false;
    stelle = i;
    anzeigen(adresse(), i, besuche.length);
    setTimeout(() => {
      const ev = new Event('popstate');
      ev.state = besuche[stelle].s;
      fensterAufrufen(ev, 2);
    }, 0);
    return true;
  };

  // ------------------------------------------------------------ Fenster
  // Timer
  let naechsteId = 1;
  const zeitgeber = new Map();
  G.__ns_zeitgeber = (id) => {
    const z = zeitgeber.get(id);
    if (!z) return;
    if (z.wiederholen) N.zeitgeber(z.ms, id); else zeitgeber.delete(id);
    try { if (typeof z.fn === 'function') z.fn(...z.args); else (0, eval)(String(z.fn)); } catch (e) { melden(e); }
  };
  function stellen(fn, ms, args, wiederholen) {
    const id = naechsteId++;
    ms = Math.max(0, +ms || 0);
    if (wiederholen) ms = Math.max(ms, 4);
    zeitgeber.set(id, { fn, ms, args, wiederholen });
    N.zeitgeber(ms, id);
    return id;
  }
  function abstellen(id) { if (zeitgeber.delete(id)) N.zeitgeberWeg(id); }
  G.setTimeout = (fn, ms, ...a) => stellen(fn, ms, a, false);
  G.setInterval = (fn, ms, ...a) => stellen(fn, ms, a, true);
  G.clearTimeout = abstellen;
  G.clearInterval = abstellen;
  G.requestAnimationFrame = (fn) => stellen(() => fn(performance.now()), 16, [], false);
  G.cancelAnimationFrame = abstellen;
  G.requestIdleCallback = (fn) => stellen(() => fn({ didTimeout: false, timeRemaining: () => 10 }), 1, [], false);
  G.cancelIdleCallback = abstellen;
  if (typeof G.queueMicrotask !== 'function') G.queueMicrotask = (fn) => { Promise.resolve().then(fn); };

  // console
  function text(x) {
    if (typeof x === 'string') return x;
    if (x instanceof Node) return `[${x.nodeName}]`;
    if (x instanceof Error) return `${x}`;
    try { return JSON.stringify(x) ?? String(x); } catch (e) { return String(x); }
  }
  const konsole = {};
  konsole.assert = (b, ...a) => { if (!b) N.protokoll('assert', a.map(text).join(' ')); };
  // Gruppen rücken ein, Zeitmessung und Zähler je Bezeichnung
  let einzug = '';
  for (const art of ['log', 'info', 'warn', 'error', 'debug', 'trace']) konsole[art] = (...a) => N.protokoll(art, einzug + a.map(text).join(' '));
  konsole.group = konsole.groupCollapsed = (...a) => { if (a.length) konsole.log(...a); einzug += '  '; };
  konsole.groupEnd = () => { einzug = einzug.slice(2); };
  const uhren = new Map(), zaehler = new Map();
  konsole.time = (l = 'default') => { uhren.set(String(l), performance.now()); };
  konsole.timeLog = (l = 'default', ...a) => { const s = uhren.get(String(l)); if (s !== undefined) konsole.log(`${l}: ${performance.now() - s} ms`, ...a); };
  konsole.timeEnd = (l = 'default') => { konsole.timeLog(l); uhren.delete(String(l)); };
  konsole.count = (l = 'default') => { const n = (zaehler.get(String(l)) || 0) + 1; zaehler.set(String(l), n); konsole.log(`${l}: ${n}`); };
  konsole.countReset = (l = 'default') => { zaehler.delete(String(l)); };
  konsole.table = (x) => N.protokoll('table', text(x));
  konsole.dir = (x) => N.protokoll('dir', text(x));
  G.console = konsole;

  // performance
  const start = Date.now();
  // Marken und Messungen (User Timing)
  const eintraege = [];
  const zeitVon = (x) => typeof x === 'number' ? x : (x === undefined ? undefined : (eintraege.filter(e => e.name === x).pop() || { startTime: 0 }).startTime);
  G.performance = {
    now: () => Date.now() - start, timeOrigin: start,
    mark(name, o = {}) { const e = { name: String(name), entryType: 'mark', startTime: o.startTime ?? performance.now(), duration: 0, detail: o.detail ?? null }; eintraege.push(e); return e; },
    measure(name, a, b) {
      const o = a !== null && typeof a === 'object' ? a : { start: a, end: b };
      const s = zeitVon(o.start) ?? 0, z = zeitVon(o.end) ?? performance.now();
      const e = { name: String(name), entryType: 'measure', startTime: s, duration: z - s, detail: o.detail ?? null };
      eintraege.push(e); return e;
    },
    getEntries: () => eintraege.slice(),
    getEntriesByType: (t) => eintraege.filter(e => e.entryType === t),
    getEntriesByName: (n, t) => eintraege.filter(e => e.name === n && (t === undefined || e.entryType === t)),
    clearMarks: (n) => { for (let i = eintraege.length - 1; i >= 0; i--) if (eintraege[i].entryType === 'mark' && (n === undefined || eintraege[i].name === n)) eintraege.splice(i, 1); },
    clearMeasures: (n) => { for (let i = eintraege.length - 1; i >= 0; i--) if (eintraege[i].entryType === 'measure' && (n === undefined || eintraege[i].name === n)) eintraege.splice(i, 1); },
    // Q3: Navigation Timing (Level 1) – viele Statistik-Skripte lesen
    // timing.responseStart; Zeiten ab Seitenbeginn
    timing: { navigationStart: start, fetchStart: start, domainLookupStart: start, domainLookupEnd: start, connectStart: start, connectEnd: start, requestStart: start, responseStart: start, responseEnd: start, domLoading: start, domInteractive: start, domContentLoadedEventStart: start, domContentLoadedEventEnd: start, domComplete: start, loadEventStart: start, loadEventEnd: start },
    navigation: { type: 0, redirectCount: 0, TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2 },
  };
  // Q3: new Image(w, h) – ein <img>-Element (am Board 25.11.: „Image is not
  // defined“)
  G.Image = function Image(w, h) {
    const i = document.createElement('img');
    if (w !== undefined) i.setAttribute('width', String(w));
    if (h !== undefined) i.setAttribute('height', String(h));
    return i;
  };
  G.Option = function Option(text, wert, vorgabe, an) {
    const o = document.createElement('option');
    if (text !== undefined) o.textContent = text;
    if (wert !== undefined) o.setAttribute('value', wert);
    if (vorgabe || an) o.setAttribute('selected', '');
    return o;
  };

  // URL und URLSearchParams (QuickJS hat keine)
  class URLSearchParams {
    constructor(init) {
      this._l = [];
      if (typeof init === 'string') {
        for (const teil of init.replace(/^\?/, '').split('&')) {
          if (!teil) continue;
          const i = teil.indexOf('=');
          const d = (t) => decodeURIComponent(t.replace(/\+/g, ' '));
          this._l.push(i < 0 ? [d(teil), ''] : [d(teil.slice(0, i)), d(teil.slice(i + 1))]);
        }
      } else if (init && typeof init === 'object') {
        for (const [k, v] of (Symbol.iterator in init ? init : Object.entries(init))) this._l.push([String(k), String(v)]);
      }
    }
    get(k) { const e = this._l.find(x => x[0] === k); return e ? e[1] : null; }
    getAll(k) { return this._l.filter(x => x[0] === k).map(x => x[1]); }
    has(k) { return this._l.some(x => x[0] === k); }
    set(k, v) { const i = this._l.findIndex(x => x[0] === k); if (i < 0) this._l.push([k, String(v)]); else { this._l[i][1] = String(v); this._l = this._l.filter((x, j) => x[0] !== k || j === i); } this._aendern(); }
    append(k, v) { this._l.push([k, String(v)]); this._aendern(); }
    delete(k) { this._l = this._l.filter(x => x[0] !== k); this._aendern(); }
    forEach(f, t) { this._l.forEach(([k, v]) => f.call(t, v, k, this)); }
    keys() { return this._l.map(x => x[0])[Symbol.iterator](); }
    values() { return this._l.map(x => x[1])[Symbol.iterator](); }
    entries() { return this._l.map(x => [x[0], x[1]])[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    get size() { return this._l.length; }
    sort() { this._l.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)); this._aendern(); }
    toString() { const e = (t) => encodeURIComponent(t).replace(/%20/g, '+'); return this._l.map(([k, v]) => `${e(k)}=${e(v)}`).join('&'); }
    _aendern() { if (this._url) this._url._suche = this._l.length ? '?' + this.toString() : ''; }
  }
  const URL_RE = /^([a-zA-Z][a-zA-Z0-9+.-]*):(?:\/\/(?:([^:@/?#]*)(?::([^@/?#]*))?@)?(\[[^\]]*\]|[^:/?#]*)(?::(\d*))?)?([^?#]*)(\?[^#]*)?(#.*)?$/;
  const STANDARD = { 'http:': '80', 'https:': '443', 'ftp:': '21', 'ws:': '80', 'wss:': '443' };
  function pfadAufloesen(p) {
    const aus = [];
    for (const s of p.split('/')) {
      if (s === '..') { if (aus.length > 1) aus.pop(); } else if (s !== '.') aus.push(s);
    }
    let r = aus.join('/');
    if (/\/\.\.?$/.test(p)) r += '/';
    return r.startsWith('/') ? r : '/' + r;
  }
  class URL {
    constructor(url, basis) {
      url = String(url).trim();
      // (eingebettete Bilder sind oft Hunderte KB lang: zu viel für den Ausdruck)
      let m = /^data:/i.test(url) ? [url, 'data', , , , , url.slice(5)] : URL_RE.exec(url);
      if (!m) {
        if (basis === undefined) throw new TypeError(`Ungültige URL: ${url}`);
        const b = basis instanceof URL ? basis : new URL(basis);
        let ziel;
        if (url.startsWith('//')) ziel = b.protocol + url;
        else if (url.startsWith('/')) ziel = b.origin + url;
        else if (url.startsWith('?')) ziel = b.origin + b.pathname + url;
        else if (url.startsWith('#')) ziel = b.origin + b.pathname + b.search + url;
        else if (url === '') ziel = b.origin + b.pathname + b.search;
        else ziel = b.origin + b.pathname.replace(/[^/]*$/, '') + url;
        m = URL_RE.exec(ziel);
        if (!m) throw new TypeError(`Ungültige URL: ${url}`);
      }
      this._protokoll = m[1].toLowerCase() + ':';
      this._name = m[2] || '';
      this._kennwort = m[3] || '';
      this._host = (m[4] || '').toLowerCase();
      this._port = m[5] && STANDARD[this._protokoll] !== m[5] ? m[5] : '';
      this._hierarchisch = m[4] !== undefined;
      this._pfad = this._hierarchisch ? pfadAufloesen(m[6] || '/') : (m[6] || '');
      this._suche = m[7] && m[7] !== '?' ? m[7] : '';
      this._anker = m[8] && m[8] !== '#' ? m[8] : '';
    }
    get protocol() { return this._protokoll; }
    set protocol(v) { this._protokoll = String(v).replace(/:?$/, ':'); }
    get username() { return this._name; }
    get password() { return this._kennwort; }
    get hostname() { return this._host; }
    set hostname(v) { this._host = String(v).toLowerCase(); }
    get port() { return this._port; }
    set port(v) { this._port = String(v); }
    get host() { return this._host + (this._port ? ':' + this._port : ''); }
    set host(v) { const [h, p] = String(v).split(':'); this.hostname = h; if (p !== undefined) this.port = p; }
    get origin() { return this._hierarchisch ? `${this._protokoll}//${this.host}` : 'null'; }
    get pathname() { return this._pfad; }
    set pathname(v) { this._pfad = pfadAufloesen(String(v)); }
    get search() { return this._suche; }
    set search(v) { v = String(v); this._suche = v && v !== '?' ? (v.startsWith('?') ? v : '?' + v) : ''; }
    get searchParams() { const p = new URLSearchParams(this._suche); p._url = this; return p; }
    get hash() { return this._anker; }
    set hash(v) { v = String(v); this._anker = v && v !== '#' ? (v.startsWith('#') ? v : '#' + v) : ''; }
    get href() {
      const anm = this._name ? this._name + (this._kennwort ? ':' + this._kennwort : '') + '@' : '';
      return this._hierarchisch ? `${this._protokoll}//${anm}${this.host}${this._pfad}${this._suche}${this._anker}` : `${this._protokoll}${this._pfad}${this._suche}${this._anker}`;
    }
    set href(v) { Object.assign(this, new URL(v)); }
    toString() { return this.href; }
    toJSON() { return this.href; }
    static canParse(u, b) { try { new URL(u, b); return true; } catch (e) { return false; } }
  }
  G.URL = URL;
  G.URLSearchParams = URLSearchParams;

  // location
  const location = {
    get href() { return adresse(); },
    set href(v) { N.geheZu(String(v)); },
    assign(v) { N.geheZu(String(v)); },
    replace(v) { N.geheZu(String(v)); },
    reload() { N.geheZu(adresse()); },
    toString() { return adresse(); },
  };
  for (const k of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin']) {
    Object.defineProperty(location, k, {
      enumerable: true,
      get() { try { return new URL(adresse())[k]; } catch (e) { return ''; } },
      set(v) { if (k === 'origin') return; const u = new URL(adresse()); u[k] = v; N.geheZu(u.href); },
    });
  }
  G.location = location;

  G.navigator = {
    userAgent: 'Mozilla/5.0 (ESP32-OS; RISC-V) NetSurf/3.11 QuickJS-ng',
    appName: 'Netscape', appVersion: '5.0', product: 'Gecko', vendor: '', platform: 'ESP32-P4',
    language: 'de-CH', languages: ['de-CH', 'de', 'en'], onLine: true, cookieEnabled: true,
    hardwareConcurrency: 2, maxTouchPoints: 2, doNotTrack: '1',
    sendBeacon() { return false; },
  };
  G.screen = { width: 1280, height: 720, availWidth: 1280, availHeight: 672, colorDepth: 16, pixelDepth: 16, orientation: { type: 'landscape-primary', angle: 0 } };
  // Fenstergrösse und Rollen aus NetSurf (B7)
  for (const [name, i] of [['innerWidth', 0], ['innerHeight', 1], ['scrollX', 2], ['scrollY', 3], ['pageXOffset', 2], ['pageYOffset', 3]])
    Object.defineProperty(G, name, { get: () => N.ansicht()[i], configurable: true });
  G.outerWidth = 640; G.outerHeight = 360;
  // Q3: ResizeObserver (am Board fehlend gemeldet) und IntersectionObserver
  // – einmal nach observe() mit den Massen aus NetSurfs Layout, danach
  // nicht mehr (kein Beobachten von Grössenänderungen und Rollen).
  // Sichtbar heisst: Rechteck schneidet das Fenster (oder doppelte Höhe
  // darunter, wie ein rootMargin für Nachlade-Bilder). Gemeldet wird erst
  // nach „load“: vorher hat NetSurf noch kein Layout (Masse 0).
  const nachLayout = (f) => {
    if (document.readyState === 'complete') setTimeout(f, 0);
    else G.addEventListener('load', () => setTimeout(f, 0), { once: true });
  };
  class ResizeObserver {
    constructor(f) { this._f = f; this._z = new Set(); }
    observe(el) {
      if (this._z.has(el)) return;
      this._z.add(el);
      nachLayout(() => {
        if (!this._z.has(el)) return;
        const r = el.getBoundingClientRect(), g = [{ inlineSize: r.width, blockSize: r.height }];
        this._f([{ target: el, contentRect: r, borderBoxSize: g, contentBoxSize: g, devicePixelContentBoxSize: g }], this);
      });
    }
    unobserve(el) { this._z.delete(el); }
    disconnect() { this._z.clear(); }
  }
  class IntersectionObserver {
    constructor(f, o) { this._f = f; this._z = new Set(); this.root = (o && o.root) || null; this.rootMargin = (o && o.rootMargin) || '0px'; this.thresholds = [].concat((o && o.threshold) || 0); }
    observe(el) {
      if (this._z.has(el)) return;
      this._z.add(el);
      nachLayout(() => {
        if (!this._z.has(el)) return;
        const r = el.getBoundingClientRect(), h = innerHeight, w = innerWidth;
        const sichtbar = (r.width > 0 || r.height > 0) && r.top < h * 2 && r.bottom > 0 && r.left < w && r.right > 0;
        this._f([{ target: el, isIntersecting: sichtbar, intersectionRatio: sichtbar ? 1 : 0, boundingClientRect: r, intersectionRect: sichtbar ? r : rechteck(0, 0, 0, 0), rootBounds: rechteck(0, 0, w, h), time: performance.now() }], this);
      });
    }
    unobserve(el) { this._z.delete(el); }
    disconnect() { this._z.clear(); }
    takeRecords() { return []; }
  }
  G.ResizeObserver = ResizeObserver;
  G.IntersectionObserver = IntersectionObserver;
  G.devicePixelRatio = 2;
  G.scrollTo = G.scroll = (x, y) => {
    const a = N.ansicht();
    if (x !== null && typeof x === 'object') N.rollenNach(x.left ?? a[2], x.top ?? a[3]);
    else N.rollenNach(Number(x) || 0, Number(y) || 0);
  };
  G.scrollBy = (x, y) => {
    const a = N.ansicht();
    if (x !== null && typeof x === 'object') N.rollenNach(a[2] + (x.left || 0), a[3] + (x.top || 0));
    else N.rollenNach(a[2] + (Number(x) || 0), a[3] + (Number(y) || 0));
  };
  // Verlauf: zuerst die Einträge der Seite, dann NetSurfs (B7)
  G.history = {
    get length() { return N.verlaufLaenge() + besuche.length - 1; }, get state() { return besuche[stelle].s; }, scrollRestoration: 'auto',
    back() { this.go(-1); }, forward() { this.go(1); },
    go(n = 0) {
      n = Math.trunc(Number(n) || 0);
      if (n && __ns_verlauf(n)) return;
      N.verlauf(n < 0 ? n + stelle : n && n - (besuche.length - 1 - stelle));
    },
    pushState(s, t, u) { eintragen(s, u, stelle + 1, stelle + 2); }, replaceState(s, t, u) { eintragen(s, u, stelle, besuche.length); },
  };
  G.alert = (t) => N.protokoll('alert', String(t));
  G.confirm = (t) => { N.protokoll('confirm', String(t)); return false; };
  G.prompt = (t) => { N.protokoll('prompt', String(t)); return null; };
  // ESP32-OS hat keinen Druckdienst: print() meldet das in der Konsole
  // (PLAN B7, Abweichungen)
  G.print = () => { N.protokoll('warn', 'print(): kein Drucker'); };
  // NetSurf hat ein Fenster, das immer vorn ist: Fokus ändert nichts
  G.focus = G.blur = () => undefined;
  // Medienabfragen (B7): Fenstergrösse, Ausrichtung, Design des Systems,
  // keine reduzierte Bewegung, Touch (kein Hover, grober Zeiger);
  // „,“ = oder, „and“ = und, „not“ kehrt eine Abfrage um
  const medienPasst = (q) => String(q).split(',').some((teil) => {
    let t = teil.trim().toLowerCase(), nicht = false;
    if (t.startsWith('not ')) { nicht = true; t = t.slice(4); }
    const w = innerWidth, h = innerHeight;
    const ok = t.split(/\s+and\s+/).every((b) => {
      b = b.trim().replace(/^only\s+/, '');
      if (b === '' || b === 'all' || b === 'screen') return true;
      const m = /^\(\s*([a-z-]+)\s*(?::\s*([^)]*?))?\s*\)$/.exec(b);
      if (!m) return false;
      const name = m[1], wert = (m[2] || '').trim();
      const px = parseFloat(wert) * (/r?em$/.test(wert) ? 16 : 1);
      switch (name) {
        case 'min-width': return w >= px;
        case 'max-width': return w <= px;
        case 'min-height': return h >= px;
        case 'max-height': return h <= px;
        case 'width': return w === px;
        case 'height': return h === px;
        case 'orientation': return wert === (w >= h ? 'landscape' : 'portrait');
        case 'prefers-color-scheme': return wert === '' || wert === (N.dunkel() ? 'dark' : 'light');
        case 'prefers-reduced-motion': return wert === 'no-preference';
        case 'hover': case 'any-hover': return wert === 'none';
        case 'pointer': case 'any-pointer': return wert === 'coarse';
        case 'color': return true;
        default: return false;
      }
    });
    return nicht ? !ok : ok;
  });
  // Der Bildschirm ändert sich nie, und wechselt das Design, lädt die Seite
  // neu (c/design.c) – angemeldete Hörer werden darum nie gerufen
  G.matchMedia = (q) => {
    const m = new EventTarget();
    Object.defineProperty(m, 'matches', { get: () => medienPasst(q), configurable: true });
    m.media = q; m.onchange = null;
    m.addListener = (f) => m.addEventListener('change', f);
    m.removeListener = (f) => m.removeEventListener('change', f);
    return m;
  };
  // Berechneter Stil (B7): display, visibility, position, color,
  // background-color, font-size aus NetSurf (N.stil), width/height aus dem
  // Layout (Inhaltsbox), sonst der style-Eintrag
  G.getComputedStyle = (el) => {
    const s = (el && N.stil(el)) || {};
    const m = el && N.masse(el);
    const werte = { display: s.display, visibility: s.visibility, position: s.position, color: s.color,
      'background-color': s.backgroundColor, 'font-size': s.fontSize,
      width: m ? `${m[6]}px` : undefined, height: m ? `${m[7]}px` : undefined };
    const holen = (k) => {
      k = String(k).toLowerCase();
      if (werte[k]) return werte[k];
      return (el && el.getAttribute && stilLesen(el).get(k)) || '';
    };
    return new Proxy({ getPropertyValue: holen }, {
      get(o, k) {
        if (k in o) return o[k];
        if (typeof k !== 'string') return undefined;
        return holen(k.replace(/[A-Z]/g, c => '-' + c.toLowerCase()));
      },
    });
  };
  G.crypto = {
    getRandomValues(a) { const u = new Uint8Array(a.buffer, a.byteOffset, a.byteLength); for (let i = 0; i < u.length; i++) u[i] = N.zufall(); return a; },
    randomUUID() { return '10000000-1000-4000-8000-100000000000'.replace(/[018]/g, (c) => (c ^ (N.zufall() & 15) >> c / 4).toString(16)); },
  };
  G.CSS = { escape: (s) => String(s).replace(/([^\w-])/g, '\\$1'), supports: () => false };

  // Storage: sessionStorage je Seite; localStorage dauerhaft je Herkunft
  // (B7, c/js_quickjs.c: Datei im Datenordner, höchstens 512 KB) – geladen
  // beim Start, geschrieben am Ende der laufenden Aufgabe (Mikroaufgabe:
  // mehrere setItem eines Skripts = ein Schreiben; NetSurf schliesst die
  // alte Seite erst, wenn die nächste schon läuft) und sicherheitshalber
  // beim Schliessen der Seite (__ns_speicher_sichern)
  // Grösse in Byte wie die Datei (UTF-8), nicht in Zeichen
  function utf8Laenge(t) {
    let n = 0;
    for (let i = 0; i < t.length; i++) {
      const c = t.charCodeAt(i);
      if (c < 0x80) n += 1;
      else if (c < 0x800) n += 2;
      else if (c >= 0xD800 && c < 0xDC00) { n += 4; i++; }
      else n += 3;
    }
    return n;
  }
  class Storage {
    constructor(dauerhaft) {
      Object.defineProperty(this, '_m', { value: new Map() });
      Object.defineProperty(this, '_d', { value: { dauerhaft: false, geplant: false }, writable: true });
      if (dauerhaft) {
        const j = N.speicherLesen();
        if (j !== null) {
          this._d.dauerhaft = true;
          try { for (const [k, v] of JSON.parse(j || '[]')) this._m.set(String(k), String(v)); } catch (e) { /* beschädigt: leer beginnen */ }
        }
      }
    }
    get length() { return this._m.size; }
    key(i) { return [...this._m.keys()][i] ?? null; }
    getItem(k) { return this._m.has(String(k)) ? this._m.get(String(k)) : null; }
    setItem(k, v) {
      const alt = this._m.get(String(k));
      this._m.set(String(k), String(v));
      if (this._d.dauerhaft && utf8Laenge(JSON.stringify([...this._m])) > 512 * 1024) {
        if (alt === undefined) this._m.delete(String(k)); else this._m.set(String(k), alt);
        throw new DOMException('localStorage voll (512 KB je Herkunft)', 'QuotaExceededError');
      }
      this._planen();
    }
    removeItem(k) { if (this._m.delete(String(k))) this._planen(); }
    clear() { if (this._m.size) { this._m.clear(); this._planen(); } }
    _planen() {
      if (!this._d.dauerhaft || this._d.geplant) return;
      this._d.geplant = true;
      Promise.resolve().then(() => this._sichern());
    }
    _sichern() {
      if (!this._d.geplant) return;
      this._d.geplant = false;
      if (N.speicherSchreiben(JSON.stringify([...this._m])) === false) console.warn('localStorage: nicht gespeichert');
    }
  }
  G.localStorage = new Storage(true);
  G.sessionStorage = new Storage(false);
  G.__ns_speicher_sichern = () => G.localStorage._sichern();

  // Base64
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  G.btoa = (s) => {
    s = String(s);
    let r = '';
    for (let i = 0; i < s.length; i += 3) {
      const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2);
      if (a > 255 || b > 255 || c > 255) throw new Error('btoa: Zeichen ausserhalb Latin-1');
      const n = (a << 16) | ((b || 0) << 8) | (c || 0);
      r += B64[n >> 18 & 63] + B64[n >> 12 & 63] + (i + 1 < s.length ? B64[n >> 6 & 63] : '=') + (i + 2 < s.length ? B64[n & 63] : '=');
    }
    return r;
  };
  G.atob = (s) => {
    s = String(s).replace(/[\s=]/g, '');
    let r = '';
    for (let i = 0; i < s.length; i += 4) {
      const n = (B64.indexOf(s[i]) << 18) | (B64.indexOf(s[i + 1]) << 12) | ((B64.indexOf(s[i + 2]) & 63) << 6) | (B64.indexOf(s[i + 3]) & 63);
      r += String.fromCharCode(n >> 16 & 255);
      if (i + 2 < s.length) r += String.fromCharCode(n >> 8 & 255);
      if (i + 3 < s.length) r += String.fromCharCode(n & 255);
    }
    return r;
  };

  // fetch / XMLHttpRequest (B7): abgerufen über NetSurf (c/js_quickjs.c,
  // g_abruf) – Cookies und HTTPS wie bei der Seite; fremde Herkunft nur mit
  // Access-Control-Allow-Origin und nur GET, HEAD, POST ohne eigene Köpfe
  // (dafür müsste der Browser zuerst mit OPTIONS fragen).
  const abrufe = new Map();
  let abrufNr = 0;
  G.__ns_abruf = (id, status, typ, text, daten, fehler) => {
    const f = abrufe.get(id);
    if (!f) return;
    abrufe.delete(id);
    f({ status, typ, text, daten, fehler });
  };
  // diese Köpfe setzt nur der Browser
  const KOPF_GESPERRT = /^(accept-(charset|encoding)|connection|content-length|cookie2?|date|expect|host|keep-alive|origin|referer|te|trailer|transfer-encoding|upgrade|via|proxy-.*|sec-.*|access-control-request-.*)$/;
  function abrufen(methode, url, rumpf, kopf, fertig) {
    const id = ++abrufNr;
    abrufe.set(id, fertig);
    let zeilen = '';
    kopf.forEach((v, k) => {
      v = v.trim();
      if (!/^[\w!#$%&'*+.^`|~-]+$/.test(k) || /[\r\n\0]/.test(v)) throw new TypeError(`Ungültiger Kopf: ${k}`);
      if (!KOPF_GESPERRT.test(k)) zeilen += `${k}: ${v}\r\n`;
    });
    if (rumpf != null && !kopf.has('content-type') && (zeilen || !/^(GET|HEAD|POST)$/.test(methode))) {
      zeilen += `content-type: ${rumpf instanceof URLSearchParams ? 'application/x-www-form-urlencoded' : 'text/plain'};charset=UTF-8\r\n`;
    }
    // (mehr passt nicht in den Sendepuffer, c/transport_esp.c)
    if (zeilen.length > 4000) throw new TypeError('Zu lange Köpfe');
    try {
      N.abruf(id, String(url), methode, rumpf == null ? null : String(rumpf), zeilen);
    } catch (e) {
      abrufe.delete(id);
      throw e;
    }
    return id;
  }
  const STATUSTEXT = { 200: 'OK', 201: 'Created', 204: 'No Content', 301: 'Moved Permanently', 302: 'Found', 304: 'Not Modified',
    400: 'Bad Request', 401: 'Unauthorized', 403: 'Forbidden', 404: 'Not Found', 500: 'Internal Server Error', 503: 'Service Unavailable' };
  class Headers {
    constructor(init) {
      Object.defineProperty(this, '_m', { value: new Map() });
      if (init instanceof Headers) init.forEach((v, k) => this.set(k, v));
      else if (Array.isArray(init)) for (const [k, v] of init) this.append(k, v);
      else if (init) for (const k of Object.keys(init)) this.append(k, init[k]);
    }
    get(k) { const v = this._m.get(String(k).toLowerCase()); return v === undefined ? null : v; }
    has(k) { return this._m.has(String(k).toLowerCase()); }
    set(k, v) { this._m.set(String(k).toLowerCase(), String(v)); }
    append(k, v) { const a = this.get(k); this.set(k, a === null ? v : `${a}, ${v}`); }
    delete(k) { this._m.delete(String(k).toLowerCase()); }
    forEach(f, t) { for (const [k, v] of this._m) f.call(t, v, k, this); }
    keys() { return this._m.keys(); }
    values() { return this._m.values(); }
    entries() { return this._m.entries(); }
    [Symbol.iterator]() { return this._m.entries(); }
  }
  class Request {
    constructor(input, init = {}) {
      this.url = input instanceof Request ? input.url : new URL(String(input), location.href).href;
      this.method = String(init.method || (input instanceof Request ? input.method : 'GET')).toUpperCase();
      this.headers = new Headers(init.headers || (input instanceof Request ? input.headers : undefined));
      this.body = init.body !== undefined ? init.body : (input instanceof Request ? input.body : null);
    }
  }
  class Response {
    constructor(body = null, init = {}) {
      this.status = init.status === undefined ? 200 : init.status;
      this.statusText = init.statusText !== undefined ? init.statusText : (STATUSTEXT[this.status] || '');
      this.headers = new Headers(init.headers);
      this.url = init.url || '';
      this.type = 'basic';
      this.redirected = false;
      Object.defineProperty(this, '_text', { value: body === null ? '' : String(body), writable: true });
      Object.defineProperty(this, '_daten', { value: init._daten || null, writable: true });
      Object.defineProperty(this, '_gelesen', { value: false, writable: true });
    }
    get ok() { return this.status >= 200 && this.status < 300; }
    get bodyUsed() { return this._gelesen; }
    _lesen() {
      if (this._gelesen) return Promise.reject(new TypeError('Response: Inhalt schon gelesen'));
      this._gelesen = true;
      return Promise.resolve();
    }
    text() { return this._lesen().then(() => this._text); }
    json() { return this.text().then(t => JSON.parse(t)); }
    arrayBuffer() { return this._lesen().then(() => this._daten ? this._daten.slice(0) : new ArrayBuffer(0)); }
    clone() { return new Response(this._text, { status: this.status, statusText: this.statusText, headers: this.headers, url: this.url, _daten: this._daten }); }
  }
  G.fetch = (input, init = {}) => new Promise((ja, nein) => {
    const r = new Request(input, init);
    const sig = init.signal;
    if (sig && sig.aborted) { nein(sig.reason ?? new DOMException('Abgebrochen', 'AbortError')); return; }
    try {
      const id = abrufen(r.method, r.url, r.body, r.headers, (a) => {
        if (sig && sig.removeEventListener) sig.removeEventListener('abort', stopp);
        if (a.fehler !== null) { nein(new TypeError(`Failed to fetch: ${a.fehler}`)); return; }
        const h = new Headers();
        if (a.typ) h.set('content-type', a.typ);
        ja(new Response(a.text, { status: a.status, headers: h, url: r.url, _daten: a.daten }));
      });
      // Abbruch: Abruf in NetSurf stoppen, Antwort kommt nicht mehr
      function stopp() { abrufe.delete(id); N.abrufStoppen(id); nein(sig.reason ?? new DOMException('Abgebrochen', 'AbortError')); }
      if (sig && sig.addEventListener) sig.addEventListener('abort', stopp);
    } catch (e) { nein(e); }
  });
  class DOMException extends Error { constructor(m = '', n = 'Error') { super(m); this.name = n; } }

  class XMLHttpRequest extends EventTarget {
    constructor() {
      super();
      this.readyState = 0; this.status = 0; this.statusText = ''; this.responseType = ''; this.responseURL = '';
      this.responseText = ''; this.response = ''; this.timeout = 0; this.withCredentials = false;
      Object.defineProperty(this, '_k', { value: { kopf: new Headers(), id: 0, typ: null }, writable: true });
    }
    open(methode, url, async = true) {
      if (async === false) throw new DOMException('synchrones XMLHttpRequest wird nicht unterstützt', 'InvalidAccessError');
      this._k = { kopf: new Headers(), id: 0, typ: null, methode: String(methode).toUpperCase(), url: new URL(String(url), location.href).href };
      this.readyState = 1; this.status = 0; this.responseText = ''; this.response = '';
      this._ereignis('readystatechange');
    }
    setRequestHeader(k, v) { if (this.readyState !== 1) throw new DOMException('setRequestHeader vor open', 'InvalidStateError'); this._k.kopf.append(k, v); }
    getResponseHeader(k) { return String(k).toLowerCase() === 'content-type' ? this._k.typ : null; }
    getAllResponseHeaders() { return this._k.typ ? `content-type: ${this._k.typ}\r\n` : ''; }
    // Zeichensatz der Antwort vorgeben (charset=… im MIME-Typ): ausser
    // UTF-8 werden die Bytes einzeln als Zeichen gelesen (Latin-1,
    // x-user-defined für Binärdaten)
    overrideMimeType(m) {
      if (this.readyState >= 3) throw new DOMException('overrideMimeType nach dem Laden', 'InvalidStateError');
      this._k.mime = String(m);
    }
    abort() { if (this._k.id) { abrufe.delete(this._k.id); N.abrufStoppen(this._k.id); this._k.id = 0; } this.readyState = 0; this._ereignis('abort'); this._ereignis('loadend'); }
    _ereignis(typ) {
      const ev = new Event(typ);
      this.dispatchEvent(ev);
      const h = this[`on${typ}`];
      if (typeof h === 'function') { try { h.call(this, ev); } catch (e) { melden(e); } }
    }
    send(rumpf = null) {
      if (this.readyState !== 1) throw new DOMException('send vor open', 'InvalidStateError');
      this._ereignis('loadstart');
      try {
        this._k.id = abrufen(this._k.methode, this._k.url, rumpf, this._k.kopf, (a) => {
          this._k.id = 0;
          if (a.fehler !== null) {
            this.readyState = 4; this.status = 0;
            this._ereignis('readystatechange'); this._ereignis('error'); this._ereignis('loadend');
            return;
          }
          this._k.typ = a.typ;
          this.status = a.status; this.statusText = STATUSTEXT[a.status] || ''; this.responseURL = this._k.url;
          this.readyState = 2; this._ereignis('readystatechange');
          this.readyState = 3; this._ereignis('readystatechange');
          const zs = (/charset\s*=\s*"?([^";]+)/i.exec(this._k.mime || '') || [])[1];
          if (zs && !/^utf-?8$/i.test(zs.trim()) && a.daten) {
            const b = new Uint8Array(a.daten);
            let s = '';
            for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192));
            a.text = s;
          }
          this.responseText = a.text;
          if (this.responseType === 'json') { try { this.response = JSON.parse(a.text); } catch (e) { this.response = null; } }
          else if (this.responseType === 'arraybuffer') this.response = a.daten;
          else this.response = a.text;
          this.readyState = 4;
          this._ereignis('readystatechange'); this._ereignis('load'); this._ereignis('loadend');
        });
      } catch (e) {
        this.readyState = 4;
        setTimeout(() => { this._ereignis('readystatechange'); this._ereignis('error'); this._ereignis('loadend'); }, 0);
      }
    }
  }
  Object.assign(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
  // Abbrechen: das Signal meldet „abort“, laufende Abrufe stoppen (B7)
  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null; }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    _abbrechen(grund) {
      if (this.aborted) return;
      this.aborted = true;
      this.reason = grund === undefined ? new DOMException('Abgebrochen', 'AbortError') : grund;
      const ev = new Event('abort');
      this.dispatchEvent(ev);
      if (typeof this.onabort === 'function') { try { this.onabort.call(this, ev); } catch (e) { melden(e); } }
    }
    static abort(grund) { const s = new AbortSignal(); s._abbrechen(grund); return s; }
    static timeout(ms) { const s = new AbortSignal(); setTimeout(() => s._abbrechen(new DOMException('Zeit abgelaufen', 'TimeoutError')), ms); return s; }
  }
  class AbortController { constructor() { this.signal = new AbortSignal(); } abort(grund) { this.signal._abbrechen(grund); } }

  // Seltenes liegt in js/nachschub.js: erst beim ersten Zugriff übersetzt
  let nachschub;
  function mehr(k) { return (nachschub ??= N.nachschub()(G, feldArt))[k]; }
  for (const k of ['Intl', 'FormData', 'NodeFilter', 'TreeWalker', 'NodeIterator', 'Range', 'structuredClone', 'TextEncoder', 'TextDecoder']) Object.defineProperty(G, k, {
    configurable: true,
    get: () => mehr(k),
    set(v) { Object.defineProperty(G, k, { value: v, writable: true, configurable: true }); },
  });
  G.getSelection = () => mehr('auswahl');
  Number.prototype.toLocaleString = function (l, o) { return mehr('zahl')(this, l, o); };
  Date.prototype.toLocaleDateString = function (l, o) { return mehr('datum')(this, l, o, true, false); };
  Date.prototype.toLocaleTimeString = function (l, o) { return mehr('datum')(this, l, o, false, true); };
  Date.prototype.toLocaleString = function (l, o) { return mehr('datum')(this, l, o, true, true); };

  // Klassen und Fensterobjekte global
  Object.assign(G, {
    EventTarget, Event, CustomEvent, UIEvent, MouseEvent, KeyboardEvent, FocusEvent, InputEvent,
    Node, CharacterData, Text, Comment, Element, HTMLElement, Document, HTMLDocument: Document, DocumentFragment,
    DocumentType, DOMParser, MutationObserver, SVGElement: class extends Element {}, NodeList, HTMLCollection: NodeList, DOMTokenList, Storage,
    Headers, Request, Response, XMLHttpRequest, AbortController, AbortSignal, DOMException,
    document, window: G, self: G, top: G, parent: G, frames: G, globalThis: G,
  });
  for (const t of ['Div', 'Span', 'Anchor', 'Image', 'Input', 'Button', 'Form', 'Select', 'Option', 'TextArea', 'Script', 'Style', 'Link',
    'Meta', 'Body', 'Head', 'Html', 'Paragraph', 'Heading', 'UList', 'OList', 'LI', 'Table', 'TableRow', 'TableCell', 'Label', 'IFrame',
    'Canvas', 'Video', 'Audio', 'Template', 'Pre', 'BR', 'HR', 'Title', 'Media', 'Unknown', 'FieldSet', 'Picture', 'Source', 'Slot', 'Dialog', 'Details', 'Object', 'Embed', 'Track', 'TableSection']) G[`HTML${t}Element`] = HTMLElement;
  for (const t of ['Pointer', 'Wheel', 'Drag']) G[t + 'Event'] = class extends MouseEvent { constructor(a, i) { super(a, i); Object.assign(this, { pointerId: 1, pointerType: 'mouse', deltaX: 0, deltaY: 0, deltaMode: 0 }, i); } };
  for (const t of ['Touch', 'Composition']) G[t + 'Event'] = class extends UIEvent { constructor(a, i) { super(a, i); Object.assign(this, { touches: [], changedTouches: [], targetTouches: [] }, i); } };
  for (const t of ['Animation', 'Transition', 'Error', 'PromiseRejection', 'PopState', 'HashChange', 'Message', 'Storage', 'Submit', 'Progress', 'PageTransition', 'Clipboard', 'Toggle'])
    G[t + 'Event'] = class extends Event { constructor(a, i) { super(a, i); for (const k of Object.keys(i || {})) if (!(k in this)) this[k] = i[k]; } };
  // Eigene Elemente: Wir nehmen die Anmeldung an, bauen sie aber nicht um. Ihr
  // Inhalt aus dem HTML bleibt stehen, und das Skript läuft weiter.
  const eigene = new Map();
  G.customElements = { define(n, k) { eigene.set(n, k); }, get: (n) => eigene.get(n), whenDefined: (n) => eigene.has(n) ? Promise.resolve(eigene.get(n)) : new Promise(() => { }), upgrade() { } };
  G.PerformanceObserver = class { observe() { } disconnect() { } takeRecords() { return []; } static get supportedEntryTypes() { return []; } };
  G.XMLSerializer = class { serializeToString(n) { return serialisieren(n); } };
  G.visualViewport = Object.assign(new EventTarget(), { scale: 1, offsetLeft: 0, offsetTop: 0, pageLeft: 0, pageTop: 0 });
  for (const k of ['width', 'height']) Object.defineProperty(G.visualViewport, k, { get: () => N.ansicht()[k === 'width' ? 0 : 1] });
  Object.assign(G, { closed: false, opener: null, name: '', status: '', length: 0, isSecureContext: N.adresse().startsWith('https:'), open: fenster, close() { }, stop() { }, reportError: melden });
  // Ein neues Fenster gibt es nicht: Nach einem Tippen öffnet es hier, von
  // allein (Werbung) gar nicht
  function fenster(u) { if (u && performance.now() - getippt < 1000) location.href = new URL(u, document.baseURI).href; return null; }
  // Alte Namen am Ereignis
  for (const E of [Event, NativesEreignis]) Object.defineProperties(E.prototype, {
    srcElement: { configurable: true, get() { return this.target; } },
    returnValue: { configurable: true, get() { return !this.defaultPrevented; }, set(v) { if (v === false) this.preventDefault(); } },
    cancelBubble: { configurable: true, get() { return !!this[STOPP]; }, set(v) { if (v) this.stopPropagation(); } },
  });
  // Was c/js_quickjs.c hier ruft, ersetzt keine Seite
  for (const k of Object.keys(G)) if (k.startsWith('__ns_')) Object.defineProperty(G, k, { writable: false, configurable: false, enumerable: false });
  onDefinieren(Object.getPrototypeOf(G) === Object.prototype ? G : G);
  Object.setPrototypeOf(G, EventTarget.prototype);
})();
