//! JavaScript: the QuickJS-ng engine (ES2023, kernel/js/quickjs, MIT
//! licence) compiled into the kernel by build.rs, and a small safe
//! wrapper. A `Js` is one runtime + context (one page); native functions
//! are Rust closures registered under a global name.

pub mod libc;
pub mod dom;
pub mod page;
pub mod modules;

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ffi::{c_char, c_int, c_void};

#[repr(C)]
pub struct JSRuntime {
    _p: [u8; 0],
}
#[repr(C)]
pub struct JSContext {
    _p: [u8; 0],
}
#[repr(C)]
pub struct JSModuleDef {
    _p: [u8; 0],
}

/// A JavaScript value (64-bit layout without NaN boxing).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct JSValue {
    pub u: u64,
    pub tag: i64,
}

pub const TAG_OBJECT: i64 = -1;
pub const TAG_STRING: i64 = -7;
pub const TAG_INT: i64 = 0;
pub const TAG_BOOL: i64 = 1;
pub const TAG_NULL: i64 = 2;
pub const TAG_UNDEFINED: i64 = 3;
pub const TAG_EXCEPTION: i64 = 6;
pub const TAG_FLOAT64: i64 = 8;

pub const UNDEFINED: JSValue = JSValue { u: 0, tag: TAG_UNDEFINED };
pub const NULL: JSValue = JSValue { u: 0, tag: TAG_NULL };
pub const EXCEPTION: JSValue = JSValue { u: 0, tag: TAG_EXCEPTION };

