# Juhan engine tables

Reference data the Juhan engines load with `// data: NAME` (as the string
`TABLE_NAME`); see docs/JUHAN_ENGINES.md.

- `et_forms.txt`: Estonian word forms, 4486 nouns and adjectives (genitive,
  partitive, illative, the plural's nominative, genitive and partitive,
  comparison) and 676 verbs (da-infinitive, present and past 1st person,
  imperative, participles, impersonal). From Wiktionary
  (https://en.wiktionary.org), via the kaikki.org machine-readable extract
  of 2026-10-30 (https://kaikki.org/dictionary/Estonian/), by
  `tools/mk_et_forms.py`. Licence: Creative Commons Attribution-ShareAlike
  4.0 (CC BY-SA 4.0, https://creativecommons.org/licenses/by-sa/4.0/), by
  the Wiktionary contributors; this file is an adaptation under the same
  licence (only the listed forms are kept; homographs' forms are merged,
  the first entry's first). Checked against the 70 words it shares with
  chapter 1 of the AI-OS training package V2.0: all agree.
- `aios_commands.txt`: AI-OS's console commands and settings, generated
  from the kernel source by `tools/mk_aios_tables.py` (MIT, like AI-OS);
  `tools/test_engines.py` fails when it is stale.

The other engines' tables are in their own source (`engines/*.js`):
IANA port assignments, HTTP status codes (RFC 9110), private ranges
(RFC 1918, 6598), 802.11 PHY rates, manufacturers' datasheet values,
E-series (IEC 60063), AWG chassis ampacity, the rustc error index.
