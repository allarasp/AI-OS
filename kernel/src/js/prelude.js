// The browser side of JavaScript in AI-OS: the DOM and window APIs, built
// on the native functions in kernel/src/js/dom.rs (globals __n_*, which
// this prelude takes and hides). Nodes live in the browser's DOM; a JS
// object wraps each node id. Runs once per page before its scripts.
(function (G) {
'use strict';
const N = {};
for (const k of Object.getOwnPropertyNames(G)) {
    if (k.startsWith('__n_')) { N[k.slice(4)] = G[k]; delete G[k]; }
}
const ID = Symbol('node');
// every change to the tree bumps this (live NodeLists recompute after it)
let mutGen = 0;
for (const k of ['insert', 'remove', 'set_text']) {
    const f = N[k];
    N[k] = (...a) => { mutGen++; return f(...a); };
}
const L = Symbol('listeners');
const def = (o, props) => { for (const k in props) Object.defineProperty(o, k, Object.assign({ configurable: true, enumerable: false }, props[k])); };
const getter = (o, k, g, s) => Object.defineProperty(o, k, { get: g, set: s, configurable: true, enumerable: true });
const list = (a) => { a.item = (i) => a[i] ?? null; return a; };
const camel = (s) => s.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
const kebab = (s) => s.startsWith('--') ? s : s.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase()).replace(/^(webkit|moz|ms)-/, '-$1-');
const reportError = (e) => {
    try { N.log('error', (e && e.stack) ? (e.message + '\n' + e.stack) : String(e)); } catch (_) {}
    try {
        const ev = new ErrorEvent('error', { message: e && e.message, error: e, cancelable: true });
        window.dispatchEvent(ev);
    } catch (_) {}
};

// ------------------------------------------------------------- events

class Event {
    constructor(type, init = {}) {
        this.type = String(type);
        this.bubbles = !!init.bubbles;
        this.cancelable = !!init.cancelable;
        this.composed = !!init.composed;
        this.defaultPrevented = false;
        this.target = null;
        this.currentTarget = null;
        this.eventPhase = 0;
        this.timeStamp = N.now();
        this.isTrusted = false;
        this._stop = false;
        this._stopNow = false;
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = true; this._stopNow = true; }
    composedPath() { return this._path ? this._path.slice() : []; }
    get returnValue() { return !this.defaultPrevented; }
    set returnValue(v) { if (!v) this.preventDefault(); }
    get srcElement() { return this.target; }
    initEvent(type, bubbles, cancelable) { this.type = type; this.bubbles = !!bubbles; this.cancelable = !!cancelable; }
}
Event.NONE = 0; Event.CAPTURING_PHASE = 1; Event.AT_TARGET = 2; Event.BUBBLING_PHASE = 3;
class CustomEvent extends Event { constructor(t, i = {}) { super(t, i); this.detail = i.detail ?? null; } initCustomEvent(t, b, c, d) { this.initEvent(t, b, c); this.detail = d; } }
class UIEvent extends Event { constructor(t, i = {}) { super(t, i); this.view = i.view ?? null; this.detail = i.detail ?? 0; } }
class MouseEvent extends UIEvent {
    constructor(t, i = {}) {
        super(t, i);
        for (const k of ['screenX', 'screenY', 'clientX', 'clientY', 'button', 'buttons', 'movementX', 'movementY']) this[k] = i[k] ?? 0;
        for (const k of ['ctrlKey', 'shiftKey', 'altKey', 'metaKey']) this[k] = !!i[k];
        this.relatedTarget = i.relatedTarget ?? null;
    }
    get pageX() { return this.clientX; } get pageY() { return this.clientY + window.scrollY; }
    get offsetX() { return this.clientX; } get offsetY() { return this.clientY; }
    get x() { return this.clientX; } get y() { return this.clientY; }
    get which() { return this.button + 1; }
    getModifierState() { return false; }
}
class PointerEvent extends MouseEvent { constructor(t, i = {}) { super(t, i); this.pointerId = i.pointerId ?? 1; this.pointerType = i.pointerType ?? 'mouse'; this.isPrimary = true; this.width = 1; this.height = 1; this.pressure = 0; } }
class WheelEvent extends MouseEvent { constructor(t, i = {}) { super(t, i); this.deltaX = i.deltaX ?? 0; this.deltaY = i.deltaY ?? 0; this.deltaZ = 0; this.deltaMode = 0; } }
class KeyboardEvent extends UIEvent {
    constructor(t, i = {}) {
        super(t, i);
        this.key = i.key ?? ''; this.code = i.code ?? ''; this.location = 0; this.repeat = !!i.repeat; this.isComposing = false;
        for (const k of ['ctrlKey', 'shiftKey', 'altKey', 'metaKey']) this[k] = !!i[k];
        this.keyCode = i.keyCode ?? (this.key.length === 1 ? this.key.toUpperCase().charCodeAt(0) : ({ Enter: 13, Escape: 27, Backspace: 8, Tab: 9, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, ' ': 32 })[this.key] ?? 0);
        this.which = this.keyCode; this.charCode = t === 'keypress' ? this.keyCode : 0;
    }
    getModifierState() { return false; }
}
class InputEvent extends UIEvent { constructor(t, i = {}) { super(t, i); this.data = i.data ?? null; this.inputType = i.inputType ?? 'insertText'; this.isComposing = false; } }
class FocusEvent extends UIEvent { constructor(t, i = {}) { super(t, i); this.relatedTarget = i.relatedTarget ?? null; } }
class SubmitEvent extends Event { constructor(t, i = {}) { super(t, i); this.submitter = i.submitter ?? null; } }
class ErrorEvent extends Event { constructor(t, i = {}) { super(t, i); this.message = i.message ?? ''; this.error = i.error ?? null; this.filename = i.filename ?? ''; this.lineno = i.lineno ?? 0; this.colno = i.colno ?? 0; } }
class MessageEvent extends Event { constructor(t, i = {}) { super(t, i); this.data = i.data; this.origin = i.origin ?? ''; this.source = i.source ?? null; this.ports = []; this.lastEventId = ''; } }
class ProgressEvent extends Event { constructor(t, i = {}) { super(t, i); this.lengthComputable = !!i.lengthComputable; this.loaded = i.loaded ?? 0; this.total = i.total ?? 0; } }
class PopStateEvent extends Event { constructor(t, i = {}) { super(t, i); this.state = i.state ?? null; } }
class HashChangeEvent extends Event { constructor(t, i = {}) { super(t, i); this.oldURL = i.oldURL ?? ''; this.newURL = i.newURL ?? ''; } }
class PageTransitionEvent extends Event { constructor(t, i = {}) { super(t, i); this.persisted = false; } }
class AnimationEvent extends Event {}
class TransitionEvent extends Event {}
class TouchEvent extends UIEvent { constructor(t, i = {}) { super(t, i); this.touches = []; this.targetTouches = []; this.changedTouches = []; } }
class PromiseRejectionEvent extends Event { constructor(t, i = {}) { super(t, i); this.promise = i.promise; this.reason = i.reason; } }
class StorageEvent extends Event {}

class EventTarget {
    addEventListener(type, fn, opt) {
        if (!fn) return;
        const capture = typeof opt === 'boolean' ? opt : !!(opt && opt.capture);
        const once = !!(opt && typeof opt === 'object' && opt.once);
        const signal = opt && typeof opt === 'object' ? opt.signal : null;
        if (signal && signal.aborted) return;
        const m = this[L] || (Object.defineProperty(this, L, { value: new Map() }), this[L]);
        let a = m.get(type);
        if (!a) m.set(type, a = []);
        if (a.some((l) => l.fn === fn && l.capture === capture)) return;
        const l = { fn, capture, once };
        a.push(l);
        if (signal) signal.addEventListener('abort', () => this.removeEventListener(type, fn, capture));
    }
    removeEventListener(type, fn, opt) {
        const capture = typeof opt === 'boolean' ? opt : !!(opt && opt.capture);
        const a = this[L] && this[L].get(type);
        if (!a) return;
        const i = a.findIndex((l) => l.fn === fn && l.capture === capture);
        if (i >= 0) { a[i].removed = true; a.splice(i, 1); }
    }
    dispatchEvent(ev) {
        // path: target, its ancestors, the document, the window
        const path = [];
        for (let n = this; n; n = n === document ? window : (n === window ? null : (n.parentNode || (n[ID] !== undefined && n !== document && n.isConnected ? null : null)))) {
            path.push(n);
            if (n === window) break;
            if (!n.parentNode && n !== document) { if (n !== this) break; else break; }
        }
        // connected nodes end at document → window
        if (this !== window && this.isConnected && path[path.length - 1] === document) path.push(window);
        else if (this !== window && this !== document && this.isConnected && !path.includes(document)) { path.push(document); path.push(window); }
        ev.target = this;
        ev._path = path;
        const call = (node, phase) => {
            const a = node[L] && node[L].get(ev.type);
            ev.currentTarget = node;
            ev.eventPhase = node === this ? 2 : phase;
            if (a) {
                for (const l of a.slice()) {
                    if (l.removed) continue;
                    if (node !== this && (phase === 1) !== l.capture) continue;
                    if (l.once) node.removeEventListener(ev.type, l.fn, l.capture);
                    try {
                        if (typeof l.fn === 'function') l.fn.call(node, ev);
                        else if (l.fn && typeof l.fn.handleEvent === 'function') l.fn.handleEvent(ev);
                    } catch (e) { reportError(e); }
                    if (ev._stopNow) return;
                }
            }
            // on<type> handler property or attribute (once per node, bubble/target)
            if (phase !== 1 || node === this) {
                const h = handlerOf(node, ev.type);
                if (h && !(phase === 1 && node === this && ev._didHandler)) {
                    if (node === this) ev._didHandler = true;
                    try {
                        const r = h.call(node, ev);
                        if (r === false) ev.preventDefault();
                    } catch (e) { reportError(e); }
                }
            }
        };
        for (let i = path.length - 1; i > 0 && !ev._stop; i--) call(path[i], 1);
        if (!ev._stop) call(this, 2);
        if (ev.bubbles) for (let i = 1; i < path.length && !ev._stop; i++) call(path[i], 3);
        ev.currentTarget = null;
        ev.eventPhase = 0;
        return !ev.defaultPrevented;
    }
}
const handlers = new WeakMap();
function handlerOf(node, type) {
    const own = Object.getOwnPropertyDescriptor(node, 'on' + type);
    if (own && typeof own.value === 'function') return own.value;
    const hm = handlers.get(node);
    if (hm && hm['on' + type]) return hm['on' + type];
    if (node && node[ID] !== undefined && N.kind(node[ID]) === 1) {
        const code = N.attr(node[ID], 'on' + type);
        if (code) {
            try {
                // eslint-disable-next-line no-new-func
                const f = new Function('event', 'with (this) { ' + code + '\n}');
                return f;
            } catch (e) { reportError(e); }
        }
    }
    return null;
}

// --------------------------------------------------------------- nodes

const cache = new Map();
let upgrading = -1;
const custom = new Map();
function W(id) {
    if (id === undefined || id === null || id < 0) return null;
    let w = cache.get(id);
    if (w) return w;
    const k = N.kind(id);
    if (k === 9) w = document;
    else if (k === 1) {
        const tag = N.tag(id);
        const CE = custom.get(tag);
        if (CE) {
            // a defined custom element: run its constructor on this node
            upgrading = id;
            let made = null;
            try { made = new CE(); } catch (e) { reportError(e); }
            upgrading = -1;
            if (made && made[ID] === id) return made;
            cache.delete(id);
        }
        const C = CE || TAGS[tag] || HTMLElement;
        w = Object.create(C.prototype);
    } else if (k === 3) w = Object.create(Text.prototype);
    else if (k === 8) w = Object.create(Comment.prototype);
    else return null;
    Object.defineProperty(w, ID, { value: id });
    cache.set(id, w);
    return w;
}
const idOf = (n) => {
    if (n === null || n === undefined || n[ID] === undefined) throw new TypeError('parameter is not a Node');
    return n[ID];
};
const wrapAll = (ids) => list(ids.map(W));
// a live NodeList / HTMLCollection of a node's children
class NodeList {
    item(i) { return this[i] ?? null; }
    forEach(f, t) { for (let i = 0; i < this.length; i++) f.call(t, this[i], i, this); }
    entries() { return Array.from(this).entries(); }
    keys() { return Array.from(this).keys(); }
    values() { return Array.from(this).values(); }
    namedItem(n) { return Array.from(this).find((e) => e.id === n || (e.getAttribute && e.getAttribute('name') === n)) || null; }
}
function liveKids(node, elementsOnly) {
    let gen = -1, arr = null;
    const get = () => {
        if (gen !== mutGen) { arr = N.kids(node[ID], elementsOnly).map(W); gen = mutGen; }
        return arr;
    };
    return new Proxy(new NodeList(), {
        get(t, p) {
            if (typeof p === 'string') {
                if (p === 'length') return get().length;
                const c = p.charCodeAt(0);
                if (c >= 48 && c <= 57) return get()[+p];
            } else if (p === Symbol.iterator) return () => get()[Symbol.iterator]();
            return t[p];
        },
        has(t, p) { if (typeof p === 'string' && /^\d+$/.test(p)) return +p < get().length; return p in t; },
        ownKeys() { return [...get().keys()].map(String).concat(['length']); },
        getOwnPropertyDescriptor(t, p) {
            if (p === 'length') return { value: get().length, writable: false, enumerable: false, configurable: true };
            if (typeof p === 'string' && /^\d+$/.test(p) && +p < get().length) return { value: get()[+p], writable: false, enumerable: true, configurable: true };
            return undefined;
        },
    });
}
function toNode(x) {
    if (x instanceof Node) return x;
    return document.createTextNode(String(x));
}

class Node extends EventTarget {
    get nodeType() { return N.kind(this[ID]); }
    get nodeName() { const k = this.nodeType; return k === 1 ? this.tagName : k === 3 ? '#text' : k === 8 ? '#comment' : k === 11 ? '#document-fragment' : '#document'; }
    get parentNode() { const p = N.parent(this[ID]); return p < 0 ? null : W(p); }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    get childNodes() { const s = state(this); return s.cn || (s.cn = liveKids(this, false)); }
    get firstChild() { const k = N.kids(this[ID], false); return k.length ? W(k[0]) : null; }
    get lastChild() { const k = N.kids(this[ID], false); return k.length ? W(k[k.length - 1]) : null; }
    get nextSibling() { return W(N.sib(this[ID], 1, false)); }
    get previousSibling() { return W(N.sib(this[ID], -1, false)); }
    get ownerDocument() { return this === document ? null : document; }
    get isConnected() { let n = this[ID]; for (let i = 0; i < 4096 && n > 0; i++) n = N.parent(n); return n === 0; }
    get textContent() { const k = this.nodeType; return k === 9 ? null : (k === 3 || k === 8) ? N.data(this[ID]) : N.text(this[ID]); }
    set textContent(v) { N.set_text(this[ID], v === null || v === undefined ? '' : String(v)); }
    get nodeValue() { const k = this.nodeType; return (k === 3 || k === 8) ? N.data(this[ID]) : null; }
    set nodeValue(v) { const k = this.nodeType; if (k === 3 || k === 8) N.set_text(this[ID], String(v)); }
    hasChildNodes() { return N.kids(this[ID], false).length > 0; }
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; }
    contains(o) { if (!o) return false; for (let n = o; n; n = n.parentNode) if (n === this) return true; return false; }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
        if (c instanceof DocumentFragment) {
            for (const k of c.childNodes) this.insertBefore(k, ref);
            return c;
        }
        N.insert(this[ID], idOf(c), ref ? idOf(ref) : -1);
        if (c instanceof Element) connected(c);
        return c;
    }
    removeChild(c) { if (c.parentNode !== this) throw new DOMException('The node to be removed is not a child of this node.', 'NotFoundError'); N.remove(idOf(c)); return c; }
    replaceChild(n, old) { this.insertBefore(n, old); this.removeChild(old); return old; }
    cloneNode(deep) { return W(N.clone(this[ID], !!deep)); }
    isSameNode(o) { return o === this; }
    isEqualNode(o) { return !!o && o.nodeType === this.nodeType && (this.nodeType === 1 ? o.outerHTML === this.outerHTML : o.textContent === this.textContent); }
    compareDocumentPosition(o) {
        if (o === this) return 0;
        if (this.contains(o)) return 4 | 16;
        if (o.contains(this)) return 2 | 8;
        const all = N.query(0, '*', false);
        const a = all.indexOf(this[ID]), b = all.indexOf(o[ID]);
        if (a < 0 || b < 0) return 1 | 32;
        return b > a ? 4 : 2;
    }
    normalize() {}
    lookupNamespaceURI() { return null; }
}
Object.assign(Node, { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11, DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16 });