impl JSValue {
    pub fn int(v: i32) -> JSValue {
        JSValue { u: v as u32 as u64, tag: TAG_INT }
    }
    pub fn num(v: f64) -> JSValue {
        if v == (v as i32) as f64 && !(v == 0.0 && v.is_sign_negative()) {
            return JSValue::int(v as i32);
        }
        JSValue { u: v.to_bits(), tag: TAG_FLOAT64 }
    }
    pub fn bool(v: bool) -> JSValue {
        JSValue { u: v as u64, tag: TAG_BOOL }
    }
    pub fn is_exception(&self) -> bool {
        self.tag == TAG_EXCEPTION
    }
    pub fn is_undefined(&self) -> bool {
        self.tag == TAG_UNDEFINED
    }
    pub fn is_null(&self) -> bool {
        self.tag == TAG_NULL
    }
    pub fn is_object(&self) -> bool {
        self.tag == TAG_OBJECT
    }
    pub fn is_string(&self) -> bool {
        self.tag == TAG_STRING || self.tag == -6
    }
    /// The number, when this is an int or float.
    pub fn as_num(&self) -> Option<f64> {
        match self.tag {
            TAG_INT => Some(self.u as u32 as i32 as f64),
            TAG_FLOAT64 => Some(f64::from_bits(self.u)),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        (self.tag == TAG_BOOL).then_some(self.u != 0)
    }
}

pub type CFunctionMagic = unsafe extern "C" fn(*mut JSContext, JSValue, c_int, *const JSValue, c_int) -> JSValue;
pub type InterruptHandler = unsafe extern "C" fn(*mut JSRuntime, *mut c_void) -> c_int;

pub const EVAL_GLOBAL: c_int = 0;
pub const EVAL_STRICT: c_int = 1 << 3;
pub const EVAL_MODULE: c_int = 1 << 0;
pub const EVAL_COMPILE_ONLY: c_int = 1 << 5;

pub type NormalizeFn = unsafe extern "C" fn(*mut JSContext, *const c_char, *const c_char, *mut c_void) -> *mut c_char;
pub type LoaderFn = unsafe extern "C" fn(*mut JSContext, *const c_char, *mut c_void) -> *mut JSModuleDef;
pub type DynImportFn = unsafe extern "C" fn(*mut JSContext, *const c_char, *const c_char, JSValue, JSValue, *mut c_void);
const CFUNC_GENERIC_MAGIC: c_int = 1;
pub const PROP_C_W_E: c_int = 1 | 2 | 4;

unsafe extern "C" {
    pub fn JS_NewRuntime() -> *mut JSRuntime;
    pub fn JS_FreeRuntime(rt: *mut JSRuntime);
    pub fn JS_SetMemoryLimit(rt: *mut JSRuntime, limit: usize);
    pub fn JS_SetMaxStackSize(rt: *mut JSRuntime, size: usize);
    pub fn JS_UpdateStackTop(rt: *mut JSRuntime);
    pub fn JS_SetInterruptHandler(rt: *mut JSRuntime, cb: Option<InterruptHandler>, opaque: *mut c_void);
    pub fn JS_RunGC(rt: *mut JSRuntime);
    pub fn JS_ExecutePendingJob(rt: *mut JSRuntime, pctx: *mut *mut JSContext) -> c_int;
    pub fn JS_IsJobPending(rt: *mut JSRuntime) -> bool;
    pub fn JS_NewContext(rt: *mut JSRuntime) -> *mut JSContext;
    pub fn JS_FreeContext(ctx: *mut JSContext);
    pub fn JS_GetContextOpaque(ctx: *mut JSContext) -> *mut c_void;
    pub fn JS_SetContextOpaque(ctx: *mut JSContext, opaque: *mut c_void);
    pub fn JS_GetRuntime(ctx: *mut JSContext) -> *mut JSRuntime;
    pub fn JS_Eval(ctx: *mut JSContext, input: *const c_char, len: usize, filename: *const c_char, flags: c_int) -> JSValue;
    pub fn JS_GetGlobalObject(ctx: *mut JSContext) -> JSValue;
    pub fn JS_GetException(ctx: *mut JSContext) -> JSValue;
    pub fn JS_Throw(ctx: *mut JSContext, obj: JSValue) -> JSValue;
    pub fn JS_ThrowTypeError(ctx: *mut JSContext, fmt: *const c_char, ...) -> JSValue;
    pub fn JS_FreeValue(ctx: *mut JSContext, v: JSValue);
    pub fn JS_DupValue(ctx: *mut JSContext, v: JSValue) -> JSValue;
    pub fn JS_ToFloat64(ctx: *mut JSContext, out: *mut f64, v: JSValue) -> c_int;
    pub fn JS_ToInt32(ctx: *mut JSContext, out: *mut i32, v: JSValue) -> c_int;
    pub fn JS_ToBool(ctx: *mut JSContext, v: JSValue) -> c_int;
    pub fn JS_ToString(ctx: *mut JSContext, v: JSValue) -> JSValue;
    pub fn JS_ToCStringLen2(ctx: *mut JSContext, plen: *mut usize, v: JSValue, cesu8: bool) -> *const c_char;
    pub fn JS_FreeCString(ctx: *mut JSContext, p: *const c_char);
    pub fn JS_NewStringLen(ctx: *mut JSContext, s: *const c_char, len: usize) -> JSValue;
    pub fn JS_NewObject(ctx: *mut JSContext) -> JSValue;
    pub fn JS_NewArray(ctx: *mut JSContext) -> JSValue;
    pub fn JS_IsFunction(ctx: *mut JSContext, v: JSValue) -> bool;
    pub fn JS_IsArray(v: JSValue) -> bool;
    pub fn JS_IsError(v: JSValue) -> bool;
    pub fn JS_GetPropertyStr(ctx: *mut JSContext, obj: JSValue, name: *const c_char) -> JSValue;
    pub fn JS_SetPropertyStr(ctx: *mut JSContext, obj: JSValue, name: *const c_char, v: JSValue) -> c_int;
    pub fn JS_GetPropertyUint32(ctx: *mut JSContext, obj: JSValue, idx: u32) -> JSValue;
    pub fn JS_SetPropertyUint32(ctx: *mut JSContext, obj: JSValue, idx: u32, v: JSValue) -> c_int;
    pub fn JS_Call(ctx: *mut JSContext, f: JSValue, this: JSValue, argc: c_int, argv: *const JSValue) -> JSValue;
    pub fn JS_NewCFunction2(ctx: *mut JSContext, f: CFunctionMagic, name: *const c_char, length: c_int, cproto: c_int, magic: c_int) -> JSValue;
    fn aios_js_version() -> *const c_char;
    pub fn JS_SetModuleLoaderFunc(rt: *mut JSRuntime, normalize: Option<NormalizeFn>, loader: Option<LoaderFn>, opaque: *mut c_void);
    pub fn JS_SetDynamicImportFunc(rt: *mut JSRuntime, f: Option<DynImportFn>, opaque: *mut c_void);
    pub fn JS_LoadModule(ctx: *mut JSContext, basename: *const c_char, filename: *const c_char, attributes: JSValue) -> JSValue;
    pub fn JS_FinishDynamicImport(ctx: *mut JSContext, token: JSValue, promise: JSValue, exception: JSValue) -> c_int;
    pub fn JS_GetImportMeta(ctx: *mut JSContext, m: *mut JSModuleDef) -> JSValue;
    pub fn JS_PromiseState(ctx: *mut JSContext, p: JSValue) -> c_int;
    pub fn JS_PromiseResult(ctx: *mut JSContext, p: JSValue) -> JSValue;
    pub fn js_strdup(ctx: *mut JSContext, s: *const c_char) -> *mut c_char;
}

pub fn version() -> String {
    unsafe { cstr(aios_js_version()) }
}

pub(crate) unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf8_lossy(core::slice::from_raw_parts(p as *const u8, n)).into_owned()
    }
}

