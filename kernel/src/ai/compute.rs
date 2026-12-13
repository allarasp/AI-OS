//! The computation engine (ROADMAP phase E, "tools over memorisation"):
//! math.js (third_party/mathjs, Apache-2.0) in a QuickJS runtime with no
//! natives, loaded once on first use and kept. The calculate tool tries
//! the native calculator first (instant) and this for everything else:
//! units, derivatives, simplification, matrices, complex and big numbers.
use alloc::format;
use alloc::string::{String, ToString};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

pub const MATHJS: &str = include_str!("../../../third_party/mathjs/math.js");
const MEM: usize = 96 << 20;
const BUDGET_MS: u64 = 3000;

/// The engine, used by one caller at a time (`BUSY`); interrupts stay on
/// while it computes (an IrqLock would turn them off for its whole run).
struct Cell(UnsafeCell<Option<crate::js::Js>>);
unsafe impl Sync for Cell {}
static ENGINE: Cell = Cell(UnsafeCell::new(None));
static BUSY: AtomicBool = AtomicBool::new(false);

/// Evaluate a math.js expression: Ok(result text) or Err(message).
pub fn evaluate(expr: &str) -> Result<String, String> {
    if BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        return Err("the computation engine is busy".into());
    }
    let r = (|| {
        let slot = unsafe { &mut *ENGINE.0.get() };
        if slot.is_none() {
            let t0 = crate::time::uptime_ms();
            let mut js = crate::js::Js::new(MEM);
            js.eval(MATHJS, "math.js", 20_000).map_err(|e| format!("math.js did not load: {}", e.lines().next().unwrap_or("")))?;
            crate::info!("compute: math.js {} loaded in {} ms", js.eval("math.version", "v.js", 100).unwrap_or_default(), crate::time::uptime_ms() - t0);
            *slot = Some(js);
        }
        let js = slot.as_mut().unwrap();
        let src = format!("String(math.format(math.evaluate({}), {{precision: 14}}))", aios_engine::skill::quote(expr));
        let out = js.eval(&src, "calc.js", BUDGET_MS).map_err(|e| e.lines().next().unwrap_or("").trim_start_matches("Error: ").to_string());
        // a runaway or huge computation must not leave a broken engine
        if out.is_err() {
            js.gc();
        }
        out
    })();
    BUSY.store(false, Ordering::Release);
    r
}