// children helpers shared by Element, Document, DocumentFragment
const ParentNode = {
    children: { get() { const s = state(this); return s.ch || (s.ch = liveKids(this, true)); } },
    childElementCount: { get() { return N.kids(this[ID], true).length; } },
    firstElementChild: { get() { const k = N.kids(this[ID], true); return k.length ? W(k[0]) : null; } },
    lastElementChild: { get() { const k = N.kids(this[ID], true); return k.length ? W(k[k.length - 1]) : null; } },
    querySelector: { value(s) { const r = N.query(this[ID], String(s), true); return r.length ? W(r[0]) : null; } },
    querySelectorAll: { value(s) { return wrapAll(N.query(this[ID], String(s), false)); } },
    getElementsByTagName: { value(t) { return wrapAll(N.by_tag(this[ID], String(t))); } },
    getElementsByClassName: { value(c) { const cs = String(c).trim().split(/\s+/).filter(Boolean); if (!cs.length) return list([]); return wrapAll(N.query(this[ID], cs.map((x) => '.' + CSS.escape(x)).join(''), false)); } },
    append: { value(...ns) { for (const n of ns) this.appendChild(toNode(n)); } },
    prepend: { value(...ns) { const f = this.firstChild; for (const n of ns) this.insertBefore(toNode(n), f); } },
    replaceChildren: { value(...ns) { for (const c of this.childNodes) N.remove(c[ID]); this.append(...ns); } },
};
const ChildNode = {
    remove: { value() { if (N.parent(this[ID]) >= 0) N.remove(this[ID]); } },
    before: { value(...ns) { const p = this.parentNode; if (p) for (const n of ns) p.insertBefore(toNode(n), this); } },
    after: { value(...ns) { const p = this.parentNode; if (!p) return; const next = this.nextSibling; for (const n of ns) p.insertBefore(toNode(n), next); } },
    replaceWith: { value(...ns) { const p = this.parentNode; if (!p) return; const next = this.nextSibling; N.remove(this[ID]); for (const n of ns) p.insertBefore(toNode(n), next); } },
    nextElementSibling: { get() { return W(N.sib(this[ID], 1, true)); } },
    previousElementSibling: { get() { return W(N.sib(this[ID], -1, true)); } },
};

class CharacterData extends Node {
    get data() { return N.data(this[ID]); }
    set data(v) { N.set_text(this[ID], String(v)); }
    get length() { return this.data.length; }
    appendData(s) { this.data += s; }
    substringData(o, n) { return this.data.substr(o, n); }
    replaceData(o, n, s) { const d = this.data; this.data = d.slice(0, o) + s + d.slice(o + n); }
    insertData(o, s) { this.replaceData(o, 0, s); }
    deleteData(o, n) { this.replaceData(o, n, ''); }
}
class Text extends CharacterData {
    constructor(s = '') { super(); return document.createTextNode(s); }
    get wholeText() { return this.data; }
    splitText(o) { const t = document.createTextNode(this.data.slice(o)); this.data = this.data.slice(0, o); this.after(t); return t; }
}
class Comment extends CharacterData { constructor(s = '') { super(); return document.createComment(s); } }
def(CharacterData.prototype, ChildNode);

// ----------------------------------------------------------- elements

class DOMTokenList {
    constructor(el, attr) { this._el = el; this._attr = attr; }
    _get() { return (this._el.getAttribute(this._attr) || '').split(/\s+/).filter(Boolean); }
    _set(a) { this._el.setAttribute(this._attr, a.join(' ')); }
    get length() { return this._get().length; }
    get value() { return this._el.getAttribute(this._attr) || ''; }
    set value(v) { this._el.setAttribute(this._attr, v); }
    item(i) { return this._get()[i] ?? null; }
    contains(c) { return this._get().includes(String(c)); }
    add(...cs) { const a = this._get(); for (const c of cs) if (!a.includes(c)) a.push(String(c)); this._set(a); }
    remove(...cs) { this._set(this._get().filter((x) => !cs.includes(x))); }
    toggle(c, force) { const has = this.contains(c); const on = force === undefined ? !has : !!force; if (on && !has) this.add(c); if (!on && has) this.remove(c); return on; }
    replace(a, b) { const l = this._get(); const i = l.indexOf(a); if (i < 0) return false; l[i] = b; this._set(l); return true; }
    supports() { return true; }
    forEach(f, t) { this._get().forEach(f, t); }
    keys() { return this._get().keys(); }
    values() { return this._get().values(); }
    entries() { return this._get().entries(); }
    [Symbol.iterator]() { return this._get()[Symbol.iterator](); }
    toString() { return this.value; }
}