pub(crate) fn zstr(s: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(s.len() + 1);
    v.extend_from_slice(s.as_bytes());
    v.push(0);
    v
}

/// A Rust function callable from JavaScript.
pub type Native = Box<dyn Fn(&Ctx, JSValue, &[JSValue]) -> Result<JSValue, String>>;

/// The state behind a context: its native functions and deadline.
struct State {
    natives: Vec<Native>,
    deadline_ms: u64,
    timed_out: bool,
}

/// A borrowed context handle (passed to native functions).
#[derive(Clone, Copy)]
pub struct Ctx(pub *mut JSContext);

impl Ctx {
    pub fn string(&self, s: &str) -> JSValue {
        unsafe { JS_NewStringLen(self.0, s.as_ptr() as *const c_char, s.len()) }
    }

    /// A value's string form (ToString), or "" on error.
    pub fn to_string(&self, v: JSValue) -> String {
        unsafe {
            let mut n = 0usize;
            let p = JS_ToCStringLen2(self.0, &mut n, v, false);
            if p.is_null() {
                let e = JS_GetException(self.0);
                JS_FreeValue(self.0, e);
                return String::new();
            }
            let s = String::from_utf8_lossy(core::slice::from_raw_parts(p as *const u8, n)).into_owned();
            JS_FreeCString(self.0, p);
            s
        }
    }

    pub fn to_f64(&self, v: JSValue) -> f64 {
        if let Some(n) = v.as_num() {
            return n;
        }
        let mut d = f64::NAN;
        unsafe {
            if JS_ToFloat64(self.0, &mut d, v) < 0 {
                let e = JS_GetException(self.0);
                JS_FreeValue(self.0, e);
            }
        }
        d
    }

    pub fn truthy(&self, v: JSValue) -> bool {
        unsafe { JS_ToBool(self.0, v) > 0 }
    }

    pub fn free(&self, v: JSValue) {
        unsafe { JS_FreeValue(self.0, v) }
    }

    pub fn dup(&self, v: JSValue) -> JSValue {
        unsafe { JS_DupValue(self.0, v) }
    }

    pub fn get(&self, obj: JSValue, name: &str) -> JSValue {
        let z = zstr(name);
        unsafe { JS_GetPropertyStr(self.0, obj, z.as_ptr() as *const c_char) }
    }

    /// Set a property (takes ownership of `v`).
    pub fn set(&self, obj: JSValue, name: &str, v: JSValue) {
        let z = zstr(name);
        unsafe {
            JS_SetPropertyStr(self.0, obj, z.as_ptr() as *const c_char, v);
        }
    }

    pub fn get_index(&self, obj: JSValue, i: u32) -> JSValue {
        unsafe { JS_GetPropertyUint32(self.0, obj, i) }
    }

