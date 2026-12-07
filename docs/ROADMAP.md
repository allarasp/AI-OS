# AI-OS roadmap and long-term architecture

The goal is a complete desktop OS: desktop, browser, video, office tools,
paint, terminal, files, calculator, games, and Claude woven through all of
it. This document says how to get there without becoming a slower copy of
Linux, and in what order.

## Design decisions

### 1. One address space, isolation by construction, not by hardware rings

The kernel already runs everything in one identity-mapped address space. That
gives zero-cost system calls and zero-copy sharing. Apps will **not** be
native code in ring 3. They will be **WebAssembly components**, compiled ahead
of time to native code by the kernel and run against capability handles:

- Memory safety and isolation come from Wasm's sandbox, so a buggy app can't
  corrupt the kernel. No page-table switches and no TLB flushes.
- Any language that targets Wasm works: Rust, C/C++, Zig, AssemblyScript.
- **AI-written tools become safe.** Claude can write a small program, the
  kernel validates and compiles it, and it runs with only the capabilities the
  user granted. This is the core difference from conventional OSes: software
  that Claude writes on demand is a first-class citizen.
- Capabilities instead of a global namespace: an app gets "this document",
  "this folder", "network to youtube.com", never "the whole disk".

The first runtime is an interpreter (fast to bring up). A compiler from Wasm
to x86-64 follows once apps exist to measure.

### 2. Surfaces and intents instead of windows and menus

The desktop is a compositor of **surfaces** (app views) arranged by intent:
"edit this report while watching that video". The AI can lay surfaces out,
open the right tool for a request, and pass data between apps through typed
handles instead of the clipboard. A mouse-driven conventional layout (tiles,
floating windows, a launcher) stays available. Rendering stays software-first
on the CPU (AVX2) with damage tracking. That is enough for 1080p/1440p desktop
UI at 60 Hz on the i5-7500. A GPU driver for the HD 630 is a later
optimisation, not a prerequisite.

### 3. Every app is AI-addressable

Each app exposes its state and actions as a schema (like the self-model and
tunables today), so Claude can operate any app: "make column C a currency and
chart it", "crop the image to the face", "summarise this page". The same
bounded, journaled transaction model the kernel uses for hardware applies to
documents: every AI edit can be undone and shows who made it and why.

### 4. Storage: a versioned object store

Rather than a POSIX file system, storage is a log-structured, copy-on-write
**object store** with snapshots: instant undo for any file, safe updates, and
crash consistency without fsck. Objects carry metadata and an AI-built
semantic index ("the spreadsheet with last spring's budget"). A file-manager
view and import/export of ordinary files (FAT/exFAT USB sticks) sit on top.

### 5. Claude Code

Claude Code is a Node.js program. Running it unchanged would mean porting a
JavaScript engine plus a large Node API surface, which is a big project with
a moving target. The plan:

1. **Now:** Claude Code on your PC develops AI-OS remotely through
   `tools/aios` (done).
2. **Native coding agent:** the OS's own agent loop (already speaks the
   Messages API with tools) gets file, build and run tools over the object
   store and the Wasm runtime: a Claude Code-style environment designed for
   AI-OS.
3. **Compatibility, later:** a JavaScript engine (QuickJS-class, embedded as a
   Wasm component) plus a Node API shim, enough to run Claude Code itself.

### 6. The web and video, staged honestly

A full modern browser engine is the largest single component of any desktop
OS. The plan has stages, each useful on its own:

1. **Reader browser:** HTML5 parser, CSS subset, text layout, PNG/JPEG/WebP,
   forms, a full Mozilla CA root store. Most documentation, news and wikis
   become readable. Claude can browse with it as a tool. (Done, with
   cookies, history, bookmarks, an encrypted password vault and images.)
1b. **Styled pages (done, first version):** pages are drawn with their own
   CSS: a DOM tree builder, a CSS parser and cascade (selectors up to
   `:has()`/`:is()`, media queries, custom properties, `calc()`), real
   anti-aliased fonts (Noto Sans/Serif/Mono via fontdue), and a layout
   engine with block flow and margin collapsing, inline formatting, floats,
   flexbox, CSS grid (templates, named areas, auto-placement), tables,
   positioning, transforms (translate), opacity and overflow clipping.
   Form controls and links work in the styled view; F9 switches to the
   reader view. Code: `kernel/src/web/{dom,css,style,layout}.rs`,
   `kernel/src/gfx/font.rs`. SVG (done): inline `<svg>` and SVG images
   (`<img>`, CSS backgrounds, `mask-image` icons) through an anti-aliased
   path rasterizer (`kernel/src/web/svg.rs`): paths, shapes, use/symbol,
   transforms, viewBox, fill rules, strokes, currentColor; images keep
   their alpha. Not yet: SVG text, clipping, masks and real gradients,
   WebP, web fonts, CSS gradients, box shadows, scrolling inside `overflow: auto` boxes.
