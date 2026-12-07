/* Small exported helpers for the Rust side (kernel/src/js/mod.rs): the
 * quickjs.h inline functions Rust cannot call. */
#include "aios_libc.h"
#include "quickjs/quickjs.h"

const char *aios_js_version(void) { return JS_GetVersion(); }