function parseStyle(s) {
    const m = new Map();
    for (const part of (s || '').split(';')) {
        const i = part.indexOf(':');
        if (i < 0) continue;
        const k = part.slice(0, i).trim().toLowerCase();
        let v = part.slice(i + 1).trim();
        let imp = false;
        if (/!\s*important$/i.test(v)) { imp = true; v = v.replace(/!\s*important$/i, '').trim(); }
        if (k) m.set(k, [v, imp]);
    }
    return m;
}
function styleProxy(el) {
    const read = () => parseStyle(el.getAttribute('style'));
    const write = (m) => { const s = [...m].map(([k, [v, imp]]) => k + ': ' + v + (imp ? ' !important' : '')).join('; '); if (s) el.setAttribute('style', s); else el.removeAttribute('style'); };
    const api = {
        getPropertyValue(k) { const e = read().get(String(k).toLowerCase()); return e ? e[0] : ''; },
        getPropertyPriority(k) { const e = read().get(String(k).toLowerCase()); return e && e[1] ? 'important' : ''; },
        setProperty(k, v, pr) { const m = read(); k = String(k).toLowerCase(); if (v === null || v === undefined || v === '') m.delete(k); else m.set(k, [String(v), pr === 'important']); write(m); },
        removeProperty(k) { const m = read(); k = String(k).toLowerCase(); const old = m.get(k); m.delete(k); write(m); return old ? old[0] : ''; },
        item(i) { return [...read().keys()][i] || ''; },
        get length() { return read().size; },
        get cssText() { return el.getAttribute('style') || ''; },
        set cssText(v) { el.setAttribute('style', String(v)); },
    };
    return new Proxy(api, {
        get(t, p) {
            if (p in t) { const d = Object.getOwnPropertyDescriptor(t, p); return d && d.get ? d.get.call(t) : t[p]; }
            if (typeof p !== 'string') return undefined;
            if (/^\d+$/.test(p)) return t.item(+p);
            return t.getPropertyValue(p === 'cssFloat' ? 'float' : kebab(p));
        },
        set(t, p, v) {
            if (p === 'cssText') { t.cssText = v; return true; }
            if (typeof p !== 'string') return true;
            t.setProperty(p === 'cssFloat' ? 'float' : kebab(p), v === null ? '' : String(v));
            return true;
        },
        has(t, p) { return typeof p === 'string'; },
    });
}
function datasetProxy(el) {
    return new Proxy({}, {
        get(_, p) { if (typeof p !== 'string') return undefined; const v = el.getAttribute('data-' + kebab(p)); return v === null ? undefined : v; },
        set(_, p, v) { el.setAttribute('data-' + kebab(p), String(v)); return true; },
        deleteProperty(_, p) { el.removeAttribute('data-' + kebab(p)); return true; },
        has(_, p) { return el.hasAttribute('data-' + kebab(String(p))); },
        ownKeys() { return el.getAttributeNames().filter((n) => n.startsWith('data-')).map((n) => camel(n.slice(5))); },
        getOwnPropertyDescriptor(_, p) { const v = el.getAttribute('data-' + kebab(String(p))); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
    });
}
const per = new WeakMap();
const state = (el) => { let s = per.get(el); if (!s) per.set(el, s = {}); return s; };

class Element extends Node {
    get tagName() { return N.tag(this[ID]).toUpperCase(); }
    get localName() { return N.tag(this[ID]); }
    get namespaceURI() { return 'http://www.w3.org/1999/xhtml'; }
    get prefix() { return null; }
    get id() { return this.getAttribute('id') || ''; }
    set id(v) { this.setAttribute('id', v); }
    get className() { return this.getAttribute('class') || ''; }
    set className(v) { this.setAttribute('class', v); }
    get classList() { const s = state(this); return s.cl || (s.cl = new DOMTokenList(this, 'class')); }
    set classList(v) { this.setAttribute('class', v); }
    get style() { const s = state(this); return s.st || (s.st = styleProxy(this)); }
    set style(v) { this.setAttribute('style', String(v)); }
    get dataset() { const s = state(this); return s.ds || (s.ds = datasetProxy(this)); }
    getAttribute(k) { return N.attr(this[ID], String(k)); }
    getAttributeNS(_, k) { return this.getAttribute(k); }
    setAttribute(k, v) {
        k = String(k).toLowerCase();
        N.set_attr(this[ID], k, String(v));
        attrChanged(this, k);
    }
    setAttributeNS(_, k, v) { this.setAttribute(k, v); }
    removeAttribute(k) { N.rm_attr(this[ID], String(k)); attrChanged(this, String(k).toLowerCase()); }
    removeAttributeNS(_, k) { this.removeAttribute(k); }
    hasAttribute(k) { return N.attr(this[ID], String(k)) !== null; }
    hasAttributeNS(_, k) { return this.hasAttribute(k); }
    hasAttributes() { return N.attrs(this[ID]).length > 0; }
    toggleAttribute(k, force) { const on = force === undefined ? !this.hasAttribute(k) : !!force; if (on) { if (!this.hasAttribute(k)) this.setAttribute(k, ''); } else this.removeAttribute(k); return on; }
    getAttributeNames() { const a = N.attrs(this[ID]); const r = []; for (let i = 0; i < a.length; i += 2) r.push(a[i]); return r; }
    get attributes() {
        const a = N.attrs(this[ID]); const r = [];
        for (let i = 0; i < a.length; i += 2) r.push({ name: a[i], localName: a[i], value: a[i + 1], nodeName: a[i], nodeValue: a[i + 1], specified: true });
        r.getNamedItem = (n) => r.find((x) => x.name === String(n).toLowerCase()) || null;
        return list(r);
    }
    get innerHTML() { return N.html(this[ID], false); }
    set innerHTML(h) {
        for (const c of N.kids(this[ID], false)) N.remove(c);
        const ids = N.parse(String(h ?? ''), N.tag(this[ID]));
        for (const c of ids) N.insert(this[ID], c, -1);
        for (const c of ids) { const w = W(c); if (w instanceof Element) connected(w); }
    }
    get outerHTML() { return N.html(this[ID], true); }
    set outerHTML(h) {
        const p = this.parentNode; if (!p) return;
        const ids = N.parse(String(h), p.localName || 'div');
        for (const c of ids) N.insert(p[ID], c, this[ID]);
        N.remove(this[ID]);
    }
    insertAdjacentHTML(pos, h) {
        const ids = N.parse(String(h), this.localName);
        const nodes = ids.map(W);
        this._adjacent(pos, nodes);
    }
    insertAdjacentElement(pos, el) { this._adjacent(pos, [el]); return el; }
    insertAdjacentText(pos, t) { this._adjacent(pos, [document.createTextNode(t)]); }
    _adjacent(pos, nodes) {
        switch (String(pos).toLowerCase()) {
            case 'beforebegin': for (const n of nodes) this.parentNode && this.parentNode.insertBefore(n, this); break;
            case 'afterbegin': { const f = this.firstChild; for (const n of nodes) this.insertBefore(n, f); break; }
            case 'beforeend': for (const n of nodes) this.appendChild(n); break;
            case 'afterend': { const p = this.parentNode, nx = this.nextSibling; if (p) for (const n of nodes) p.insertBefore(n, nx); break; }
            default: throw new DOMException('bad position', 'SyntaxError');
        }
    }
    matches(s) { return N.matches(this[ID], String(s)); }
    webkitMatchesSelector(s) { return this.matches(s); }
    closest(s) { for (let n = this; n && n.nodeType === 1; n = n.parentNode) if (n.matches(s)) return n; return null; }
    getBoundingClientRect() { const [x, y, w, h] = N.rect(this[ID]); return new DOMRect(x, y, w, h); }
    getClientRects() { const r = this.getBoundingClientRect(); return list(r.width || r.height ? [r] : []); }
    get offsetWidth() { return N.rect(this[ID])[2]; }
    get offsetHeight() { return N.rect(this[ID])[3]; }
    get offsetTop() { const r = N.rect(this[ID]); return r[1] + window.scrollY; }
    get offsetLeft() { return N.rect(this[ID])[0]; }
    get offsetParent() { return this.isConnected ? document.body : null; }
    get clientWidth() { return this === document.documentElement ? window.innerWidth : N.rect(this[ID])[2]; }
    get clientHeight() { return this === document.documentElement ? window.innerHeight : N.rect(this[ID])[3]; }
    get clientTop() { return 0; } get clientLeft() { return 0; }
    get scrollWidth() { return this.clientWidth; }
    get scrollHeight() { return this.clientHeight; }
    get scrollTop() { return this === document.documentElement || this === document.body ? window.scrollY : 0; }
    set scrollTop(v) { if (this === document.documentElement || this === document.body) window.scrollTo(0, v); }
    get scrollLeft() { return 0; } set scrollLeft(v) {}
    scrollIntoView() { const r = N.rect(this[ID]); window.scrollTo(0, r[1] + window.scrollY); }
    scrollTo() {} scrollBy() {} scroll() {}
    // a shadow root is a detached subtree of its own: its styles stay
    // inside it (shadow content is not drawn yet; the light DOM is)
    attachShadow(o = {}) {
        const s = state(this);
        if (s.shadow) throw new DOMException('Shadow root cannot be created on a host which already hosts a shadow tree.', 'NotSupportedError');
        const r = W(N.create(1, 'aios-shadow'));
        state(r).host = this;
        state(r).mode = o.mode || 'open';
        s.shadow = r;
        return r;
    }
    get shadowRoot() { const s = state(this).shadow; return s && state(s).mode === 'open' ? s : null; }
    animate() { return { finished: Promise.resolve(), cancel() {}, play() {}, pause() {}, finish() {}, onfinish: null, addEventListener() {} }; }
    getAnimations() { return []; }
    requestFullscreen() { return Promise.reject(new DOMException('not allowed', 'NotAllowedError')); }
    setPointerCapture() {} releasePointerCapture() {} hasPointerCapture() { return false; }
}
def(Element.prototype, ParentNode);
def(Element.prototype, ChildNode);

class HTMLElement extends Element {
    constructor() {
        super();
        // `new MyElement()` for a defined custom element
        const tag = customTagOf(new.target);
        if (!tag) throw new TypeError('Illegal constructor');
        const id = upgrading >= 0 ? upgrading : N.create(1, tag);
        upgrading = -1;
        const w = Object.create(new.target.prototype);
        Object.defineProperty(w, ID, { value: id });
        cache.set(id, w);
        return w;
    }
    get hidden() { return this.hasAttribute('hidden'); } set hidden(v) { this.toggleAttribute('hidden', !!v); }
    get title() { return this.getAttribute('title') || ''; } set title(v) { this.setAttribute('title', v); }
    get lang() { return this.getAttribute('lang') || ''; } set lang(v) { this.setAttribute('lang', v); }
    get dir() { return this.getAttribute('dir') || ''; } set dir(v) { this.setAttribute('dir', v); }
    get tabIndex() { return +(this.getAttribute('tabindex') ?? -1); } set tabIndex(v) { this.setAttribute('tabindex', v); }
    get innerText() { return this.textContent.replace(/[ \t\n\r]+/g, ' ').trim(); }
    set innerText(v) { this.textContent = v; }
    get outerText() { return this.innerText; }
    get contentEditable() { return this.getAttribute('contenteditable') || 'inherit'; }
    get isContentEditable() { return this.hasAttribute('contenteditable'); }
    get draggable() { return this.getAttribute('draggable') === 'true'; }
    get accessKey() { return this.getAttribute('accesskey') || ''; }
    focus() { const old = document._active; if (old === this) return; document._active = this; if (old) old.dispatchEvent(new FocusEvent('blur')); this.dispatchEvent(new FocusEvent('focus')); this.dispatchEvent(new FocusEvent('focusin', { bubbles: true })); }
    blur() { if (document._active === this) { document._active = null; this.dispatchEvent(new FocusEvent('blur')); this.dispatchEvent(new FocusEvent('focusout', { bubbles: true })); } }
    click() { fireClick(this); }
}
// on<event> handler properties
for (const t of ['click', 'dblclick', 'mousedown', 'mouseup', 'mouseover', 'mouseout', 'mousemove', 'mouseenter', 'mouseleave', 'keydown', 'keyup', 'keypress', 'input', 'change', 'submit', 'reset', 'focus', 'blur', 'load', 'error', 'scroll', 'resize', 'contextmenu', 'wheel', 'touchstart', 'touchend', 'touchmove', 'pointerdown', 'pointerup', 'pointermove', 'animationend', 'transitionend', 'play', 'pause', 'ended', 'timeupdate', 'loadedmetadata', 'canplay', 'select', 'toggle', 'invalid', 'beforeinput', 'focusin', 'focusout']) {
    const k = 'on' + t;
    const d = { get() { const h = handlers.get(this); return (h && h[k]) || null; }, set(f) { let h = handlers.get(this); if (!h) handlers.set(this, h = {}); h[k] = typeof f === 'function' ? f : null; }, configurable: true };
    Object.defineProperty(HTMLElement.prototype, k, d);
}

function reflect(C, props) {
    for (const [p, a, kind] of props) {
        const attr = a || p.toLowerCase();
        let d;
        if (kind === 'bool') d = { get() { return this.hasAttribute(attr); }, set(v) { this.toggleAttribute(attr, !!v); } };
        else if (kind === 'num') d = { get() { const v = parseInt(this.getAttribute(attr), 10); return isNaN(v) ? 0 : v; }, set(v) { this.setAttribute(attr, String(v)); } };
        else if (kind === 'url') d = { get() { const v = this.getAttribute(attr); if (v === null) return ''; try { return new URL(v, document.baseURI).href; } catch (e) { return v; } }, set(v) { this.setAttribute(attr, String(v)); } };
        else d = { get() { return this.getAttribute(attr) ?? ''; }, set(v) { this.setAttribute(attr, String(v)); } };
        Object.defineProperty(C.prototype, p, Object.assign(d, { configurable: true }));
    }
}
reflect(HTMLElement, [['slot'], ['autofocus', 'autofocus', 'bool'], ['inert', 'inert', 'bool'], ['nonce'], ['translate'], ['spellcheck'], ['autocapitalize'], ['enterKeyHint', 'enterkeyhint'], ['inputMode', 'inputmode'], ['popover'], ['role'], ['ariaLabel', 'aria-label'], ['ariaHidden', 'aria-hidden'], ['ariaExpanded', 'aria-expanded'], ['ariaSelected', 'aria-selected'], ['ariaChecked', 'aria-checked'], ['ariaDisabled', 'aria-disabled'], ['ariaCurrent', 'aria-current'], ['ariaLive', 'aria-live'], ['ariaPressed', 'aria-pressed']]);
Object.defineProperty(HTMLElement.prototype, 'contentEditable', { get() { return this.getAttribute('contenteditable') || 'inherit'; }, set(v) { this.setAttribute('contenteditable', v); }, configurable: true });
Object.defineProperty(HTMLElement.prototype, 'draggable', { get() { return this.getAttribute('draggable') === 'true'; }, set(v) { this.setAttribute('draggable', String(!!v)); }, configurable: true });
Object.defineProperty(HTMLElement.prototype, 'accessKey', { get() { return this.getAttribute('accesskey') || ''; }, set(v) { this.setAttribute('accesskey', v); }, configurable: true });
const urlParts = { protocol: 'protocol', host: 'host', hostname: 'hostname', port: 'port', pathname: 'pathname', search: 'search', hash: 'hash', origin: 'origin' };
class HTMLAnchorElement extends HTMLElement { toString() { return this.href; } }
reflect(HTMLAnchorElement, [['href', 'href', 'url'], ['target'], ['rel'], ['download'], ['hreflang'], ['type'], ['text', 'x-none']]);
Object.defineProperty(HTMLAnchorElement.prototype, 'text', { get() { return this.textContent; }, set(v) { this.textContent = v; }, configurable: true });
for (const p in urlParts) Object.defineProperty(HTMLAnchorElement.prototype, p, { get() { try { return new URL(this.href)[p]; } catch (e) { return ''; } }, configurable: true });
Object.defineProperty(HTMLAnchorElement.prototype, 'relList', { get() { return new DOMTokenList(this, 'rel'); } });
class HTMLAreaElement extends HTMLAnchorElement {}
class HTMLImageElement extends HTMLElement {
    get complete() { return true; }
    get naturalWidth() { return +(this.getAttribute('width') || 0); }
    get naturalHeight() { return +(this.getAttribute('height') || 0); }
    get currentSrc() { return this.src; }
    decode() { return Promise.resolve(); }
    get width() { return N.rect(this[ID])[2] || +(this.getAttribute('width') || 0); } set width(v) { this.setAttribute('width', v); }
    get height() { return N.rect(this[ID])[3] || +(this.getAttribute('height') || 0); } set height(v) { this.setAttribute('height', v); }
}
reflect(HTMLImageElement, [['src', 'src', 'url'], ['alt'], ['srcset'], ['sizes'], ['loading'], ['decoding'], ['crossOrigin', 'crossorigin'], ['referrerPolicy', 'referrerpolicy'], ['useMap', 'usemap'], ['isMap', 'ismap', 'bool']]);

class HTMLInputElement extends HTMLElement {
    get value() { return N.value(this[ID]); }
    set value(v) { N.set_value(this[ID], v === null ? '' : String(v)); }
    get defaultValue() { return this.getAttribute('value') ?? ''; } set defaultValue(v) { this.setAttribute('value', v); }
    get checked() { return N.checked(this[ID]); }
    set checked(v) {
        if (v && this.type === 'radio' && this.name) {
            const scope = this.form || document;
            for (const r of scope.querySelectorAll('input[type=radio]')) if (r.name === this.name && r !== this) N.set_checked(r[ID], false);
        }
        N.set_checked(this[ID], !!v);
    }
    get defaultChecked() { return this.hasAttribute('checked'); }
    set defaultChecked(v) { this.toggleAttribute('checked', !!v); }
    get type() { return (this.getAttribute('type') || 'text').toLowerCase(); } set type(v) { this.setAttribute('type', v); }
    get form() { return this.closest('form'); }
    get valueAsNumber() { return parseFloat(this.value); } set valueAsNumber(v) { this.value = String(v); }
    get files() { return list([]); }
    get labels() { return this.id ? document.querySelectorAll('label[for="' + CSS.escape(this.id) + '"]') : list([]); }
    get validity() { return { valid: this.checkValidity(), valueMissing: this.required && !this.value }; }
    get validationMessage() { return ''; }
    get willValidate() { return true; }
    get selectionStart() { return this.value.length; } set selectionStart(v) {}
    get selectionEnd() { return this.value.length; } set selectionEnd(v) {}
    checkValidity() { return !(this.required && !this.value); }
    reportValidity() { return this.checkValidity(); }
    setCustomValidity() {}
    select() {} setSelectionRange() {} setRangeText() {}
    stepUp() {} stepDown() {} showPicker() {}
}
reflect(HTMLInputElement, [['name'], ['placeholder'], ['disabled', 'disabled', 'bool'], ['required', 'required', 'bool'], ['readOnly', 'readonly', 'bool'], ['multiple', 'multiple', 'bool'], ['autofocus', 'autofocus', 'bool'], ['autocomplete'], ['min'], ['max'], ['step'], ['pattern'], ['accept'], ['maxLength', 'maxlength', 'num'], ['minLength', 'minlength', 'num'], ['size', 'size', 'num'], ['src', 'src', 'url'], ['alt'], ['inputMode', 'inputmode'], ['list']]);
class HTMLTextAreaElement extends HTMLElement {
    get value() { return N.value(this[ID]); } set value(v) { N.set_value(this[ID], String(v ?? '')); }
    get defaultValue() { return this.textContent; } set defaultValue(v) { this.textContent = v; }
    get type() { return 'textarea'; }
    get form() { return this.closest('form'); }
    get textLength() { return this.value.length; }
    checkValidity() { return true; } reportValidity() { return true; } setCustomValidity() {} select() {} setSelectionRange() {}
    get selectionStart() { return this.value.length; } set selectionStart(v) {} get selectionEnd() { return this.value.length; } set selectionEnd(v) {}
}
reflect(HTMLTextAreaElement, [['name'], ['placeholder'], ['disabled', 'disabled', 'bool'], ['required', 'required', 'bool'], ['readOnly', 'readonly', 'bool'], ['rows', 'rows', 'num'], ['cols', 'cols', 'num'], ['maxLength', 'maxlength', 'num'], ['wrap'], ['autocomplete']]);
class HTMLOptionElement extends HTMLElement {
    constructor(text = '', value, defSel, sel) { const o = document.createElement('option'); o.textContent = text; if (value !== undefined) o.value = value; if (defSel) o.setAttribute('selected', ''); return o; }
    get value() { return this.getAttribute('value') ?? this.text; } set value(v) { this.setAttribute('value', v); }
    get text() { return this.textContent.replace(/\s+/g, ' ').trim(); } set text(v) { this.textContent = v; }
    get label() { return this.getAttribute('label') ?? this.text; }
    get selected() { const s = this.closest('select'); return s ? s.value === this.value : this.hasAttribute('selected'); }
    set selected(v) { const s = this.closest('select'); if (s && v) s.value = this.value; else this.toggleAttribute('selected', !!v); }
    get defaultSelected() { return this.hasAttribute('selected'); }
    set defaultSelected(v) { this.toggleAttribute('selected', !!v); }
    set label(v) { this.setAttribute('label', v); }
    get index() { const s = this.closest('select'); return s ? [...s.options].indexOf(this) : 0; }
    get form() { return this.closest('form'); }
}
reflect(HTMLOptionElement, [['disabled', 'disabled', 'bool']]);
class HTMLSelectElement extends HTMLElement {
    get value() { return N.value(this[ID]); } set value(v) { N.set_value(this[ID], String(v)); }
    get options() { const o = this.querySelectorAll('option'); o.add = (opt, before) => this.insertBefore(opt, typeof before === 'number' ? o[before] || null : before || null); o.remove = (i) => o[i] && o[i].remove(); Object.defineProperty(o, 'selectedIndex', { get: () => this.selectedIndex }); return o; }
    get selectedOptions() { return list([...this.options].filter((o) => o.selected)); }
    get selectedIndex() { return [...this.options].findIndex((o) => o.value === this.value); }
    set selectedIndex(i) { const o = this.options[i]; if (o) this.value = o.value; }
    get length() { return this.options.length; }
    set length(n) { const o = [...this.options]; for (let i = n; i < o.length; i++) o[i].remove(); for (let i = o.length; i < n; i++) this.appendChild(document.createElement('option')); }
    get type() { return this.multiple ? 'select-multiple' : 'select-one'; }
    get form() { return this.closest('form'); }
    item(i) { return this.options[i] || null; }
    add(o, b) { this.options.add(o, b); }
    remove(i) { if (i === undefined) Element.prototype.remove.call(this); else this.options.remove(i); }
    checkValidity() { return true; } reportValidity() { return true; } setCustomValidity() {}
}
reflect(HTMLSelectElement, [['name'], ['disabled', 'disabled', 'bool'], ['required', 'required', 'bool'], ['multiple', 'multiple', 'bool'], ['size', 'size', 'num']]);
class HTMLButtonElement extends HTMLElement {
    get type() { return (this.getAttribute('type') || 'submit').toLowerCase(); } set type(v) { this.setAttribute('type', v); }
    get form() { return this.closest('form'); }
    checkValidity() { return true; } reportValidity() { return true; } setCustomValidity() {}
}
reflect(HTMLButtonElement, [['name'], ['value'], ['disabled', 'disabled', 'bool']]);
class HTMLFormElement extends HTMLElement {
    get elements() { const e = this.querySelectorAll('input,select,textarea,button,fieldset,output'); e.namedItem = (n) => e.find((x) => x.name === n || x.id === n) || null; return new Proxy(e, { get(t, p) { if (p in t || typeof p !== 'string') return t[p]; return t.namedItem(p) || undefined; } }); }
    get length() { return this.elements.length; }
    submit() { submitForm(this, null, false); }
    requestSubmit(btn) { submitForm(this, btn || null, true); }
    reset() { for (const e of this.elements) if ('value' in e && e.type !== 'submit' && e.type !== 'button') { if (e.type === 'checkbox' || e.type === 'radio') e.checked = e.defaultChecked; else e.value = e.defaultValue ?? ''; } this.dispatchEvent(new Event('reset', { bubbles: true, cancelable: true })); }
    checkValidity() { return true; } reportValidity() { return true; }
}
reflect(HTMLFormElement, [['action', 'action', 'url'], ['method'], ['name'], ['target'], ['enctype'], ['acceptCharset', 'accept-charset'], ['noValidate', 'novalidate', 'bool'], ['autocomplete']]);
class HTMLLabelElement extends HTMLElement { get htmlFor() { return this.getAttribute('for') || ''; } set htmlFor(v) { this.setAttribute('for', v); } get control() { return this.htmlFor ? document.getElementById(this.htmlFor) : this.querySelector('input,select,textarea,button'); } get form() { return this.closest('form'); } }
class HTMLScriptElement extends HTMLElement {
    get text() { return this.textContent; } set text(v) { this.textContent = v; }
    static supports(t) { return t === 'classic' || t === 'module'; }
}
reflect(HTMLScriptElement, [['src', 'src', 'url'], ['type'], ['async', 'async', 'bool'], ['defer', 'defer', 'bool'], ['noModule', 'nomodule', 'bool'], ['crossOrigin', 'crossorigin'], ['integrity'], ['charset'], ['nonce'], ['referrerPolicy', 'referrerpolicy']]);
class HTMLLinkElement extends HTMLElement { get relList() { return new DOMTokenList(this, 'rel'); } get sheet() { return null; } }
reflect(HTMLLinkElement, [['href', 'href', 'url'], ['rel'], ['type'], ['media'], ['as'], ['crossOrigin', 'crossorigin'], ['integrity'], ['hreflang'], ['sizes'], ['disabled', 'disabled', 'bool']]);
class HTMLStyleElement extends HTMLElement { get sheet() { return { cssRules: [], insertRule: (r) => { this.textContent += '\n' + r; return 0; }, deleteRule() {} }; } }
reflect(HTMLStyleElement, [['media'], ['type']]);
class HTMLMetaElement extends HTMLElement {}
reflect(HTMLMetaElement, [['name'], ['content'], ['httpEquiv', 'http-equiv'], ['charset']]);
class HTMLIFrameElement extends HTMLElement { get contentWindow() { return null; } get contentDocument() { return null; } }
reflect(HTMLIFrameElement, [['src', 'src', 'url'], ['name'], ['width'], ['height'], ['allow'], ['loading']]);
class HTMLTemplateElement extends HTMLElement {
    get content() {
        const s = state(this);
        if (!s.content) {
            s.content = document.createDocumentFragment();
            for (const c of this.childNodes) s.content.appendChild(c);
        }
        return s.content;
    }
}
class HTMLCanvasElement extends HTMLElement {
    getContext(kind) { return kind === '2d' ? canvas2d(this) : null; }
    toDataURL() { return 'data:,'; }
    toBlob(cb) { setTimeout(() => cb(new Blob([])), 0); }
}
reflect(HTMLCanvasElement, [['width', 'width', 'num'], ['height', 'height', 'num']]);
class HTMLMediaElement extends HTMLElement {
    get paused() { return true; } get currentTime() { return 0; } set currentTime(v) {} get duration() { return NaN; }
    get readyState() { return 0; } get networkState() { return 0; } get ended() { return false; } get error() { return null; }
    get volume() { return 1; } set volume(v) {} get playbackRate() { return 1; } set playbackRate(v) {}
    get buffered() { return { length: 0, start() { return 0; }, end() { return 0; } }; }
    play() { return Promise.reject(new DOMException('media playback is not supported yet', 'NotSupportedError')); }
    pause() {} load() {} canPlayType() { return ''; }
    addTextTrack() { return {}; }
}
reflect(HTMLMediaElement, [['src', 'src', 'url'], ['autoplay', 'autoplay', 'bool'], ['loop', 'loop', 'bool'], ['muted', 'muted', 'bool'], ['controls', 'controls', 'bool'], ['preload'], ['poster', 'poster', 'url'], ['crossOrigin', 'crossorigin']]);
class HTMLVideoElement extends HTMLMediaElement { get videoWidth() { return 0; } get videoHeight() { return 0; } }
class HTMLAudioElement extends HTMLMediaElement { constructor(src) { const a = document.createElement('audio'); if (src) a.src = src; return a; } }
class HTMLSourceElement extends HTMLElement {}
reflect(HTMLSourceElement, [['src', 'src', 'url'], ['type'], ['srcset'], ['media'], ['sizes']]);
class HTMLDetailsElement extends HTMLElement {}
reflect(HTMLDetailsElement, [['open', 'open', 'bool']]);
class HTMLDialogElement extends HTMLElement { show() { this.setAttribute('open', ''); } showModal() { this.setAttribute('open', ''); } close(v) { this.removeAttribute('open'); this.returnValue = v; this.dispatchEvent(new Event('close')); } }
reflect(HTMLDialogElement, [['open', 'open', 'bool']]);
class HTMLTableElement extends HTMLElement { get rows() { return this.querySelectorAll('tr'); } get tBodies() { return this.querySelectorAll('tbody'); } get tHead() { return this.querySelector('thead'); } insertRow(i = -1) { const b = this.tBodies[0] || this; const r = document.createElement('tr'); const rows = b.querySelectorAll(':scope > tr'); b.insertBefore(r, i < 0 ? null : rows[i] || null); return r; } }
class HTMLTableRowElement extends HTMLElement { get cells() { return this.querySelectorAll('td,th'); } get rowIndex() { const t = this.closest('table'); return t ? [...t.rows].indexOf(this) : -1; } insertCell(i = -1) { const c = document.createElement('td'); const cs = this.cells; this.insertBefore(c, i < 0 ? null : cs[i] || null); return c; } deleteCell(i) { const c = this.cells[i]; if (c) c.remove(); } }
class HTMLTableCellElement extends HTMLElement {}
reflect(HTMLTableCellElement, [['colSpan', 'colspan', 'num'], ['rowSpan', 'rowspan', 'num']]);
class HTMLTableSectionElement extends HTMLElement { get rows() { return this.querySelectorAll('tr'); } insertRow(i = -1) { const r = document.createElement('tr'); this.insertBefore(r, i < 0 ? null : this.rows[i] || null); return r; } }
class HTMLOListElement extends HTMLElement {} class HTMLUListElement extends HTMLElement {} class HTMLLIElement extends HTMLElement {}
class HTMLDivElement extends HTMLElement {} class HTMLSpanElement extends HTMLElement {} class HTMLParagraphElement extends HTMLElement {}
class HTMLHeadingElement extends HTMLElement {} class HTMLBodyElement extends HTMLElement {} class HTMLHeadElement extends HTMLElement {} class HTMLHtmlElement extends HTMLElement {}
class HTMLBRElement extends HTMLElement {} class HTMLHRElement extends HTMLElement {} class HTMLPreElement extends HTMLElement {} class HTMLTitleElement extends HTMLElement { get text() { return this.textContent; } set text(v) { this.textContent = v; } }
class HTMLFieldSetElement extends HTMLElement {} class HTMLLegendElement extends HTMLElement {} class HTMLUnknownElement extends HTMLElement {} class HTMLPictureElement extends HTMLElement {}
class HTMLOutputElement extends HTMLElement { get value() { return this.textContent; } set value(v) { this.textContent = v; } }
class HTMLProgressElement extends HTMLElement {} reflect(HTMLProgressElement, [['value', 'value', 'num'], ['max', 'max', 'num']]);
class HTMLSlotElement extends HTMLElement { assignedNodes() { return []; } assignedElements() { return []; } }
class SVGElement extends Element { get ownerSVGElement() { return this.closest('svg'); } get className() { return { baseVal: this.getAttribute('class') || '' }; } getBBox() { const r = this.getBoundingClientRect(); return { x: 0, y: 0, width: r.width, height: r.height }; } }
class SVGSVGElement extends SVGElement {}
class DocumentFragment extends Node {
    constructor() { super(); return document.createDocumentFragment(); }
    get nodeType() { return 11; }
    get nodeName() { return '#document-fragment'; }
    getElementById(id) { const r = N.by_id(this[ID], String(id)); return r < 0 ? null : W(r); }
    get innerHTML() { return N.html(this[ID], false); }
    set innerHTML(h) { Element.prototype.__lookupSetter__('innerHTML').call(this, h); }
}
def(DocumentFragment.prototype, ParentNode);
class ShadowRoot extends DocumentFragment {
    get host() { return state(this).host || null; }
    get mode() { return state(this).mode || 'open'; }
    get delegatesFocus() { return false; }
    get activeElement() { return null; }
    get adoptedStyleSheets() { return state(this).adopted || []; }
    set adoptedStyleSheets(v) { state(this).adopted = [...(v || [])]; }
    getElementById(id) { const r = N.by_id(this[ID], String(id)); return r < 0 ? null : W(r); }
}

const TAGS = {
    a: HTMLAnchorElement, area: HTMLAreaElement, img: HTMLImageElement, input: HTMLInputElement, textarea: HTMLTextAreaElement, select: HTMLSelectElement,
    option: HTMLOptionElement, button: HTMLButtonElement, form: HTMLFormElement, label: HTMLLabelElement, script: HTMLScriptElement, link: HTMLLinkElement,
    style: HTMLStyleElement, meta: HTMLMetaElement, iframe: HTMLIFrameElement, template: HTMLTemplateElement, canvas: HTMLCanvasElement,
    video: HTMLVideoElement, audio: HTMLAudioElement, source: HTMLSourceElement, details: HTMLDetailsElement, dialog: HTMLDialogElement,
    table: HTMLTableElement, tr: HTMLTableRowElement, td: HTMLTableCellElement, th: HTMLTableCellElement, tbody: HTMLTableSectionElement,
    thead: HTMLTableSectionElement, tfoot: HTMLTableSectionElement, ol: HTMLOListElement, ul: HTMLUListElement, li: HTMLLIElement,
    div: HTMLDivElement, span: HTMLSpanElement, p: HTMLParagraphElement, h1: HTMLHeadingElement, h2: HTMLHeadingElement, h3: HTMLHeadingElement,
    h4: HTMLHeadingElement, h5: HTMLHeadingElement, h6: HTMLHeadingElement, body: HTMLBodyElement, head: HTMLHeadElement, html: HTMLHtmlElement,
    br: HTMLBRElement, hr: HTMLHRElement, pre: HTMLPreElement, title: HTMLTitleElement, fieldset: HTMLFieldSetElement, legend: HTMLLegendElement,
    picture: HTMLPictureElement, output: HTMLOutputElement, progress: HTMLProgressElement, slot: HTMLSlotElement, svg: SVGSVGElement,
    path: SVGElement, g: SVGElement, circle: SVGElement, rect: SVGElement, use: SVGElement, line: SVGElement, polygon: SVGElement, polyline: SVGElement,
    'aios-fragment': DocumentFragment, 'aios-shadow': ShadowRoot,
};

class DOMRect {
    constructor(x = 0, y = 0, w = 0, h = 0) { this.x = x; this.y = y; this.width = w; this.height = h; }
    get left() { return this.x; } get top() { return this.y; } get right() { return this.x + this.width; } get bottom() { return this.y + this.height; }
    toJSON() { return { x: this.x, y: this.y, width: this.width, height: this.height, top: this.top, left: this.left, right: this.right, bottom: this.bottom }; }
    static fromRect(r = {}) { return new DOMRect(r.x, r.y, r.width, r.height); }
}
class DOMException extends Error {
    constructor(msg = '', name = 'Error') { super(msg); this.name = name; this.code = { NotFoundError: 8, SyntaxError: 12, InvalidStateError: 11, AbortError: 20, NotSupportedError: 9, HierarchyRequestError: 3, QuotaExceededError: 22, TimeoutError: 23 }[name] || 0; }
}

// custom elements
const pendingDefine = new Map();
function customTagOf(C) { for (const [t, c] of custom) if (c === C) return t; return null; }
const customElements = {
    define(name, C) {
        name = String(name).toLowerCase();
        if (custom.has(name)) throw new DOMException('"' + name + '" has already been defined', 'NotSupportedError');
        custom.set(name, C);
        // upgrade the elements already in the page
        for (const id of N.by_tag(0, name)) {
            cache.delete(id);
            const w = W(id);
            if (!w) continue;
            for (const a of (C.observedAttributes || [])) {
                const v = w.getAttribute(a);
                if (v !== null && w.attributeChangedCallback) { try { w.attributeChangedCallback(a, null, v); } catch (e) { reportError(e); } }
            }
            try { if (w.connectedCallback) w.connectedCallback(); } catch (e) { reportError(e); }
        }
        const p = pendingDefine.get(name);
        if (p) { p.forEach((r) => r(C)); pendingDefine.delete(name); }
    },
    get(name) { return custom.get(String(name).toLowerCase()); },
    whenDefined(name) { name = String(name).toLowerCase(); if (custom.has(name)) return Promise.resolve(custom.get(name)); return new Promise((r) => { const a = pendingDefine.get(name) || []; a.push(r); pendingDefine.set(name, a); }); },
    upgrade() {},
    getName(C) { return customTagOf(C); },
};
function connected(el) {
    if (!el.isConnected) return;
    const run = (e) => { if (custom.has(e.localName) && e.connectedCallback) { try { e.connectedCallback(); } catch (x) { reportError(x); } } };
    run(el);
    if (custom.size) for (const t of custom.keys()) for (const id of N.by_tag(el[ID], t)) run(W(id));
}
function attrChanged(el, k) {
    const C = custom.get(el.localName);
    if (C && el.attributeChangedCallback && (C.observedAttributes || []).includes(k)) {
        try { el.attributeChangedCallback(k, null, el.getAttribute(k)); } catch (e) { reportError(e); }
    }
    if (observers.length) record({ type: 'attributes', target: el, attributeName: k });
}

// ------------------------------------------------------------ document

class Document extends Node {
    get nodeType() { return 9; }
    get documentElement() { const k = N.kids(0, true); return k.length ? W(k[0]) : null; }
    get head() { return this.querySelector('head'); }
    get body() { return this.querySelector('body'); }
    set body(b) { const old = this.body; if (old) old.replaceWith(b); else this.documentElement.appendChild(b); }
    get title() { const t = this.querySelector('title'); return t ? t.textContent.replace(/\s+/g, ' ').trim() : ''; }
    set title(v) { let t = this.querySelector('title'); if (!t) { t = this.createElement('title'); this.head && this.head.appendChild(t); } t.textContent = v; }
    get cookie() { return N.cookie(); }
    set cookie(v) { N.set_cookie(String(v)); }
    get URL() { return location.href; } get documentURI() { return location.href; }
    get baseURI() { const b = this.querySelector('base[href]'); return b ? new URL(b.getAttribute('href'), location.href).href : location.href; }
    get location() { return location; } set location(v) { location.href = v; }
    get referrer() { return ''; }
    get domain() { return location.hostname; } set domain(v) {}
    get characterSet() { return 'UTF-8'; } get charset() { return 'UTF-8'; } get inputEncoding() { return 'UTF-8'; }
    get contentType() { return 'text/html'; }
    get compatMode() { return 'CSS1Compat'; }
    get visibilityState() { return 'visible'; } get hidden() { return false; }
    get defaultView() { return window; }
    get activeElement() { return this._active || this.body; }
    get scrollingElement() { return this.documentElement; }
    get forms() { return this.querySelectorAll('form'); }
    get images() { return this.querySelectorAll('img'); }
    get links() { return this.querySelectorAll('a[href],area[href]'); }
    get scripts() { return this.querySelectorAll('script'); }
    get styleSheets() { return list([]); }
    get adoptedStyleSheets() { return adopted; }
    set adoptedStyleSheets(v) { adopt(v || []); }
    get fonts() { return { ready: Promise.resolve(), add() {}, check() { return true; }, load() { return Promise.resolve([]); }, addEventListener() {}, forEach() {}, status: 'loaded' }; }
    get implementation() { return { createHTMLDocument: (t) => inertDocument('', t), createDocument: () => inertDocument(''), hasFeature: () => true, createDocumentType: () => null }; }
    get doctype() { return { name: 'html', publicId: '', systemId: '' }; }
    get fullscreenElement() { return null; } get fullscreenEnabled() { return false; } get pictureInPictureEnabled() { return false; }
    get timeline() { return { currentTime: performance.now() }; }
    createElement(t) { return W(N.create(1, String(t).toLowerCase())); }
    createElementNS(ns, t) { const q = String(t); return this.createElement(q.includes(':') ? q.split(':')[1] : q); }
    createTextNode(s) { return W(N.create(3, String(s))); }
    createComment(s) { return W(N.create(8, String(s))); }
    createDocumentFragment() { return W(N.create(1, 'aios-fragment')); }
    createEvent(k) { const C = { mouseevent: MouseEvent, mouseevents: MouseEvent, keyboardevent: KeyboardEvent, customevent: CustomEvent, uievent: UIEvent, uievents: UIEvent }[String(k).toLowerCase()] || Event; return new C(''); }
    createRange() { return new Range(); }
    createTreeWalker(root, show = 0xffffffff, filter) { return new TreeWalker(root, show, filter); }
    createNodeIterator(root, show, filter) { return new TreeWalker(root, show, filter); }
    importNode(n, deep) { return n.cloneNode(deep); }
    adoptNode(n) { if (n.parentNode) n.remove(); return n; }
    getElementById(id) { const r = N.by_id(0, String(id)); return r < 0 ? null : W(r); }
    getElementsByName(n) { return this.querySelectorAll('[name="' + CSS.escape(String(n)) + '"]'); }
    elementFromPoint() { return null; } elementsFromPoint() { return []; }
    hasFocus() { return true; }
    getSelection() { return window.getSelection(); }
    execCommand() { return false; } queryCommandSupported() { return false; }
    exitFullscreen() { return Promise.resolve(); }
    open() { return this; } close() {}
    write(...s) { const h = s.join(''); const cs = this.currentScript; const ids = N.parse(h, 'body'); if (cs && cs.parentNode) { for (const id of ids) N.insert(cs.parentNode[ID], id, (cs.nextSibling || {})[ID] ?? -1); } else { const b = this.body; if (b) for (const id of ids) N.insert(b[ID], id, -1); } }
    writeln(...s) { this.write(...s, '\n'); }
}
def(Document.prototype, ParentNode);
const document = Object.create(Document.prototype);
Object.defineProperty(document, ID, { value: 0 });
cache.set(0, document);
document.currentScript = null;
document.readyState = 'loading';
for (const t of ['readystatechange', 'DOMContentLoaded', 'visibilitychange', 'click', 'keydown', 'keyup', 'input', 'change', 'submit', 'scroll', 'load']) {
    const k = 'on' + t.toLowerCase();
    Object.defineProperty(document, k, { get() { const h = handlers.get(this); return (h && h[k]) || null; }, set(f) { let h = handlers.get(this); if (!h) handlers.set(this, h = {}); h[k] = typeof f === 'function' ? f : null; }, configurable: true });
}

// a document of its own (createHTMLDocument, DOMParser): a detached
// <html> tree in the same node arena; nothing in it shows or runs
class InertDocument extends Document {
    get documentElement() { return W(this[ID]); }
    get readyState() { return 'complete'; }
    get defaultView() { return null; }
    get cookie() { return ''; } set cookie(v) {}
    get activeElement() { return this.body; }
    getElementById(id) { const r = N.by_id(this[ID], String(id)); return r < 0 ? null : W(r); }
    write() {} writeln() {}
}
function inertDocument(html, title) {
    const root = N.create(1, 'html'), head = N.create(1, 'head'), body = N.create(1, 'body');
    N.insert(root, head, -1);
    N.insert(root, body, -1);
    if (title !== undefined) { const t = N.create(1, 'title'); N.insert(head, t, -1); N.set_text(t, String(title)); }
    if (html) for (const id of N.parse(String(html), 'body')) N.insert(['style', 'link', 'meta', 'title', 'base'].includes(N.tag(id)) ? head : body, id, -1);
    const d = Object.create(InertDocument.prototype);
    Object.defineProperty(d, ID, { value: root });
    return d;
}
class DOMParser {
    parseFromString(s, type) {
        s = String(s);
        // the parts of a full page that matter here: head and body contents
        const m = /<body[^>]*>([\s\S]*?)(<\/body>|$)/i.exec(s);
        const h = /<head[^>]*>([\s\S]*?)<\/head>/i.exec(s);
        const d = inertDocument(m ? m[1] : s.replace(/<!doctype[^>]*>/i, '').replace(/<\/?(html|head|body)[^>]*>/gi, ''));
        if (h) for (const id of N.parse(h[1], 'body')) N.insert(d.head[ID], id, -1);
        return d;
    }
}
class XMLSerializer { serializeToString(n) { return n instanceof Document ? n.documentElement.outerHTML : n.outerHTML ?? n.textContent; } }

// constructable stylesheets: each adopted sheet becomes a <style> in <head>
class CSSStyleSheet {
    constructor(o = {}) { this._t = ''; this.media = { mediaText: o.media || '' }; this.disabled = false; this._el = null; }
    replaceSync(t) { this._t = String(t); if (this._el) this._el.textContent = this._t; }
    replace(t) { this.replaceSync(t); return Promise.resolve(this); }
    insertRule(r, i) { this.replaceSync(this._t + '\n' + r); return i || 0; }
    deleteRule() {}
    addRule(sel, st) { this.insertRule(sel + '{' + st + '}'); return -1; }
    get cssRules() { return list([]); }
    get rules() { return this.cssRules; }
}
let adopted = [];
function adopt(sheets) {
    adopted = [...sheets];
    for (const sh of adopted) {
        if (!(sh instanceof CSSStyleSheet) || sh._el) continue;
        const el = document.createElement('style');
        el.setAttribute('data-aios-adopted', '');
        el.textContent = sh._t;
        (document.head || document.documentElement).appendChild(el);
        sh._el = el;
    }
}

class Range {
    constructor() { this.startContainer = document; this.startOffset = 0; this.endContainer = document; this.endOffset = 0; this.collapsed = true; this.commonAncestorContainer = document; }
    setStart(n, o) { this.startContainer = n; this.startOffset = o; } setEnd(n, o) { this.endContainer = n; this.endOffset = o; }
    setStartBefore(n) { this.startContainer = n; } setEndAfter(n) { this.endContainer = n; } selectNode(n) { this.startContainer = this.endContainer = n; } selectNodeContents(n) { this.selectNode(n); }
    collapse() {} cloneRange() { return Object.assign(new Range(), this); } detach() {}
    getBoundingClientRect() { return new DOMRect(); } getClientRects() { return list([]); }
    createContextualFragment(h) { const f = document.createDocumentFragment(); for (const id of N.parse(String(h), 'body')) f.appendChild(W(id)); return f; }
    deleteContents() {} extractContents() { return document.createDocumentFragment(); } insertNode() {} surroundContents() {} toString() { return ''; }
}
class TreeWalker {
    constructor(root, show, filter) { this.root = root; this.whatToShow = show; this.filter = filter; this.currentNode = root; this._all = null; this._i = 0; }
    _list() {
        if (!this._all) {
            const out = [];
            const walk = (n) => { for (const c of n.childNodes) { const t = c.nodeType; const bit = 1 << (t - 1); if (this.whatToShow & bit) { const f = this.filter; const r = !f ? 1 : (typeof f === 'function' ? f(c) : f.acceptNode(c)); if (r === 1) out.push(c); if (r === 2) continue; } walk(c); } };
            walk(this.root);
            this._all = out;
        }
        return this._all;
    }
    nextNode() { const a = this._list(); const n = a[this._i++] || null; if (n) this.currentNode = n; return n; }
    previousNode() { const a = this._list(); this._i = Math.max(0, this._i - 2); const n = a[this._i++] || null; if (n) this.currentNode = n; return n; }
    firstChild() { return this.currentNode.firstChild; } parentNode() { return this.currentNode.parentNode; } nextSibling() { return this.currentNode.nextSibling; }
}
const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128 };

