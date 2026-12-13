#!/usr/bin/env python3
"""Wiktionary (the kaikki.org extract) -> engine/data/juhans/tables/et_forms.txt,
the Estonian engine's word forms (CC BY-SA 4.0; see tables/README.md).

  curl -o et.jsonl https://kaikki.org/dictionary/Estonian/kaikki.org-dictionary-Estonian.jsonl
  python3 -I tools/mk_et_forms.py et.jsonl engine/data/juhans/tables/et_forms.txt

Run it with -I and keep the download in a directory of its own: it is
untrusted data."""
import json,sys
src,out=sys.argv[1],sys.argv[2]
N={}; V={}
def first(fs,*tags):
    t=set(tags); r=[]
    for f in fs:
        if set(f.get('tags',[]))==t and f['form'] not in ('-','—') and f['form'] not in r and '|' not in f['form']: r.append(f['form'])
    return '/'.join(r[:3])
for line in open(src):
    j=json.loads(line); w=j['word']; p=j.get('pos'); fs=j.get('forms',[])
    if ' ' in w or not w.islower() or not fs: continue
    if p in ('noun','adj','pron','num'):
        g=first(fs,'genitive','singular')
        if not g: continue
        row=[w,g,first(fs,'partitive','singular'),first(fs,'illative','singular'),first(fs,'nominative','plural'),first(fs,'genitive','plural'),first(fs,'partitive','plural')]
        if p=='adj': row+= [first(fs,'comparative'), first(fs,'superlative')]
        # homographs (kott "bag" and kott "seine"): the first entry is the
        # common one; later entries' forms become alternatives
        if w not in N:
            N[w]=row
        else:
            old=N[w]
            for i in range(1, min(len(old), len(row))):
                for x in row[i].split('/'):
                    if x and x not in old[i].split('/'): old[i]=(old[i]+'/'+x) if old[i] else x
    elif p=='verb':
        da=first(fs,'infinitive','infinitive-da')
        if not da: continue
        row=[w,da,first(fs,'first-person','indicative','present','singular'),first(fs,'first-person','indicative','past','singular'),
             first(fs,'imperative','present','second-person','singular'),first(fs,'active','past','participle'),
             first(fs,'impersonal','indicative','present'),first(fs,'passive','past','participle')]
        V[w]=row
with open(out,'w') as o:
    o.write("# Estonian word forms from Wiktionary (en.wiktionary.org, via the kaikki.org extract of 2026-10-30), CC BY-SA 4.0.\n")
    o.write("# N word|gen sg|part sg|ill sg|nom pl|gen pl|part pl[|comparative|superlative]; V ma-inf|da-inf|1sg present|1sg past|imperative 2sg|nud participle|impersonal present|tud participle\n")
    for w in sorted(N): o.write('N'+'|'.join(N[w]).rstrip('|')+"\n")
    for w in sorted(V): o.write('V'+'|'.join(V[w]).rstrip('|')+"\n")
print(len(N),len(V))