2. **JavaScript (done, first version):** QuickJS-ng 0.18 (MIT, vendored in
   `kernel/js/`, compiled with zig cc by `kernel/build.rs` against a small
   libc in `kernel/js/libc.c` + `kernel/src/js/libc.rs`). Page scripts run in
   order (sync, defer, async, inserted); the DOM lives in Rust
   (`web/dom.rs`) and `kernel/src/js/{dom.rs,prelude.js}` expose it:
   elements, events, timers, fetch/XHR, cookies (HttpOnly hidden),
   localStorage, URL, observers, custom elements, DOMParser, a small Intl.
   Script changes restyle incrementally (`layout::restyle`). `about:jstest`
   is the self-test; `jspage <code>` evaluates in the page from the shell;
   `set browser_js=off` turns scripts off. ES modules (done): import maps,
   static/dynamic imports, top-level await, `data:` modules; the import
   graph is prefetched by scanning sources (`js/modules.rs`), and page JS
   runs on its own 8 MB stack. Also constructable stylesheets, shadow roots
   (kept apart from the page, not drawn yet), live `childNodes`, and HTML
   comments kept in the DOM. GitHub's React pages run. Scripts and style
   work run on the service core (done): the screen no longer freezes while a
   page computes. Not yet: workers, WebSocket, canvas drawing; GitHub's
   folder view stays empty after client-side navigation.
3. **YouTube client (FreeTube-style):** talks to the video API directly, with
   no ads and no tracking. Needs AAC/Opus audio decode (Intel HDA driver) and
   software VP9/AV1 decode. dav1d-class code decodes 1080p AV1 in real time on
   4 Kaby Lake cores, so a GPU isn't required. This can arrive before stage 2
   because it doesn't need a general JS engine.

## Milestones

| # | Milestone | Contents |
|---|---|---|
| 1 | Remote development (done) | Port 7700 service, pairing, screenshots, hot deploy with rollback, `tools/aios`, `CLAUDE.md` |
| 2 | Persistence | AHCI driver and `make persist` (done, verified on the EliteDesk); NVMe driver; object store on a data partition; journal, logs and conversations survive reboots |
| 3 | Desktop (first version done: compositor, windows, dock, USB mouse, Files, Notes, Calculator, Monitor) | Native Intel display: native resolution done (plane + scaler); next: page flipping/vsync and full modesetting, USB hubs, HID mouse/keyboard (report-descriptor parsing), PS/2 mouse; compositor with surfaces, cursor, damage tracking; UI toolkit (layout, text editing, scrolling, theming) |
| 4 | App runtime | Wasm interpreter + capability API (surfaces, input, storage, network); app launcher; first apps: terminal, file manager, calculator |
| 5 | Creative and office | Text/document editor (rich text, styles, export to .docx/PDF), spreadsheet (formula engine, charts, .xlsx import/export), paint (layers, brushes, selections), all AI-addressable |
| 6 | Media | Intel HDA audio, PNG/JPEG/WebP, Opus/AAC, VP9/AV1 software decode, video player, YouTube client |
| 7 | Web | Reader browser with full CA root store, images, POST forms, cookies, history, bookmarks, password vault (done); styled view from page CSS: fonts, cascade, block/inline/float/flex/grid/table layout (done); JavaScript with a DOM and ES modules, scripts on a service core (done); SVG (done); next: `<video>` |
| 7b | Native AI (first version done) | Own inference engine and training (LoRA), gated continual learning, memory, Learning Center ([AI_ENGINE.md](AI_ENGINE.md)); next: f16 KV cache, Q4_K kernels for 1.7B/4B models, semantic retrieval, web research into unverified facts, engine memory isolation, from-scratch pretraining |
| 8 | Native coding agent | Claude Code-style environment over the object store and Wasm toolchain; then the Node compatibility layer |
| 9 | Games | Small native titles on the toolkit; later a Wasm game API with audio and gamepad |
| ∞ | Optimisation | Wasm→x86-64 compiler, interrupts instead of polling (MSI-X), per-core work placement by the AI, HD 630 GPU acceleration |

Across all milestones: the AI has a live model of the system, every change is
bounded and journaled, and each step is measured on the real EliteDesk.
