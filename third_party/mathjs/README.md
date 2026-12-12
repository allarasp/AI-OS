# math.js 15.3.0

The computation engine of Juku's `calculate` tool (ROADMAP phase E):
symbolic simplification and derivatives, units, matrices, complex and big
numbers. `kernel/src/ai/compute.rs` loads it once into a QuickJS runtime
with no natives (no files, network or settings).

- Source: https://registry.npmjs.org/mathjs/-/mathjs-15.3.0.tgz,
  `lib/browser/math.js` (the minified UMD bundle), unchanged.
- Licence: Apache-2.0 (`LICENSE`), Copyright (C) 2013-2026 Jos de Jong.
  It bundles decimal.js and other MIT-licensed libraries
  (`BUNDLED_LICENSES.txt`).