// --------------------------------------------------- forms and clicks

function fireClick(el) {
    const ev = new MouseEvent('click', { bubbles: true, cancelable: true, button: 0, view: window });
    ev.isTrusted = true;
    const ok = el.dispatchEvent(ev);
    if (!ok) return false;
    // default actions done in the page
    const t = el.localName;
    if (t === 'input' && (el.type === 'checkbox' || el.type === 'radio')) {
        el.checked = el.type === 'radio' ? true : !el.checked;
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
        return false;
    }
    const lbl = el.closest('label');
    if (lbl && t !== 'input' && t !== 'button') { const c = lbl.control; if (c && c !== el) { fireClick(c); return false; } }
    if (t === 'summary') { const d = el.closest('details'); if (d) { d.open = !d.open; d.dispatchEvent(new Event('toggle')); return false; } }
    const btn = el.closest('button,input[type=submit],input[type=image]');
    if (btn && (btn.localName !== 'button' || btn.type === 'submit') && btn.form) { submitForm(btn.form, btn, true); return false; }
    return true;
}
function submitForm(form, submitter, events) {
    if (events) {
        const ev = new SubmitEvent('submit', { bubbles: true, cancelable: true, submitter });
        ev.isTrusted = true;
        if (!form.dispatchEvent(ev)) return;
    }
    N.navigate('\u0000submit:' + form[ID] + ':' + (submitter ? submitter[ID] : -1), false);
}