    pub fn set_index(&self, obj: JSValue, i: u32, v: JSValue) {
        unsafe {
            JS_SetPropertyUint32(self.0, obj, i, v);
        }
    }

    pub fn new_object(&self) -> JSValue {
        unsafe { JS_NewObject(self.0) }
    }

    pub fn new_array(&self) -> JSValue {
        unsafe { JS_NewArray(self.0) }
    }

    pub fn is_function(&self, v: JSValue) -> bool {
        unsafe { JS_IsFunction(self.0, v) }
    }

    /// Call `f` with `this` and arguments; Err holds the exception text.
    pub fn call(&self, f: JSValue, this: JSValue, args: &[JSValue]) -> Result<JSValue, String> {
        unsafe {
            JS_UpdateStackTop(JS_GetRuntime(self.0));
            let r = JS_Call(self.0, f, this, args.len() as c_int, args.as_ptr());
            if r.is_exception() {
                return Err(self.take_exception());
            }
            Ok(r)
        }
    }

    /// The pending exception as "message\nstack".
    pub fn take_exception(&self) -> String {
        unsafe {
            let e = JS_GetException(self.0);
            let mut s = self.to_string(e);
            if e.is_object() {
                let st = self.get(e, "stack");
                if !st.is_undefined() {
                    let t = self.to_string(st);
                    if !t.is_empty() {
                        s.push('\n');
                        s.push_str(t.trim_end());
                    }
                }
                self.free(st);
            }
            JS_FreeValue(self.0, e);
            s
        }
    }

    /// Throw a TypeError with `msg` (returns the exception marker).
    pub fn throw(&self, msg: &str) -> JSValue {
        let z = zstr(&msg.replace('%', "%%"));
        unsafe { JS_ThrowTypeError(self.0, z.as_ptr() as *const c_char) }
    }

    pub fn global(&self) -> JSValue {
        unsafe { JS_GetGlobalObject(self.0) }
    }
}

unsafe extern "C" fn dispatch(ctx: *mut JSContext, this: JSValue, argc: c_int, argv: *const JSValue, magic: c_int) -> JSValue {
    let st = unsafe { &*(JS_GetContextOpaque(ctx) as *const State) };
    let args = if argc > 0 && !argv.is_null() { unsafe { core::slice::from_raw_parts(argv, argc as usize) } } else { &[] };
    let c = Ctx(ctx);
    match st.natives.get(magic as usize) {
        Some(f) => match f(&c, this, args) {
            Ok(v) => v,
            Err(e) => c.throw(&e),
        },
        None => c.throw("unknown native function"),
    }
}

unsafe extern "C" fn interrupt(_rt: *mut JSRuntime, opaque: *mut c_void) -> c_int {
    let st = unsafe { &mut *(opaque as *mut State) };
    if st.deadline_ms != 0 && crate::time::uptime_ms() > st.deadline_ms {
        st.timed_out = true;
        return 1;
    }
    0
}

/// One JavaScript runtime and context.
pub struct Js {
    rt: *mut JSRuntime,
    pub ctx: Ctx,
    state: *mut State,
}

/// Stack the engine may use below the point it is entered from.
const STACK: usize = 256 * 1024;

impl Js {
    pub fn new(mem_limit: usize) -> Js {
        unsafe {
            let rt = JS_NewRuntime();
            assert!(!rt.is_null(), "JS_NewRuntime failed");
            JS_SetMemoryLimit(rt, mem_limit);
            JS_SetMaxStackSize(rt, STACK);
            let ctx = JS_NewContext(rt);
            assert!(!ctx.is_null(), "JS_NewContext failed");
            let state = Box::into_raw(Box::new(State { natives: Vec::new(), deadline_ms: 0, timed_out: false }));
            JS_SetContextOpaque(ctx, state as *mut c_void);
            JS_SetInterruptHandler(rt, Some(interrupt), state as *mut c_void);
            Js { rt, ctx: Ctx(ctx), state }
        }
    }

