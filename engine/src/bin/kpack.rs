//! Knowledge package tool (host): the same checks, search and grading as
//! the kernel. `tools/kpack.py` wraps it (ZIP files, the exam on the
//! machine).
//!
//!   kpack check DIR              check a package folder, print a summary
//!   kpack search DIR QUESTION    the passages and the recipe it would use
//!   kpack recipes DIR            which recipe each exam question gets
//!   kpack grade                  stdin: {"case": {...}, "answer": "..."} lines
//!                                stdout: 1 or 0 per line
use aios_engine::kpack;
use std::io::{BufRead, Write};

fn read_dir(dir: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    fn walk(root: &std::path::Path, p: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(p).unwrap_or_else(|e| panic!("{}: {}", p.display(), e)) {
            let e = e.unwrap();
            let path = e.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.push((rel, std::fs::read(&path).unwrap()));
            }
        }
    }
    walk(std::path::Path::new(dir), std::path::Path::new(dir), &mut out);
    out
}

fn load(dir: &str) -> kpack::Package {
    let mut files = read_dir(dir);
    kpack::strip_root(&mut files);
    match kpack::parse(&files) {
        Ok(p) => p,
        Err(es) => {
            for e in es {
                eprintln!("error: {}", e);
            }
            std::process::exit(1);
        }
    }
}

fn texts(p: &kpack::Package) -> (Vec<String>, Vec<String>) {
    (p.passages.iter().map(|x| format!("{} {}", x.title, x.text)).collect(), p.recipes.iter().map(kpack::recipe_text).collect())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(|s| s.as_str()) {
        Some("check") => {
            let p = load(&a[2]);
            for w in &p.warnings {
                println!("warning: {}", w);
            }
            let m = &p.manifest;
            let dev = p.exam.iter().filter(|c| c.split == kpack::Split::Dev).count();
            println!("{} {} \"{}\": {} passages, {} recipes ({} program, {} steps), {} tables, {} engines, exam {} ({} dev, {} final)", m.id, m.version, m.title, p.passages.len(), p.recipes.len(), p.recipes.iter().filter(|r| r.method == kpack::Method::Program).count(), p.recipes.iter().filter(|r| r.method == kpack::Method::Steps).count(), p.tables.len(), p.engines.len(), p.exam.len(), dev, p.exam.len() - dev);
            println!("ok");
        }
        Some("search") => {
            let p = load(&a[2]);
            let q = &a[3];
            let lang = if aios_engine::reflex::is_estonian(q) { "et" } else { "en" };
            let (pt, rt) = texts(&p);
            let pix = kpack::Index::build(&pt);
            for (d, s, c) in pix.search(q, 3) {
                println!("passage {:.2} ({:.0}%): {}", s, c * 100.0, p.passages[d].title);
            }
            let rix = kpack::Index::build(&rt);
            for (d, s, c) in rix.search(q, 3) {
                println!("recipe  {:.2} ({:.0}%): {}", s, c * 100.0, p.recipes[d].id);
            }
            match kpack::best_recipe(&p.recipes, &rix, q, lang) {
                Some((r, _)) => println!("uses recipe {} ({})", r.id, r.method.name()),
                None => println!("no recipe"),
            }
        }
        Some("recipes") => {
            let p = load(&a[2]);
            let (_, rt) = texts(&p);
            let rix = kpack::Index::build(&rt);
            let mut hit = 0;
            for c in &p.exam {
                let asked = kpack::exam_question(c);
                let r = kpack::best_recipe(&p.recipes, &rix, kpack::core_question(&asked), &c.lang);
                if r.is_some() {
                    hit += 1;
                }
                println!("{:<10} {:<6} {:<24} {}", c.kind, if c.split == kpack::Split::Dev { "dev" } else { "final" }, r.map(|x| x.0.id.as_str()).unwrap_or("-"), c.q.chars().take(70).collect::<String>());
            }
            println!("{} of {} exam questions get a recipe", hit, p.exam.len());
        }
        Some("grade") => {
            let out = std::io::stdout();
            let mut out = out.lock();
            for line in std::io::stdin().lock().lines() {
                let line = line.unwrap();
                let j = aios_engine::json::parse(&line).expect("json");
                let c = kpack::parse_case(&aios_engine::json::dump(j.get("case"))).expect("case");
                let ok = kpack::grade(&c, j.get("answer").s().unwrap_or(""));
                writeln!(out, "{}", if ok { 1 } else { 0 }).unwrap();
            }
        }
        _ => {
            eprintln!("usage: kpack check|search|recipes DIR [QUESTION] | kpack grade");
            std::process::exit(2);
        }
    }
}