// --------------------------------------------------------------- timers

const timers = new Map();
let timerSeq = 1;
let nesting = 0;
function wake() {
    let min = Infinity;
    for (const t of timers.values()) if (t.due < min) min = t.due;
    N.wake(min === Infinity ? -1 : min);
}
function addTimer(fn, ms, args, repeat, raf) {
    const id = timerSeq++;
    const d = Math.max(0, +ms || 0);
    timers.set(id, { fn, due: N.now() + (raf ? 16 : Math.max(nesting > 4 ? 4 : 0, d)), args, repeat: repeat ? Math.max(d, 4) : 0, raf });
    wake();
    return id;
}
const setTimeout = (fn, ms, ...a) => addTimer(fn, ms, a, false);
const setInterval = (fn, ms, ...a) => addTimer(fn, ms, a, true);
const clearTimeout = (id) => { timers.delete(id); wake(); };
const clearInterval = clearTimeout;
const requestAnimationFrame = (fn) => addTimer(fn, 16, [], false, true);
const cancelAnimationFrame = clearTimeout;
const requestIdleCallback = (fn, o) => addTimer(() => fn({ didTimeout: false, timeRemaining: () => 10 }), 1, [], false);
const cancelIdleCallback = clearTimeout;
function runTimers(budgetMs) {
    const start = N.now();
    let ran = 0;
    for (;;) {
        const now = N.now();
        let best = null, bestId = 0;
        for (const [id, t] of timers) if (t.due <= now && (!best || t.due < best.due)) { best = t; bestId = id; }
        if (!best) break;
        if (best.repeat) best.due = now + best.repeat; else timers.delete(bestId);
        nesting++;
        try {
            if (typeof best.fn === 'function') best.fn.apply(window, best.raf ? [now] : best.args);
            else (0, eval)(String(best.fn));
        } catch (e) { reportError(e); }
        nesting--;
        ran++;
        if (N.now() - start > budgetMs) break;
    }
    wake();
    return ran;
}

// ------------------------------------------------------------ network

class Headers {
    constructor(init) {
        this._m = new Map();
        if (init instanceof Headers) init.forEach((v, k) => this.append(k, v));
        else if (Array.isArray(init)) for (const [k, v] of init) this.append(k, v);
        else if (init) for (const k of Object.keys(init)) this.append(k, init[k]);
    }
    append(k, v) { k = String(k).toLowerCase(); const o = this._m.get(k); this._m.set(k, o === undefined ? String(v) : o + ', ' + v); }
    set(k, v) { this._m.set(String(k).toLowerCase(), String(v)); }
    get(k) { const v = this._m.get(String(k).toLowerCase()); return v === undefined ? null : v; }
    has(k) { return this._m.has(String(k).toLowerCase()); }
    delete(k) { this._m.delete(String(k).toLowerCase()); }
    forEach(f, t) { for (const [k, v] of this._m) f.call(t, v, k, this); }
    keys() { return this._m.keys(); } values() { return this._m.values(); } entries() { return this._m.entries(); }
    getSetCookie() { return []; }
    [Symbol.iterator]() { return this._m.entries(); }
}
const enc = (s) => new TextEncoder().encode(s);
class Blob {
    constructor(parts = [], o = {}) {
        this._s = parts.map((p) => typeof p === 'string' ? p : p instanceof Blob ? p._s : (p instanceof ArrayBuffer || ArrayBuffer.isView(p)) ? latin1(p) : String(p)).join('');
        this.type = o.type || '';
    }
    get size() { return enc(this._s).length; }
    text() { return Promise.resolve(this._s); }
    arrayBuffer() { return Promise.resolve(enc(this._s).buffer); }
    slice(a, b, t) { return new Blob([this._s.slice(a, b)], { type: t }); }
    stream() { return null; }
}
const latin1 = (p) => { const u = new Uint8Array(p.buffer || p, p.byteOffset || 0, p.byteLength); try { return new TextDecoder().decode(u); } catch (e) { return ''; } };
class File extends Blob { constructor(parts, name, o = {}) { super(parts, o); this.name = name; this.lastModified = Date.now(); } }
class FormData {
    constructor(form) {
        this._a = [];
        if (form) for (const e of form.elements) {
            if (!e.name || e.disabled) continue;
            const t = e.type;
            if ((t === 'checkbox' || t === 'radio') && !e.checked) continue;
            if (t === 'submit' || t === 'button' || t === 'reset' || t === 'file' || e.localName === 'fieldset') continue;
            this._a.push([e.name, e.value]);
        }
    }
    append(k, v) { this._a.push([String(k), v instanceof Blob ? v : String(v)]); }
    set(k, v) { this.delete(k); this.append(k, v); }
    get(k) { const e = this._a.find((x) => x[0] === k); return e ? e[1] : null; }
    getAll(k) { return this._a.filter((x) => x[0] === k).map((x) => x[1]); }
    has(k) { return this._a.some((x) => x[0] === k); }
    delete(k) { this._a = this._a.filter((x) => x[0] !== k); }
    forEach(f, t) { for (const [k, v] of this._a) f.call(t, v, k, this); }
    entries() { return this._a[Symbol.iterator](); } keys() { return this._a.map((x) => x[0])[Symbol.iterator](); } values() { return this._a.map((x) => x[1])[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
}
function bodyOf(b, headers) {
    if (b === undefined || b === null) return '';
    if (typeof b === 'string') { if (!headers.has('content-type')) headers.set('content-type', 'text/plain;charset=UTF-8'); return b; }
    if (b instanceof URLSearchParams) { if (!headers.has('content-type')) headers.set('content-type', 'application/x-www-form-urlencoded;charset=UTF-8'); return b.toString(); }
    if (b instanceof FormData) { const u = new URLSearchParams(); b.forEach((v, k) => u.append(k, typeof v === 'string' ? v : '')); if (!headers.has('content-type')) headers.set('content-type', 'application/x-www-form-urlencoded;charset=UTF-8'); return u.toString(); }
    if (b instanceof Blob) { if (b.type && !headers.has('content-type')) headers.set('content-type', b.type); return b._s; }
    if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) return latin1(b);
    return String(b);
}
const pending = new Map();
let reqSeq = 1;
function startRequest(method, url, headers, body, done) {
    const id = reqSeq++;
    pending.set(id, done);
    const flat = [];
    headers.forEach((v, k) => flat.push(k, v));
    N.request(id, method, url, flat, body);
    return id;
}
// called by the browser when a request finishes
function deliver(id, status, url, headersFlat, body, error) {
    const f = pending.get(id);
    if (!f) return;
    pending.delete(id);
    const h = new Headers();
    for (let i = 0; i + 1 < headersFlat.length; i += 2) h.append(headersFlat[i], headersFlat[i + 1]);
    try { f(status, url, h, body, error); } catch (e) { reportError(e); }
}
class Response {
    constructor(body = '', init = {}) {
        this._b = typeof body === 'string' ? body : bodyOf(body, new Headers());
        this.status = init.status ?? 200; this.statusText = init.statusText ?? ''; this.headers = init.headers instanceof Headers ? init.headers : new Headers(init.headers);
        this.url = init.url ?? ''; this.redirected = false; this.type = 'basic'; this.bodyUsed = false;
    }
    get ok() { return this.status >= 200 && this.status < 300; }
    text() { this.bodyUsed = true; return Promise.resolve(this._b); }
    json() { this.bodyUsed = true; return new Promise((res, rej) => { try { res(JSON.parse(this._b)); } catch (e) { rej(new SyntaxError('JSON.parse: ' + e.message)); } }); }
    arrayBuffer() { this.bodyUsed = true; return Promise.resolve(enc(this._b).buffer); }
    blob() { return Promise.resolve(new Blob([this._b], { type: this.headers.get('content-type') || '' })); }
    formData() { return Promise.resolve(new FormData()); }
    clone() { return new Response(this._b, this); }
    get body() { return null; }
    static json(d, i) { return new Response(JSON.stringify(d), Object.assign({ headers: { 'content-type': 'application/json' } }, i)); }
    static error() { return new Response('', { status: 0 }); }
    static redirect(u, s = 302) { return new Response('', { status: s, headers: { location: u } }); }
}
class Request {
    constructor(input, init = {}) {
        if (input instanceof Request) { Object.assign(this, input); input = input.url; }
        this.url = new URL(String(input), document.baseURI).href;
        this.method = (init.method || this.method || 'GET').toUpperCase();
        this.headers = new Headers(init.headers || this.headers);
        this._body = init.body ?? this._body;
        this.signal = init.signal || null; this.credentials = init.credentials || 'same-origin'; this.mode = init.mode || 'cors'; this.cache = init.cache || 'default';
    }
    clone() { return new Request(this); }
    text() { return Promise.resolve(bodyOf(this._body, new Headers())); }
    json() { return this.text().then(JSON.parse); }
}
function fetch(input, init = {}) {
    return new Promise((resolve, reject) => {
        let req;
        try { req = new Request(input, init); } catch (e) { reject(new TypeError('Failed to fetch: ' + e.message)); return; }
        const sig = init.signal || req.signal;
        if (sig && sig.aborted) { reject(sig.reason || new DOMException('aborted', 'AbortError')); return; }
        const u = req.url;
        if (u.startsWith('data:')) { const i = u.indexOf(','); const meta = u.slice(5, i); const d = u.slice(i + 1); resolve(new Response(meta.endsWith(';base64') ? atob(d) : decodeURIComponent(d), { status: 200, url: u, headers: { 'content-type': meta.replace(';base64', '') } })); return; }
        const body = bodyOf(req._body, req.headers);
        const id = startRequest(req.method, u, req.headers, body, (status, url, h, b, err) => {
            if (err) reject(new TypeError('Failed to fetch: ' + err));
            else resolve(new Response(b, { status, url, headers: h, statusText: status === 200 ? 'OK' : '' }));
        });
        if (sig) sig.addEventListener('abort', () => { if (pending.delete(id)) reject(sig.reason || new DOMException('The operation was aborted.', 'AbortError')); });
    });
}
class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ''; this.responseText = ''; this.responseType = ''; this.responseURL = ''; this.timeout = 0; this.withCredentials = false; this._h = new Headers(); this._rh = new Headers(); this.upload = new EventTarget(); }
    open(method, url, async = true) { this._m = String(method).toUpperCase(); this._u = new URL(String(url), document.baseURI).href; this._set(1); }
    setRequestHeader(k, v) { this._h.append(k, v); }
    getResponseHeader(k) { return this._rh.get(k); }
    getAllResponseHeaders() { let s = ''; this._rh.forEach((v, k) => { s += k + ': ' + v + '\r\n'; }); return s; }
    overrideMimeType() {}
    get response() {
        if (this.readyState !== 4) return this.responseType === '' || this.responseType === 'text' ? this.responseText : null;
        if (this.responseType === 'json') { try { return JSON.parse(this.responseText); } catch (e) { return null; } }
        if (this.responseType === 'arraybuffer') return enc(this.responseText).buffer;
        if (this.responseType === 'blob') return new Blob([this.responseText]);
        if (this.responseType === 'document') { return null; }
        return this.responseText;
    }
    get responseXML() { return null; }
    _set(s) { this.readyState = s; this._fire('readystatechange'); }
    _fire(t, init) { const ev = t === 'readystatechange' ? new Event(t) : new ProgressEvent(t, init); this.dispatchEvent(ev); }
    send(body) {
        const b = bodyOf(body, this._h);
        this._fire('loadstart');
        this._id = startRequest(this._m, this._u, this._h, b, (status, url, h, text, err) => {
            if (err) { this.status = 0; this._set(4); this._fire('error'); this._fire('loadend'); return; }
            this.status = status; this.statusText = status === 200 ? 'OK' : String(status); this.responseURL = url; this._rh = h;
            this._set(2); this._set(3);
            this.responseText = text;
            this._set(4);
            this._fire('load', { loaded: text.length, total: text.length, lengthComputable: true });
            this._fire('loadend');
        });
    }
    abort() { if (this._id) pending.delete(this._id); this.readyState = 0; this._fire('abort'); }
}
Object.assign(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
for (const k of ['onreadystatechange', 'onload', 'onerror', 'onabort', 'onloadend', 'onloadstart', 'onprogress', 'ontimeout']) XMLHttpRequest.prototype[k] = null;

class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null; }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    static abort(r) { const c = new AbortController(); c.abort(r); return c.signal; }
    static timeout(ms) { const c = new AbortController(); setTimeout(() => c.abort(new DOMException('signal timed out', 'TimeoutError')), ms); return c.signal; }
    static any(list) { const c = new AbortController(); for (const s of list) { if (s.aborted) { c.abort(s.reason); break; } s.addEventListener('abort', () => c.abort(s.reason)); } return c.signal; }
}
class AbortController {
    constructor() { this.signal = new AbortSignal(); }
    abort(r) { const s = this.signal; if (s.aborted) return; s.aborted = true; s.reason = r ?? new DOMException('signal is aborted without reason', 'AbortError'); s.dispatchEvent(new Event('abort')); }
}

// ----------------------------------------------------------------- URL