    /// Run `src`; Ok(result as string) or Err(exception with stack).
    /// `budget_ms` stops runaway scripts (0 = no limit).
    pub fn eval(&mut self, src: &str, file: &str, budget_ms: u64) -> Result<String, String> {
        let v = self.eval_value(src, file, budget_ms)?;
        let s = self.ctx.to_string(v);
        self.ctx.free(v);
        Ok(s)
    }

    /// Like `eval` but returns the value (the caller frees it).
    pub fn eval_value(&mut self, src: &str, file: &str, budget_ms: u64) -> Result<JSValue, String> {
        let code = zstr(src);
        let name = zstr(file);
        unsafe {
            (*self.state).deadline_ms = if budget_ms == 0 { 0 } else { crate::time::uptime_ms() + budget_ms };
            (*self.state).timed_out = false;
            JS_UpdateStackTop(self.rt);
            let v = JS_Eval(self.ctx.0, code.as_ptr() as *const c_char, src.len(), name.as_ptr() as *const c_char, EVAL_GLOBAL);
            (*self.state).deadline_ms = 0;
            if v.is_exception() {
                let e = self.ctx.take_exception();
                return Err(if (*self.state).timed_out { alloc::format!("script stopped after {} ms ({})", budget_ms, e) } else { e });
            }
            Ok(v)
        }
    }

    /// Set a deadline for code run through `ctx.call` (0 = none).
    pub fn set_deadline(&mut self, budget_ms: u64) {
        unsafe {
            (*self.state).deadline_ms = if budget_ms == 0 { 0 } else { crate::time::uptime_ms() + budget_ms };
        }
    }

    /// Promise jobs are waiting (a run stopped at its time limit).
    pub fn jobs_pending(&self) -> bool {
        unsafe { JS_IsJobPending(self.rt) }
    }

    /// Run queued promise jobs for at most JOBS_MS; returns how many ran.
    /// Jobs that queue more jobs forever cannot hold the page: the rest
    /// waits for the next turn.
    pub fn run_jobs(&mut self) -> usize {
        const JOBS_MS: u64 = 2000;
        let mut n = 0;
        let end = crate::time::uptime_ms() + JOBS_MS;
        self.set_deadline(JOBS_MS);
        unsafe {
            JS_UpdateStackTop(self.rt);
            loop {
                if n % 64 == 63 && crate::time::uptime_ms() > end {
                    crate::warn!("js: promise jobs still running after {} ms ({} run); the rest waits", JOBS_MS, n);
                    break;
                }
                let mut c: *mut JSContext = core::ptr::null_mut();
                let r = JS_ExecutePendingJob(self.rt, &mut c);
                if r <= 0 {
                    if r < 0 {
                        let e = self.ctx.take_exception();
                        crate::warn!("js: uncaught in promise job: {}", e.lines().next().unwrap_or(""));
                    }
                    break;
                }
                n += 1;
                if n > 100_000 {
                    break;
                }
            }
        }
        n
    }

    /// Define a global function backed by a Rust closure.
    pub fn function(&mut self, name: &str, nargs: i32, f: impl Fn(&Ctx, JSValue, &[JSValue]) -> Result<JSValue, String> + 'static) {
        unsafe {
            let st = &mut *self.state;
            let id = st.natives.len() as c_int;
            st.natives.push(Box::new(f));
            let z = zstr(name);
            let fv = JS_NewCFunction2(self.ctx.0, dispatch, z.as_ptr() as *const c_char, nargs, CFUNC_GENERIC_MAGIC, id);
            let g = self.ctx.global();
            self.ctx.set(g, name, fv);
            self.ctx.free(g);
        }
    }

    /// How deep the engine may recurse (bytes of stack below its entry).
    pub fn set_max_stack(&self, bytes: usize) {
        unsafe { JS_SetMaxStackSize(self.rt, bytes) }
    }

    pub fn runtime(&self) -> *mut JSRuntime {
        self.rt
    }

    /// Mark the start of engine work (stack limit) before raw API calls.
    pub fn enter(&self) {
        unsafe { JS_UpdateStackTop(self.rt) }
    }

    pub fn gc(&mut self) {
        unsafe { JS_RunGC(self.rt) }
    }
}

impl Drop for Js {
    fn drop(&mut self) {
        unsafe {
            JS_FreeContext(self.ctx.0);
            JS_FreeRuntime(self.rt);
            drop(Box::from_raw(self.state));
        }
    }
}

/// Self-test: arithmetic, strings, JSON, regexps, dates, classes,
/// async/await, a native function and the runaway-script stop.
pub fn selftest() -> Result<(), String> {
    let mut js = Js::new(32 << 20);
    js.function("nativeAdd", 2, |c, _this, a| {
        let x = a.first().map(|v| c.to_f64(*v)).unwrap_or(0.0);
        let y = a.get(1).map(|v| c.to_f64(*v)).unwrap_or(0.0);
        Ok(JSValue::num(x + y))
    });
    let cases: &[(&str, &str)] = &[
        ("1 + 2 * 3", "7"),
        ("0.1 + 0.2", "0.30000000000000004"),
        ("Math.sqrt(2).toFixed(5)", "1.41421"),
        ("[3,1,2].sort().join('-')", "1-2-3"),
        ("JSON.stringify(JSON.parse('{\"a\":[1,2.5e3,\"x\"]}'))", "{\"a\":[1,2500,\"x\"]}"),
        ("'Tere õhtust'.toUpperCase()", "TERE ÕHTUST"),
        ("/(\\d+)-(\\d+)/.exec('a 12-34 b').slice(1).join(',')", "12,34"),
        ("new Date(Date.UTC(2026, 11, 7)).toISOString()", "2026-12-07T00:00:00.000Z"),
        ("class A { #x = 2; get x() { return this.#x } }; new A().x * 21", "42"),
        ("[...new Set([1,1,2])].length + (({a, ...r}) => Object.keys(r).length)({a:1,b:2,c:3})", "4"),
        ("nativeAdd(40, 2)", "42"),
        ("(123.456).toLocaleString === undefined ? 'no' : String(1e21)", "1e+21"),
        ("BigInt(2) ** 64n + ''", "18446744073709551616"),
    ];
    for (src, want) in cases {
        let got = js.eval(src, "selftest.js", 2000).map_err(|e| alloc::format!("{} threw {}", src, e))?;
        if got != *want {
            return Err(alloc::format!("{} = {} (want {})", src, got, want));
        }
    }
    js.eval("var out = ''; (async () => { out = await Promise.resolve('done') })()", "selftest.js", 2000)?;
    js.run_jobs();
    if js.eval("out", "selftest.js", 1000)? != "done" {
        return Err("async/await did not resolve".to_string());
    }
    match js.eval("for(;;){}", "loop.js", 100) {
        Err(e) if e.contains("stopped") => {}
        other => return Err(alloc::format!("endless loop was not stopped: {:?}", other)),
    }
    match js.eval("null.x", "err.js", 100) {
        Err(e) if e.contains("TypeError") => {}
        other => return Err(alloc::format!("TypeError expected: {:?}", other)),
    }
    Ok(())
}

unsafe extern "C" fn stack_trampoline(data: *mut c_void) {
    let f = unsafe { &mut *(data as *mut &mut dyn FnMut()) };
    f();
}

/// Run `f` on `stack` instead of the caller's stack (the UI core's
/// stack is too small for the recursion of big frameworks like React).
pub fn on_stack(stack: &mut [u8], f: &mut dyn FnMut()) {
    let mut fref: &mut dyn FnMut() = f;
    let data = &mut fref as *mut &mut dyn FnMut() as *mut c_void;
    let top = ((stack.as_mut_ptr() as usize + stack.len()) & !15) as *mut u8;
    unsafe {
        core::arch::asm!(
            "mov r12, rsp",
            "mov rsp, {top}",
            "sub rsp, 32",
            "call {tramp}",
            "mov rsp, r12",
            top = in(reg) top,
            tramp = sym stack_trampoline,
            in("rcx") data,
            out("r12") _,
            clobber_abi("C"),
        );
    }
}