const DEFAULT_PORT = { 'http:': '80', 'https:': '443', 'ws:': '80', 'wss:': '443', 'ftp:': '21' };
function removeDots(p) {
    const out = [];
    for (const seg of p.split('/')) { if (seg === '..') { if (out.length > 1) out.pop(); } else if (seg !== '.') out.push(seg); }
    let r = out.join('/');
    if (p.endsWith('/.') || p.endsWith('/..')) r += '/';
    return r.startsWith('/') ? r : '/' + r;
}
const pctPath = (s) => s.replace(/[\s"<>`{}]|[^\x00-\x7f]/g, (c) => encodeURIComponent(c));
class URL {
    constructor(url, base) {
        let s = String(url).trim().replace(/[\t\n\r]/g, '');
        const m = /^([a-zA-Z][a-zA-Z0-9+.-]*):(.*)$/.exec(s);
        if (m && !(base !== undefined && /^[a-zA-Z]$/.test(m[1]))) {
            this._parse(m[1].toLowerCase() + ':', m[2]);
        } else {
            if (base === undefined) throw new TypeError('Invalid URL: ' + s);
            const b = base instanceof URL ? base : new URL(base);
            if (s.startsWith('//')) this._parse(b.protocol, s);
            else {
                this._copy(b);
                if (s === '') { this._hash = ''; }
                else if (s.startsWith('#')) this._hash = s;
                else if (s.startsWith('?')) { const h = s.indexOf('#'); this._search = h < 0 ? s : s.slice(0, h); this._hash = h < 0 ? '' : s.slice(h); }
                else {
                    const hi = s.indexOf('#'); const hash = hi < 0 ? '' : s.slice(hi); if (hi >= 0) s = s.slice(0, hi);
                    const qi = s.indexOf('?'); const q = qi < 0 ? '' : s.slice(qi); if (qi >= 0) s = s.slice(0, qi);
                    const path = s.startsWith('/') ? s : b._path.slice(0, b._path.lastIndexOf('/') + 1) + s;
                    this._path = pctPath(removeDots(path)); this._search = q === '?' ? '' : q; this._hash = hash === '#' ? '' : hash;
                }
            }
        }
        this.searchParams = new URLSearchParams(this._search);
        this.searchParams._url = this;
    }
    _copy(b) { this._protocol = b._protocol; this._user = b._user; this._pass = b._pass; this._host = b._host; this._port = b._port; this._path = b._path; this._search = b._search; this._hash = ''; this._opaque = b._opaque; }
    _parse(proto, rest) {
        this._protocol = proto; this._user = ''; this._pass = ''; this._host = ''; this._port = ''; this._search = ''; this._hash = ''; this._opaque = false;
        const hi = rest.indexOf('#'); if (hi >= 0) { this._hash = rest.slice(hi); rest = rest.slice(0, hi); if (this._hash === '#') this._hash = ''; }
        if (DEFAULT_PORT[proto] !== undefined || proto === 'file:' || rest.startsWith('//')) {
            rest = rest.replace(/\\/g, '/').replace(/^\/*/, '');
            const qi = rest.indexOf('?'); if (qi >= 0) { this._search = rest.slice(qi); rest = rest.slice(0, qi); if (this._search === '?') this._search = ''; }
            const si = rest.indexOf('/');
            let auth = si < 0 ? rest : rest.slice(0, si);
            this._path = pctPath(removeDots(si < 0 ? '/' : rest.slice(si)));
            const at = auth.lastIndexOf('@');
            if (at >= 0) { const ui = auth.slice(0, at); auth = auth.slice(at + 1); const c = ui.indexOf(':'); this._user = c < 0 ? ui : ui.slice(0, c); this._pass = c < 0 ? '' : ui.slice(c + 1); }
            const pm = /^(\[[^\]]*\]|[^:]*)(?::(\d*))?$/.exec(auth);
            if (!pm) throw new TypeError('Invalid URL');
            this._host = pm[1].toLowerCase(); this._port = pm[2] && pm[2] !== DEFAULT_PORT[proto] ? String(+pm[2]) : '';
            if (!this._host && proto !== 'file:') throw new TypeError('Invalid URL');
        } else {
            this._opaque = true;
            const qi = rest.indexOf('?'); if (qi >= 0) { this._search = rest.slice(qi); rest = rest.slice(0, qi); }
            this._path = rest;
        }
    }
    get protocol() { return this._protocol; } set protocol(v) { v = String(v).replace(/:?$/, ':').toLowerCase(); if (/^[a-z][a-z0-9+.-]*:$/.test(v)) this._protocol = v; }
    get username() { return this._user; } set username(v) { this._user = String(v); }
    get password() { return this._pass; } set password(v) { this._pass = String(v); }
    get hostname() { return this._host; } set hostname(v) { this._host = String(v).toLowerCase(); }
    get port() { return this._port; } set port(v) { v = String(v); this._port = v === DEFAULT_PORT[this._protocol] ? '' : v; }
    get host() { return this._host + (this._port ? ':' + this._port : ''); }
    set host(v) { const [h, p] = String(v).split(':'); this._host = h.toLowerCase(); this.port = p || ''; }
    get origin() { return this._opaque || this._protocol === 'file:' ? 'null' : this._protocol + '//' + this.host; }
    get pathname() { return this._path; } set pathname(v) { v = String(v); this._path = pctPath(v.startsWith('/') ? v : '/' + v); }
    get search() { return this._search; }
    set search(v) { v = String(v); this._search = v === '' || v === '?' ? '' : (v.startsWith('?') ? v : '?' + v); this.searchParams._load(this._search); }
    get hash() { return this._hash; } set hash(v) { v = String(v); this._hash = v === '' || v === '#' ? '' : (v.startsWith('#') ? v : '#' + v); }
    get href() {
        if (this._opaque) return this._protocol + this._path + this._search + this._hash;
        const auth = this._user ? this._user + (this._pass ? ':' + this._pass : '') + '@' : '';
        return this._protocol + '//' + auth + this.host + this._path + this._search + this._hash;
    }
    set href(v) { const u = new URL(v); Object.assign(this, u); this._copy(u); this._hash = u._hash; this.searchParams._load(this._search); }
    toString() { return this.href; }
    toJSON() { return this.href; }
    static canParse(u, b) { try { new URL(u, b); return true; } catch (e) { return false; } }
    static parse(u, b) { try { return new URL(u, b); } catch (e) { return null; } }
    static createObjectURL() { return 'blob:' + location.origin + '/' + crypto.randomUUID(); }
    static revokeObjectURL() {}
}
const formEnc = (s) => encodeURIComponent(s).replace(/%20/g, '+').replace(/[!'()~]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase());
const formDec = (s) => { try { return decodeURIComponent(s.replace(/\+/g, ' ')); } catch (e) { return s; } };
class URLSearchParams {
    constructor(init = '') {
        this._a = [];
        if (typeof init === 'string' || init instanceof String) this._load(String(init));
        else if (init instanceof URLSearchParams) this._a = init._a.map((x) => x.slice());
        else if (init && typeof init[Symbol.iterator] === 'function') for (const [k, v] of init) this._a.push([String(k), String(v)]);
        else if (init) for (const k of Object.keys(init)) this._a.push([k, String(init[k])]);
    }
    _load(s) { this._a = []; s = s.replace(/^\?/, ''); if (!s) return; for (const p of s.split('&')) { if (!p) continue; const i = p.indexOf('='); this._a.push(i < 0 ? [formDec(p), ''] : [formDec(p.slice(0, i)), formDec(p.slice(i + 1))]); } }
    _sync() { if (this._url) { const s = this.toString(); this._url._search = s ? '?' + s : ''; } }
    get size() { return this._a.length; }
    append(k, v) { this._a.push([String(k), String(v)]); this._sync(); }
    delete(k, v) { this._a = this._a.filter((x) => !(x[0] === k && (v === undefined || x[1] === String(v)))); this._sync(); }
    get(k) { const e = this._a.find((x) => x[0] === k); return e ? e[1] : null; }
    getAll(k) { return this._a.filter((x) => x[0] === k).map((x) => x[1]); }
    has(k, v) { return this._a.some((x) => x[0] === k && (v === undefined || x[1] === String(v))); }
    set(k, v) { const i = this._a.findIndex((x) => x[0] === k); if (i < 0) this._a.push([String(k), String(v)]); else { this._a[i][1] = String(v); this._a = this._a.filter((x, j) => j <= i || x[0] !== k); } this._sync(); }
    sort() { this._a.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); this._sync(); }
    forEach(f, t) { for (const [k, v] of this._a) f.call(t, v, k, this); }
    keys() { return this._a.map((x) => x[0])[Symbol.iterator](); }
    values() { return this._a.map((x) => x[1])[Symbol.iterator](); }
    entries() { return this._a.map((x) => x.slice())[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this._a.map(([k, v]) => formEnc(k) + '=' + formEnc(v)).join('&'); }
}

// ------------------------------------------------------ text, base64

class TextEncoder {
    get encoding() { return 'utf-8'; }
    encode(s = '') {
        s = String(s);
        const out = [];
        for (let i = 0; i < s.length; i++) {
            let c = s.charCodeAt(i);
            if (c >= 0xd800 && c < 0xdc00 && i + 1 < s.length) { const d = s.charCodeAt(i + 1); if (d >= 0xdc00 && d < 0xe000) { c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00); i++; } }
            else if (c >= 0xd800 && c < 0xe000) c = 0xfffd;
            if (c < 0x80) out.push(c);
            else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
            else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
            else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
        }
        return new Uint8Array(out);
    }
    encodeInto(s, dst) { const b = this.encode(s); const n = Math.min(b.length, dst.length); dst.set(b.subarray(0, n)); return { read: s.length, written: n }; }
}
class TextDecoder {
    constructor(label = 'utf-8') { this.encoding = String(label).toLowerCase().replace('utf8', 'utf-8'); this.fatal = false; this.ignoreBOM = false; }
    decode(buf) {
        if (!buf) return '';
        const b = buf instanceof ArrayBuffer ? new Uint8Array(buf) : new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
        if (this.encoding !== 'utf-8') { let s = ''; for (const x of b) s += String.fromCharCode(x); return s; }
        let s = '', i = 0;
        if (b[0] === 0xef && b[1] === 0xbb && b[2] === 0xbf) i = 3;
        const parts = [];
        for (; i < b.length;) {
            const c = b[i++];
            let cp;
            if (c < 0x80) cp = c;
            else if (c >= 0xc2 && c < 0xe0 && i < b.length) cp = ((c & 31) << 6) | (b[i++] & 63);
            else if (c >= 0xe0 && c < 0xf0 && i + 1 < b.length) { cp = ((c & 15) << 12) | ((b[i] & 63) << 6) | (b[i + 1] & 63); i += 2; }
            else if (c >= 0xf0 && c < 0xf5 && i + 2 < b.length) { cp = ((c & 7) << 18) | ((b[i] & 63) << 12) | ((b[i + 1] & 63) << 6) | (b[i + 2] & 63); i += 3; }
            else cp = 0xfffd;
            parts.push(cp);
            if (parts.length > 8192) { s += String.fromCodePoint(...parts); parts.length = 0; }
        }
        return s + String.fromCodePoint(...parts);
    }
}
const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
function btoa(s) {
    s = String(s);
    let o = '';
    for (let i = 0; i < s.length; i += 3) {
        const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2);
        if (a > 255 || b > 255 || c > 255) throw new DOMException('The string contains characters outside of the Latin1 range.', 'InvalidCharacterError');
        const n = (a << 16) | ((b || 0) << 8) | (c || 0);
        o += B64[n >> 18] + B64[(n >> 12) & 63] + (i + 1 < s.length ? B64[(n >> 6) & 63] : '=') + (i + 2 < s.length ? B64[n & 63] : '=');
    }
    return o;
}
function atob(s) {
    s = String(s).replace(/[\s=]/g, '').replace(/-/g, '+').replace(/_/g, '/');
    let o = '';
    for (let i = 0; i < s.length; i += 4) {
        const n = (B64.indexOf(s[i]) << 18) | (B64.indexOf(s[i + 1]) << 12) | ((B64.indexOf(s[i + 2]) & 63) << 6) | (B64.indexOf(s[i + 3]) & 63);
        o += String.fromCharCode(n >> 16);
        if (i + 2 < s.length) o += String.fromCharCode((n >> 8) & 255);
        if (i + 3 < s.length) o += String.fromCharCode(n & 255);
    }
    return o;
}

// ------------------------------------------------------------- window

const window = G;
function makeLocation() {
    const u = () => new URL(N.url());
    const loc = {};
    for (const p of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin']) {
        Object.defineProperty(loc, p, { get: () => u()[p], set: (v) => { const x = u(); x[p] = v; if (p === 'hash') { N.set_url(x.href); window.dispatchEvent(new HashChangeEvent('hashchange')); } else N.navigate(x.href, false); }, enumerable: true });
    }
    Object.defineProperty(loc, 'href', { get: () => u().href, set: (v) => N.navigate(new URL(String(v), N.url()).href, false), enumerable: true });
    loc.assign = (v) => N.navigate(new URL(String(v), N.url()).href, false);
    loc.replace = (v) => N.navigate(new URL(String(v), N.url()).href, true);
    loc.reload = () => N.navigate(N.url(), true);
    loc.toString = () => u().href;
    loc.ancestorOrigins = list([]);
    return loc;
}
const location = makeLocation();
const histStack = [{ state: null }];
const history = {
    get length() { return histStack.length; },
    get state() { return histStack[histStack.length - 1].state; },
    scrollRestoration: 'auto',
    pushState(st, _t, url) { histStack.push({ state: st }); if (url !== undefined && url !== null) N.set_url(new URL(String(url), N.url()).href); },
    replaceState(st, _t, url) { histStack[histStack.length - 1] = { state: st }; if (url !== undefined && url !== null) N.set_url(new URL(String(url), N.url()).href); },
    back() { N.navigate('\u0000back', false); }, forward() { N.navigate('\u0000forward', false); }, go(n) { if (n < 0) this.back(); else if (n > 0) this.forward(); else location.reload(); },
};
const navigator = {
    userAgent: 'Mozilla/5.0 (X11; AI-OS x86_64) AppleWebKit/537.36 (KHTML, like Gecko) QuickJS/0.18 Safari/537.36 AIOS/0.1',
    appName: 'Netscape', appVersion: '5.0 (X11)', appCodeName: 'Mozilla', product: 'Gecko', productSub: '20030107', vendor: '', vendorSub: '',
    platform: 'Linux x86_64', language: 'et-EE', languages: ['et-EE', 'et', 'en-US', 'en'], onLine: true, cookieEnabled: true, doNotTrack: '1',
    hardwareConcurrency: 4, deviceMemory: 8, maxTouchPoints: 0, pdfViewerEnabled: false, webdriver: false,
    plugins: list([]), mimeTypes: list([]),
    javaEnabled: () => false,
    sendBeacon: () => true,
    vibrate: () => false,
    clipboard: { writeText: () => Promise.resolve(), readText: () => Promise.resolve(''), write: () => Promise.resolve() },
    permissions: { query: () => Promise.resolve({ state: 'denied', addEventListener() {} }) },
    mediaDevices: { enumerateDevices: () => Promise.resolve([]), getUserMedia: () => Promise.reject(new DOMException('no camera', 'NotAllowedError')) },
    storage: { estimate: () => Promise.resolve({ quota: 5 << 20, usage: 0 }), persist: () => Promise.resolve(false), persisted: () => Promise.resolve(false) },
    connection: { effectiveType: '4g', downlink: 10, rtt: 50, saveData: false, addEventListener() {} },
    userAgentData: { brands: [{ brand: 'AIOS', version: '1' }], mobile: false, platform: 'Linux', getHighEntropyValues: () => Promise.resolve({ platform: 'Linux', mobile: false }) },
    locks: { request: (n, o, f) => Promise.resolve((typeof o === 'function' ? o : f)({ name: n })) },
};
const screen = { get width() { return Math.round(N.viewport()[0]); }, get height() { return Math.round(N.viewport()[1]); }, get availWidth() { return this.width; }, get availHeight() { return this.height; }, colorDepth: 24, pixelDepth: 24, orientation: { type: 'landscape-primary', angle: 0, addEventListener() {} } };
class Storage {
    getItem(k) { return N.storage('get', String(k)); }
    setItem(k, v) { N.storage('set', String(k), String(v)); }
    removeItem(k) { N.storage('remove', String(k)); }
    clear() { N.storage('clear'); }
    key(i) { return N.storage('keys')[i] ?? null; }
    get length() { return N.storage('keys').length; }
}
const storageProxy = (s) => new Proxy(s, {
    get(t, p) { if (p in t || typeof p !== 'string') { const v = t[p]; return typeof v === 'function' ? v.bind(t) : v; } const v = t.getItem(p); return v === null ? undefined : v; },
    set(t, p, v) { t.setItem(p, v); return true; },
    deleteProperty(t, p) { t.removeItem(p); return true; },
    ownKeys(t) { return N.storage('keys'); },
    getOwnPropertyDescriptor(t, p) { const v = t.getItem(p); return v === null ? undefined : { value: v, enumerable: true, configurable: true }; },
});
const localStorage = storageProxy(new Storage());
const sessionMap = new Map();
const sessionStorage = new Proxy({
    getItem: (k) => sessionMap.has(String(k)) ? sessionMap.get(String(k)) : null,
    setItem: (k, v) => { sessionMap.set(String(k), String(v)); },
    removeItem: (k) => { sessionMap.delete(String(k)); },
    clear: () => sessionMap.clear(),
    key: (i) => [...sessionMap.keys()][i] ?? null,
    get length() { return sessionMap.size; },
}, { get(t, p) { if (p in t) return t[p]; const v = sessionMap.get(p); return v; }, set(t, p, v) { sessionMap.set(p, String(v)); return true; } });

const consoleObj = {};
for (const lv of ['log', 'info', 'warn', 'error', 'debug', 'trace']) {
    consoleObj[lv] = (...a) => N.log(lv, a.map((x) => { if (typeof x === 'string') return x; try { return x instanceof Error ? x.message + (x.stack ? ' @ ' + x.stack.split('\n').slice(0, 8).map((l) => l.trim().replace(/\(?https?:\/\/[^)]*\/([^/)]+)\)?/, '$1').replace(/^at /, '')).join(' | ') : '') : JSON.stringify(x); } catch (e) { return String(x); } }).join(' '));
}
consoleObj.dir = consoleObj.log; consoleObj.table = consoleObj.log; consoleObj.assert = (c, ...a) => { if (!c) consoleObj.error('Assertion failed:', ...a); };
for (const k of ['group', 'groupCollapsed', 'groupEnd', 'time', 'timeEnd', 'timeLog', 'count', 'countReset', 'profile', 'profileEnd', 'clear', 'timeStamp']) consoleObj[k] = () => {};

const perfMarks = [];
const performance = {
    now: () => N.now(),
    timeOrigin: Date.now() - N.now(),
    timing: { navigationStart: Date.now() - N.now(), domContentLoadedEventEnd: 0, loadEventEnd: 0, responseStart: 0, fetchStart: 0 },
    navigation: { type: 0, redirectCount: 0 },
    mark(name) { const m = { name, entryType: 'mark', startTime: N.now(), duration: 0 }; perfMarks.push(m); return m; },
    measure(name, a) { const s = perfMarks.find((m) => m.name === a); const m = { name, entryType: 'measure', startTime: s ? s.startTime : 0, duration: N.now() - (s ? s.startTime : 0) }; perfMarks.push(m); return m; },
    getEntriesByType: (t) => perfMarks.filter((m) => m.entryType === t),
    getEntriesByName: (n) => perfMarks.filter((m) => m.name === n),
    getEntries: () => perfMarks.slice(),
    clearMarks() {}, clearMeasures() {}, clearResourceTimings() {}, setResourceTimingBufferSize() {},
    toJSON() { return {}; },
    addEventListener() {},
    memory: { usedJSHeapSize: 0, totalJSHeapSize: 0, jsHeapSizeLimit: 1 << 30 },
};
const crypto = {
    getRandomValues(a) { for (let i = 0; i < a.length; i++) a[i] = Math.floor(Math.random() * 4294967296); return a; },
    randomUUID() { const h = '0123456789abcdef'; let s = ''; for (let i = 0; i < 36; i++) s += [8, 13, 18, 23].includes(i) ? '-' : i === 14 ? '4' : i === 19 ? h[8 + Math.floor(Math.random() * 4)] : h[Math.floor(Math.random() * 16)]; return s; },
    subtle: { digest: () => Promise.reject(new DOMException('not supported', 'NotSupportedError')) },
};

// observers
const observers = [];
function record(r) {
    for (const o of observers) {
        if (!o._targets.some((t) => t === r.target || (t.contains && t.contains(r.target)))) continue;
        o._q.push(Object.assign({ addedNodes: list([]), removedNodes: list([]), previousSibling: null, nextSibling: null, oldValue: null, attributeNamespace: null }, r));
        if (!o._sched) { o._sched = true; queueMicrotask(() => { o._sched = false; const q = o.takeRecords(); if (q.length) try { o._cb(q, o); } catch (e) { reportError(e); } }); }
    }
}
class MutationObserver {
    constructor(cb) { this._cb = cb; this._targets = []; this._q = []; }
    observe(t) { if (!this._targets.includes(t)) this._targets.push(t); if (!observers.includes(this)) observers.push(this); }
    disconnect() { this._targets = []; const i = observers.indexOf(this); if (i >= 0) observers.splice(i, 1); }
    takeRecords() { const q = this._q; this._q = []; return q; }
}
class IntersectionObserver {
    // everything counts as visible (lazy loaders then load their images)
    constructor(cb, o = {}) { this._cb = cb; this.root = o.root || null; this.rootMargin = o.rootMargin || '0px'; this.thresholds = [].concat(o.threshold ?? 0); this._t = new Set(); }
    observe(t) {
        if (this._t.has(t)) return;
        this._t.add(t);
        setTimeout(() => {
            if (!this._t.has(t)) return;
            const r = t.getBoundingClientRect();
            try { this._cb([{ target: t, isIntersecting: true, intersectionRatio: 1, boundingClientRect: r, intersectionRect: r, rootBounds: new DOMRect(0, 0, innerWidth, innerHeight), time: N.now() }], this); } catch (e) { reportError(e); }
        }, 0);
    }
    unobserve(t) { this._t.delete(t); }
    disconnect() { this._t.clear(); }
    takeRecords() { return []; }
}
// observers are told again after every layout whose boxes changed
const resizeObservers = new Set();
class ResizeObserver {
    constructor(cb) { this._cb = cb; this._t = new Map(); }
    observe(t) {
        if (this._t.has(t)) return;
        this._t.set(t, null);
        resizeObservers.add(this);
        setTimeout(() => this._check(), 0);
    }
    _check() {
        const out = [];
        for (const [t, last] of this._t) {
            const r = t.getBoundingClientRect();
            if (last && last.width === r.width && last.height === r.height) continue;
            this._t.set(t, { width: r.width, height: r.height });
            const sz = [{ inlineSize: r.width, blockSize: r.height }];
            out.push({ target: t, contentRect: new DOMRect(0, 0, r.width, r.height), borderBoxSize: sz, contentBoxSize: sz, devicePixelContentBoxSize: sz });
        }
        if (out.length) try { this._cb(out, this); } catch (e) { reportError(e); }
    }
    unobserve(t) { this._t.delete(t); if (!this._t.size) resizeObservers.delete(this); }
    disconnect() { this._t.clear(); resizeObservers.delete(this); }
}
function laidOut() {
    for (const o of [...resizeObservers]) o._check();
}
class PerformanceObserver { constructor() {} observe() {} disconnect() {} takeRecords() { return []; } static get supportedEntryTypes() { return []; } }
class BroadcastChannel extends EventTarget { constructor(n) { super(); this.name = n; } postMessage() {} close() {} }
class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); this.port1._other = this.port2; this.port2._other = this.port1; } }
class MessagePort extends EventTarget {
    constructor() { super(); this.onmessage = null; }
    postMessage(d) { const o = this._other; setTimeout(() => { o.dispatchEvent(new MessageEvent('message', { data: d })); }, 0); }
    start() {} close() {}
}
class Worker extends EventTarget { constructor() { super(); throw new DOMException('Workers are not supported yet', 'NotSupportedError'); } }
class WebSocket extends EventTarget {
    constructor(url) { super(); this.url = url; this.readyState = 3; setTimeout(() => { this.dispatchEvent(new Event('error')); this.dispatchEvent(new Event('close')); }, 0); }
    send() {} close() {}
}
WebSocket.CONNECTING = 0; WebSocket.OPEN = 1; WebSocket.CLOSING = 2; WebSocket.CLOSED = 3;

function canvas2d(c) {
    const noop = () => {};
    const ctx = { canvas: c, fillStyle: '#000', strokeStyle: '#000', lineWidth: 1, font: '10px sans-serif', globalAlpha: 1, textAlign: 'start', textBaseline: 'alphabetic', globalCompositeOperation: 'source-over', imageSmoothingEnabled: true, shadowBlur: 0, shadowColor: 'transparent', lineCap: 'butt', lineJoin: 'miter' };
    for (const k of ['fillRect', 'strokeRect', 'clearRect', 'beginPath', 'closePath', 'moveTo', 'lineTo', 'arc', 'arcTo', 'rect', 'fill', 'stroke', 'clip', 'save', 'restore', 'translate', 'rotate', 'scale', 'setTransform', 'resetTransform', 'transform', 'drawImage', 'fillText', 'strokeText', 'quadraticCurveTo', 'bezierCurveTo', 'ellipse', 'setLineDash', 'putImageData', 'roundRect']) ctx[k] = noop;
    ctx.measureText = (t) => ({ width: String(t).length * 6, actualBoundingBoxAscent: 8, actualBoundingBoxDescent: 2 });
    ctx.getImageData = (x, y, w, h) => ({ width: w, height: h, data: new Uint8ClampedArray(Math.max(0, w * h * 4)) });
    ctx.createImageData = (w, h) => ({ width: w, height: h, data: new Uint8ClampedArray(Math.max(0, w * h * 4)) });
    ctx.createLinearGradient = ctx.createRadialGradient = ctx.createConicGradient = () => ({ addColorStop: noop });
    ctx.createPattern = () => ({});
    ctx.getLineDash = () => [];
    ctx.isPointInPath = () => false;
    ctx.getTransform = () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 });
    return ctx;
}

function getComputedStyle(el, pseudo) {
    // inline style, the hidden attribute and display defaults; layout
    // values (width/height) from the last layout
    const inline = el && el.style ? el.style : null;
    const tag = el && el.localName;
    const block = /^(div|p|h[1-6]|ul|ol|li|section|article|header|footer|nav|main|aside|form|table|body|html|blockquote|pre|figure|dl|dt|dd|fieldset|details|summary|address|hr)$/;
    const api = {
        getPropertyValue(k) {
            k = String(k).toLowerCase();
            const v = inline ? inline.getPropertyValue(k) : '';
            if (v) return v;
            const r = el && el.getBoundingClientRect ? el.getBoundingClientRect() : null;
            switch (k) {
                case 'display': return el.hasAttribute && el.hasAttribute('hidden') ? 'none' : tag === 'li' ? 'list-item' : tag === 'table' ? 'table' : block.test(tag) ? 'block' : (tag === 'script' || tag === 'style' || tag === 'head' || tag === 'template') ? 'none' : 'inline';
                case 'visibility': return 'visible';
                case 'opacity': return '1';
                case 'position': return 'static';
                case 'width': return (r ? r.width : 0) + 'px';
                case 'height': return (r ? r.height : 0) + 'px';
                case 'font-size': return '16px';
                case 'line-height': return 'normal';
                case 'overflow': case 'overflow-x': case 'overflow-y': return 'visible';
                case 'transform': return 'none';
                case 'box-sizing': return 'content-box';
                case 'direction': return 'ltr';
                case 'pointer-events': return 'auto';
                case 'z-index': return 'auto';
                default: return k.startsWith('margin') || k.startsWith('padding') || k.startsWith('border') && k.endsWith('width') ? '0px' : '';
            }
        },
        getPropertyPriority() { return ''; },
        get length() { return 0; },
        item() { return ''; },
    };
    return new Proxy(api, { get(t, p) { if (p in t) return t[p]; if (typeof p !== 'string') return undefined; return t.getPropertyValue(p === 'cssFloat' ? 'float' : kebab(p)); } });
}
function matchMedia(q) {
    const mql = new EventTarget();
    mql.media = String(q);
    Object.defineProperty(mql, 'matches', { get: () => N.media(String(q)) });
    mql.onchange = null;
    mql.addListener = (f) => mql.addEventListener('change', f);
    mql.removeListener = (f) => mql.removeEventListener('change', f);
    return mql;
}
const CSS = {
    supports: (a, b) => b === undefined ? !/^\s*selector\(/.test(String(a)) || true : true,
    escape: (s) => String(s).replace(/([\0-\x1f\x7f]|^-?\d)|^-$|[^\x80-￿\w-]/g, (c, ctl) => ctl ? (c.length > 1 ? c[0] + '\\' + c.charCodeAt(1).toString(16) + ' ' : '\\' + c.charCodeAt(0).toString(16) + ' ') : '\\' + c),
    px: (n) => n + 'px',
    registerProperty() {},
};
const selection = { rangeCount: 0, isCollapsed: true, type: 'None', anchorNode: null, focusNode: null, getRangeAt: () => new Range(), removeAllRanges() {}, addRange() {}, collapse() {}, toString: () => '', empty() {}, selectAllChildren() {}, containsNode: () => false };
const postMessage = (data, origin) => { setTimeout(() => { const ev = new MessageEvent('message', { data, origin: location.origin, source: window }); window.dispatchEvent(ev); }, 0); };
function structuredClone(v) {
    const seen = new Map();
    const c = (x) => {
        if (typeof x !== 'object' || x === null) return x;
        if (seen.has(x)) return seen.get(x);
        if (x instanceof Date) return new Date(x);
        if (x instanceof RegExp) return new RegExp(x.source, x.flags);
        if (x instanceof Map) { const m = new Map(); seen.set(x, m); x.forEach((v, k) => m.set(c(k), c(v))); return m; }
        if (x instanceof Set) { const s = new Set(); seen.set(x, s); x.forEach((v) => s.add(c(v))); return s; }
        if (ArrayBuffer.isView(x)) return x.slice();
        if (x instanceof ArrayBuffer) return x.slice(0);
        if (typeof x === 'function' || x instanceof Node) throw new DOMException('could not be cloned', 'DataCloneError');
        const o = Array.isArray(x) ? [] : {};
        seen.set(x, o);
        for (const k of Object.keys(x)) o[k] = c(x[k]);
        return o;
    };
    return c(v);
}
const queueMicrotask = (f) => { Promise.resolve().then(() => { try { f(); } catch (e) { reportError(e); } }); };


// ---------------------------------------------------------------- Intl
// QuickJS has no Intl: a small one (English names, the user's time zone
// offset, grouping and fraction digits) so pages that format with it work.
if (typeof G.Intl === 'undefined') {
    const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
    const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
    const pad = (n, w = 2) => String(n).padStart(w, '0');
    const loc = (l) => (Array.isArray(l) ? l[0] : l) || 'en-US';
    class NumberFormat {
        constructor(l, o = {}) {
            this._l = loc(l); this._o = o;
            const cur = o.style === 'currency';
            this._min = o.minimumFractionDigits ?? (cur ? 2 : 0);
            this._max = Math.max(this._min, o.maximumFractionDigits ?? (cur ? 2 : o.style === 'percent' ? 0 : 3));
        }
        _parts(x) {
            const o = this._o;
            let n = Number(x);
            if (o.style === 'percent') n *= 100;
            if (!isFinite(n)) return [{ type: isNaN(n) ? 'nan' : 'infinity', value: isNaN(n) ? 'NaN' : '∞' }];
            const neg = n < 0 || Object.is(n, -0) && false;
            n = Math.abs(n);
            let s;
            if (o.notation === 'compact') {
                const u = [[1e12, 'T'], [1e9, 'B'], [1e6, 'M'], [1e3, 'K']].find(([v]) => n >= v);
                if (u) { const v = n / u[0]; return [{ type: 'integer', value: (neg ? '-' : '') + (v < 10 ? Math.round(v * 10) / 10 : Math.round(v)) + u[1] }]; }
            }
            if (o.maximumSignificantDigits) s = Number(n.toPrecision(o.maximumSignificantDigits)).toString();
            else { s = n.toFixed(this._max); if (this._max > this._min) s = s.replace(/0+$/, (z) => z.slice(0, Math.max(0, z.length - (this._max - this._min)))).replace(/\.$/, ''); }
            let [i, f] = s.split('.');
            if (o.minimumIntegerDigits) i = i.padStart(o.minimumIntegerDigits, '0');
            const et = /^(et|de|fi|fr|ru|sv|es|it|pl|nl)/.test(this._l);
            const grp = et ? (this._l.startsWith('de') || this._l.startsWith('nl') || this._l.startsWith('it') || this._l.startsWith('es') ? '.' : ' ') : ',';
            if (o.useGrouping !== false && i.length > (et ? 4 : 3)) i = i.replace(/\B(?=(\d{3})+(?!\d))/g, grp);
            const parts = [];
            if (neg) parts.push({ type: 'minusSign', value: '-' });
            if (o.style === 'currency') parts.push({ type: 'currency', value: ({ USD: '$', EUR: '€', GBP: '£', JPY: '¥' })[o.currency] || (o.currency + ' ') });
            parts.push({ type: 'integer', value: i });
            if (f) parts.push({ type: 'decimal', value: et ? ',' : '.' }, { type: 'fraction', value: f });
            if (o.style === 'percent') parts.push({ type: 'percentSign', value: '%' });
            if (o.style === 'unit' && o.unit) parts.push({ type: 'literal', value: ' ' }, { type: 'unit', value: o.unit });
            return parts;
        }
        format(x) { return this._parts(x).map((p) => p.value).join(''); }
        formatToParts(x) { return this._parts(x); }
        formatRange(a, b) { return this.format(a) + '–' + this.format(b); }
        resolvedOptions() { return Object.assign({ locale: this._l, numberingSystem: 'latn', style: 'decimal', minimumFractionDigits: this._min, maximumFractionDigits: this._max, useGrouping: 'auto' }, this._o); }
        static supportedLocalesOf(l) { return [].concat(l || []); }
    }
    class DateTimeFormat {
        constructor(l, o = {}) {
            this._l = loc(l);
            o = Object.assign({}, o);
            if (o.dateStyle || o.timeStyle) {
                if (o.dateStyle) Object.assign(o, o.dateStyle === 'full' ? { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' } : o.dateStyle === 'long' ? { year: 'numeric', month: 'long', day: 'numeric' } : o.dateStyle === 'medium' ? { year: 'numeric', month: 'short', day: 'numeric' } : { year: '2-digit', month: 'numeric', day: 'numeric' });
                if (o.timeStyle) Object.assign(o, { hour: 'numeric', minute: '2-digit' }, o.timeStyle !== 'short' ? { second: '2-digit' } : {});
            } else if (!['weekday', 'year', 'month', 'day', 'hour', 'minute', 'second'].some((k) => o[k])) Object.assign(o, { year: 'numeric', month: 'numeric', day: 'numeric' });
            this._o = o;
        }
        _parts(d) {
            d = d === undefined ? new Date() : new Date(d);
            if (isNaN(d)) throw new RangeError('Invalid time value');
            const o = this._o, utc = o.timeZone === 'UTC' || o.timeZone === 'Etc/UTC';
            const g = (k) => utc ? d['getUTC' + k]() : d['get' + k]();
            const y = g('FullYear'), mo = g('Month'), da = g('Date'), wd = g('Day'), h = g('Hours'), mi = g('Minutes'), se = g('Seconds');
            const en = !/^(et|de|fi|fr|ru|sv|nl|pl|it|es)/.test(this._l);
            const h12 = o.hour12 ?? (o.hourCycle ? o.hourCycle === 'h12' || o.hourCycle === 'h11' : (en && this._l !== 'en-GB'));
            const P = []; const lit = (v) => P.push({ type: 'literal', value: v });
            if (o.weekday) { P.push({ type: 'weekday', value: o.weekday === 'long' ? DAYS[wd] : DAYS[wd].slice(0, o.weekday === 'narrow' ? 1 : 3) }); lit(', '); }
            const mon = o.month === 'long' ? MONTHS[mo] : o.month === 'short' ? MONTHS[mo].slice(0, 3) : o.month === 'narrow' ? MONTHS[mo][0] : o.month === '2-digit' ? pad(mo + 1) : String(mo + 1);
            const day = o.day === '2-digit' ? pad(da) : String(da);
            const yr = o.year === '2-digit' ? pad(y % 100) : String(y);
            const textMonth = o.month === 'long' || o.month === 'short';
            const dateBits = [];
            if (textMonth) {
                if (en) { if (o.month) dateBits.push(['month', mon]); if (o.day) { if (o.month) dateBits.push(['literal', ' ']); dateBits.push(['day', day]); } if (o.year) { if (o.day || o.month) dateBits.push(['literal', ', ']); dateBits.push(['year', yr]); } }
                else { if (o.day) dateBits.push(['day', day + '.'], ['literal', ' ']); if (o.month) dateBits.push(['month', mon.toLowerCase()]); if (o.year) dateBits.push(['literal', ' '], ['year', yr]); }
            } else {
                const order = en && this._l !== 'en-GB' ? [['month', o.month && mon], ['day', o.day && day], ['year', o.year && yr]] : [['day', o.day && day], ['month', o.month && mon], ['year', o.year && yr]];
                const sep = en ? '/' : '.';
                order.filter((x) => x[1]).forEach((x, i) => { if (i) dateBits.push(['literal', sep]); dateBits.push(x); });
            }
            for (const [t, v] of dateBits) P.push({ type: t, value: v });
            if (o.hour || o.minute || o.second) {
                if (dateBits.length) lit(en ? ', ' : ' ');
                const hh = h12 ? ((h % 12) || 12) : h;
                if (o.hour) P.push({ type: 'hour', value: o.hour === '2-digit' || !h12 ? pad(hh) : String(hh) });
                if (o.minute) { if (o.hour) lit(':'); P.push({ type: 'minute', value: pad(mi) }); }
                if (o.second) { lit(':'); P.push({ type: 'second', value: pad(se) }); }
                if (h12 && o.hour) { lit(' '); P.push({ type: 'dayPeriod', value: h < 12 ? 'AM' : 'PM' }); }
            }
            if (o.timeZoneName) { lit(' '); P.push({ type: 'timeZoneName', value: utc ? 'UTC' : 'GMT' + (d.getTimezoneOffset() <= 0 ? '+' : '-') + Math.abs(d.getTimezoneOffset() / 60) }); }
            while (P.length && P[P.length - 1].type === 'literal') P.pop();
            if (P.length && P[0].type === 'weekday' && P.length === 2) P.pop();
            return P;
        }
        format(d) { return this._parts(d).map((p) => p.value).join(''); }
        formatToParts(d) { return this._parts(d); }
        formatRange(a, b) { return this.format(a) + ' – ' + this.format(b); }
        resolvedOptions() { const off = -new Date().getTimezoneOffset(); return Object.assign({ locale: this._l, calendar: 'gregory', numberingSystem: 'latn', timeZone: this._o.timeZone || (off === 120 || off === 180 ? 'Europe/Tallinn' : 'UTC') }, this._o); }
        static supportedLocalesOf(l) { return [].concat(l || []); }
    }
    class PluralRules {
        constructor(l, o = {}) { this._l = loc(l); this._o = o; }
        select(n) { n = Math.abs(Number(n)); if (this._o.type === 'ordinal') { const a = n % 10, b = n % 100; return a === 1 && b !== 11 ? 'one' : a === 2 && b !== 12 ? 'two' : a === 3 && b !== 13 ? 'few' : 'other'; } return n === 1 ? 'one' : 'other'; }
        resolvedOptions() { return { locale: this._l, type: this._o.type || 'cardinal', pluralCategories: ['one', 'other'] }; }
        static supportedLocalesOf(l) { return [].concat(l || []); }
    }
    class Collator {
        constructor(l, o = {}) { this._o = o; this._l = loc(l); }
        compare = (a, b) => { a = String(a); b = String(b); if (this._o.sensitivity === 'base' || this._o.sensitivity === 'accent') { a = a.toLowerCase(); b = b.toLowerCase(); } if (this._o.numeric) { const na = parseFloat(a), nb = parseFloat(b); if (!isNaN(na) && !isNaN(nb) && na !== nb) return na < nb ? -1 : 1; } return a.localeCompare(b); };
        resolvedOptions() { return Object.assign({ locale: this._l, usage: 'sort', sensitivity: 'variant' }, this._o); }
        static supportedLocalesOf(l) { return [].concat(l || []); }
    }
    class RelativeTimeFormat {
        constructor(l, o = {}) { this._o = o; this._l = loc(l); }
        format(v, unit) {
            unit = String(unit).replace(/s$/, '');
            v = Number(v);
            if (this._o.numeric === 'auto') { if (v === 0 && unit === 'day') return 'today'; if (v === 1 && unit === 'day') return 'tomorrow'; if (v === -1 && unit === 'day') return 'yesterday'; if (v === 0) return 'now'; }
            const n = Math.abs(v), u = unit + (n === 1 ? '' : 's');
            return v < 0 || Object.is(v, -0) ? n + ' ' + u + ' ago' : 'in ' + n + ' ' + u;
        }
        formatToParts(v, u) { return [{ type: 'literal', value: this.format(v, u) }]; }
        resolvedOptions() { return Object.assign({ locale: this._l, style: 'long', numeric: 'always' }, this._o); }
        static supportedLocalesOf(l) { return [].concat(l || []); }
    }
    class ListFormat {
        constructor(l, o = {}) { this._o = o; }
        format(list) { const a = [...list].map(String); const w = this._o.type === 'disjunction' ? 'or' : 'and'; if (a.length < 3) return a.join(' ' + w + ' '); return a.slice(0, -1).join(', ') + ', ' + w + ' ' + a[a.length - 1]; }
        formatToParts(l) { return [{ type: 'literal', value: this.format(l) }]; }
    }
    class Locale {
        constructor(tag, o = {}) { const p = String(tag).split(/[-_]/); this.baseName = String(tag); this.language = p[0].toLowerCase(); this.region = p.find((x, i) => i && x.length === 2) ? p.find((x, i) => i && x.length === 2).toUpperCase() : undefined; this.script = undefined; Object.assign(this, o); }
        toString() { return this.baseName; }
        maximize() { return this; } minimize() { return this; }
        getTextInfo() { return { direction: 'ltr' }; } get textInfo() { return { direction: 'ltr' }; }
        getWeekInfo() { return { firstDay: 1, weekend: [6, 7], minimalDays: 4 }; } get weekInfo() { return this.getWeekInfo(); }
    }
    class Segmenter {
        constructor(l, o = {}) { this._g = o.granularity || 'grapheme'; }
        segment(s) {
            s = String(s);
            const out = [];
            if (this._g === 'word') { const re = /\w+|[^\w]/gu; let m; while ((m = re.exec(s))) out.push({ segment: m[0], index: m.index, input: s, isWordLike: /\w/.test(m[0]) }); }
            else if (this._g === 'sentence') { const re = /[^.!?]+[.!?]*\s*/g; let m; while ((m = re.exec(s))) out.push({ segment: m[0], index: m.index, input: s }); }
            else { let i = 0; for (const ch of s) { out.push({ segment: ch, index: i, input: s }); i += ch.length; } }
            out.containing = (i) => out.find((x) => i >= x.index && i < x.index + x.segment.length);
            return out;
        }
    }
    class DisplayNames { constructor(l, o = {}) { this._o = o; } of(code) { return String(code); } }
    G.Intl = {
        NumberFormat, DateTimeFormat, PluralRules, Collator, RelativeTimeFormat, ListFormat, Locale, Segmenter, DisplayNames,
        getCanonicalLocales: (l) => [].concat(l || []),
        supportedValuesOf: (k) => k === 'timeZone' ? ['UTC', 'Europe/Tallinn'] : k === 'currency' ? ['EUR', 'USD'] : [],
    };
    Number.prototype.toLocaleString = function (l, o) { return new NumberFormat(l, o).format(this); };
    Date.prototype.toLocaleDateString = function (l, o) { return new DateTimeFormat(l, Object.assign({ year: 'numeric', month: 'numeric', day: 'numeric' }, o)).format(this); };
    Date.prototype.toLocaleTimeString = function (l, o) { return new DateTimeFormat(l, Object.assign({ hour: 'numeric', minute: '2-digit', second: '2-digit' }, o)).format(this); };
    Date.prototype.toLocaleString = function (l, o) { return new DateTimeFormat(l, o || { year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: '2-digit', second: '2-digit' }).format(this); };
}

// --------------------------------------------------------- install

const globals = {
    window, self: window, globalThis: window, document, location, history, navigator, screen, localStorage, sessionStorage, console: consoleObj, performance, crypto, customElements, CSS,
    Node, Element, HTMLElement, Document, HTMLDocument: Document, DocumentFragment, ShadowRoot, CharacterData, Text, Comment, Attr: Object, DOMTokenList, DOMRect, DOMRectReadOnly: DOMRect, DOMException, NodeFilter, Range, TreeWalker, NodeList: Array, HTMLCollection: Array,
    HTMLAnchorElement, HTMLAreaElement, HTMLImageElement, HTMLInputElement, HTMLTextAreaElement, HTMLSelectElement, HTMLOptionElement, HTMLButtonElement, HTMLFormElement, HTMLLabelElement,
    HTMLScriptElement, HTMLLinkElement, HTMLStyleElement, HTMLMetaElement, HTMLIFrameElement, HTMLTemplateElement, HTMLCanvasElement, HTMLMediaElement, HTMLVideoElement, HTMLAudioElement, HTMLSourceElement,
    HTMLDetailsElement, HTMLDialogElement, HTMLTableElement, HTMLTableRowElement, HTMLTableCellElement, HTMLTableSectionElement, HTMLOListElement, HTMLUListElement, HTMLLIElement, HTMLDivElement, HTMLSpanElement,
    HTMLParagraphElement, HTMLHeadingElement, HTMLBodyElement, HTMLHeadElement, HTMLHtmlElement, HTMLBRElement, HTMLHRElement, HTMLPreElement, HTMLTitleElement, HTMLFieldSetElement, HTMLLegendElement,
    HTMLUnknownElement, HTMLPictureElement, HTMLOutputElement, HTMLProgressElement, HTMLSlotElement, SVGElement, SVGSVGElement,
    Image: function Image(w, h) { const i = document.createElement('img'); if (w !== undefined) i.width = w; if (h !== undefined) i.height = h; return i; },
    Option: HTMLOptionElement, Audio: HTMLAudioElement,
    EventTarget, Event, CustomEvent, UIEvent, MouseEvent, PointerEvent, WheelEvent, KeyboardEvent, InputEvent, FocusEvent, SubmitEvent, ErrorEvent, MessageEvent, ProgressEvent, PopStateEvent, HashChangeEvent, PageTransitionEvent, AnimationEvent, TransitionEvent, TouchEvent, PromiseRejectionEvent, StorageEvent,
    setTimeout, setInterval, clearTimeout, clearInterval, requestAnimationFrame, cancelAnimationFrame, requestIdleCallback, cancelIdleCallback, queueMicrotask, structuredClone,
    fetch, Headers, Request, Response, XMLHttpRequest, FormData, Blob, File, AbortController, AbortSignal, URL, URLSearchParams, TextEncoder, TextDecoder, atob, btoa,
    DOMParser, XMLSerializer, CSSStyleSheet, StyleSheet: CSSStyleSheet, CSSRule: Object, MutationObserver, IntersectionObserver, ResizeObserver, PerformanceObserver, BroadcastChannel, MessageChannel, MessagePort, Worker, WebSocket, Storage,
    getComputedStyle, matchMedia, postMessage, reportError,
    getSelection: () => selection,
    alert: (m) => N.log('info', 'alert: ' + m), confirm: (m) => { N.log('info', 'confirm: ' + m); return false; }, prompt: () => null, print: () => {},
    open: (u) => { if (u) N.navigate(new URL(String(u), N.url()).href, false); return null; }, close: () => {}, focus: () => {}, blur: () => {}, stop: () => {},
    scrollTo: (x, y) => { const v = typeof x === 'object' && x ? x.top : y; N.scroll_to(+v || 0); },
    scrollBy: (x, y) => { const v = typeof x === 'object' && x ? x.top : y; N.scroll_to(N.viewport()[2] + (+v || 0)); },
    scroll: (x, y) => window.scrollTo(x, y),
    moveTo() {}, resizeTo() {},
    name: '', status: '', closed: false, isSecureContext: true, origin: '', devicePixelRatio: 1, frames: window, length: 0, opener: null, frameElement: null,
    visualViewport: null, speechSynthesis: undefined, trustedTypes: undefined, chrome: undefined,
};
for (const k of Object.keys(globals)) {
    try { Object.defineProperty(G, k, { value: globals[k], writable: true, configurable: true, enumerable: false }); } catch (e) {}
}
for (const [k, g] of [['innerWidth', () => N.viewport()[0]], ['innerHeight', () => N.viewport()[1]], ['outerWidth', () => N.viewport()[0]], ['outerHeight', () => N.viewport()[1]], ['scrollY', () => N.viewport()[2]], ['pageYOffset', () => N.viewport()[2]], ['scrollX', () => 0], ['pageXOffset', () => 0], ['screenX', () => 0], ['screenY', () => 0], ['screenLeft', () => 0], ['screenTop', () => 0], ['top', () => window], ['parent', () => window]]) {
    Object.defineProperty(G, k, { get: g, set() {}, configurable: true });
}
Object.defineProperty(G, 'origin', { get: () => location.origin, configurable: true });
// window is an EventTarget (also when its methods are called unbound)
Object.setPrototypeOf(G, EventTarget.prototype);
for (const k of ['addEventListener', 'removeEventListener', 'dispatchEvent']) {
    const f = EventTarget.prototype[k];
    Object.defineProperty(G, k, { value: function (...a) { return f.apply(this === undefined || this === null ? G : this, a); }, writable: true, configurable: true });
}
for (const t of ['load', 'unload', 'beforeunload', 'error', 'resize', 'scroll', 'message', 'popstate', 'hashchange', 'focus', 'blur', 'online', 'offline', 'pageshow', 'pagehide', 'storage', 'unhandledrejection', 'keydown', 'keyup', 'click', 'DOMContentLoaded']) {
    const k = 'on' + t.toLowerCase();
    Object.defineProperty(G, k, { get() { const h = handlers.get(G); return (h && h[k]) || null; }, set(f) { let h = handlers.get(G); if (!h) handlers.set(G, h = {}); h[k] = typeof f === 'function' ? f : null; }, configurable: true });
}

// the browser's entry points (hidden from pages behind a symbol-keyed object)
const aios = {
    runTimers,
    laidOut,
    deliver,
    pendingRequests: () => pending.size,
    timerCount: () => timers.size,
    setCurrentScript(id) { document.currentScript = id < 0 ? null : W(id); },
    readyState(s) {
        document.readyState = s;
        document.dispatchEvent(new Event('readystatechange'));
        if (s === 'interactive') document.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }));
        if (s === 'complete') {
            window.dispatchEvent(new Event('load'));
            window.dispatchEvent(new PageTransitionEvent('pageshow'));
        }
    },
    // a click from the user on node `id`: true = do the default (follow a link)
    click(id, x, y) {
        const el = W(id);
        if (!el) return true;
        const target = el.nodeType === 1 ? el : el.parentElement;
        if (!target) return true;
        const init = { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 0, buttons: 1, view: window };
        for (const t of ['pointerdown', 'mousedown']) target.dispatchEvent(t === 'pointerdown' ? new PointerEvent(t, init) : new MouseEvent(t, init));
        if (target.focus && target.matches('input,textarea,select,button,a[href],[tabindex]')) target.focus();
        for (const t of ['pointerup', 'mouseup']) target.dispatchEvent(t === 'pointerup' ? new PointerEvent(t, Object.assign({}, init, { buttons: 0 })) : new MouseEvent(t, Object.assign({}, init, { buttons: 0 })));
        return fireClick(target);
    },
    // the user typed into a field: value already updated
    input(id, key) {
        const el = W(id);
        if (!el) return true;
        const kd = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
        const go = el.dispatchEvent(kd);
        if (go && key.length === 1) el.dispatchEvent(new KeyboardEvent('keypress', { key, bubbles: true, cancelable: true }));
        el.dispatchEvent(new InputEvent('input', { bubbles: true, data: key.length === 1 ? key : null }));
        el.dispatchEvent(new KeyboardEvent('keyup', { key, bubbles: true }));
        return go;
    },
    change(id) { const el = W(id); if (el) el.dispatchEvent(new Event('change', { bubbles: true })); },
    // Enter in a field / a submit button: false = the page handled it
    submit(id) {
        const el = W(id);
        if (!el) return true;
        const kd = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
        if (!el.dispatchEvent(kd)) return false;
        const f = el.form || el.closest('form');
        if (!f) return true;
        const ev = new SubmitEvent('submit', { bubbles: true, cancelable: true, submitter: null });
        ev.isTrusted = true;
        return f.dispatchEvent(ev);
    },
    scrolled() { window.dispatchEvent(new Event('scroll')); document.dispatchEvent(new Event('scroll', { bubbles: true })); },
    resized() { window.dispatchEvent(new Event('resize')); },
    nodeOf(w) { return w && w[ID] !== undefined ? w[ID] : -1; },
};
Object.defineProperty(G, Symbol.for('aios'), { value: aios });
})(globalThis);
