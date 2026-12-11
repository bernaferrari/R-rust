// M3 smoke test (docs/web-architecture.md): instantiate the wasm-bindgen
// package, open one session, and assert the oracle string. Run via
// scripts/wasm_m3_smoke.sh, which builds crates/r-wasm with wasm-pack first.
// The Node package initializes synchronously when required.
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
const require = createRequire(import.meta.url);
const { WasmRSession } = require(process.argv[2] ? resolve(process.argv[2], 'r_wasm.js') : './pkg/r_wasm.js');

const s = new WasmRSession();

const out = s.eval("1+1");
if (out !== "[1] 2\n") throw new Error(`M3 oracle mismatch: ${JSON.stringify(out)}`);

if (!s.is_input_complete("1 + 1")) throw new Error("complete input reported incomplete");
if (s.is_input_complete("f <- function(x) {")) {
    throw new Error("incomplete input reported complete");
}

const names = s.global_binding_names();
s.eval("m3_smoke_var <- 42");
if (!s.global_binding_names().includes("m3_smoke_var")) {
    throw new Error("global_binding_names did not observe a new binding");
}
if (s.global_binding_names().includes("..rport_handles..")) {
    throw new Error("engine-internal handle environment leaked into bindings");
}
if (s.eval("e <- new.env(parent=emptyenv()); e$alpha <- 1; e$attr_two <- 2; e$beta <- 3; identical(ls(envir=e, pattern='^a'), c('alpha', 'attr_two'))") !== "[1] TRUE\n") {
    throw new Error("ls(pattern=) did not filter bindings");
}

s.close();

console.log("M3 oracle ok:", out);

const runtime = new WasmRSession();
if (runtime.eval_string("paste(c('a','b'), collapse='|')") !== 'a|b') throw new Error('typed string bridge');
let rejected = false;
try { runtime.eval_checked("stop('expected failure')"); } catch (_) { rejected = true; }
if (!rejected) throw new Error('errors must reject checked evaluation');
// A non-half-integer shape exercises the lgamma branch in stirlerr.
const density = runtime.eval_string('sprintf("%.12f", dgamma(2.5, 3.25))');
if (density !== '0.253055161496') throw new Error('GNU gamma density mismatch: ' + density);
for (const code of ["as.list(numeric(600000))", "as.vector(1:600000, 'expression')"]) {
    let message = '';
    try { runtime.eval_checked(code); } catch (error) { message = error.message; }
    if (!message.includes('arena node limit exceeded')) throw new Error(code + ': ' + message);
    if (runtime.eval_checked('1+1') !== '[1] 2\n') throw new Error('session did not recover after ' + code);
}
runtime.eval_checked("stopifnot(identical(mapply(function(x)x,1:3),1:3)); a <- matrix(c(1,2,3,4),2); stopifnot(isTRUE(all.equal(solve(a,c(5,6)),c(-1,2))))");
for (const kind of ['numeric', 'complex']) {
    if (runtime.eval(`rcond(matrix(${kind}(), 0, 0))`) !== '[1] Inf\n') throw new Error(`public empty ${kind} rcond`);
    const routine = kind === 'numeric' ? 'La_dgecon' : 'La_zgecon';
    const factorization = kind === 'numeric' ? 'dgetrf' : 'zgetrf';
    let message = '';
    try { runtime.eval_checked(`.Internal(${routine}(matrix(${kind}(), 0, 0), 'O'))`); }
    catch (error) { message = error.message; }
    if (!message.includes(`error code -4 from Lapack routine '${factorization}()'`)) throw new Error(`internal empty ${kind} rcond: ${message}`);
}
// 320x240: GNU-faithful margins validation rejects smaller canvases exactly as
// desktop R errors "figure margins too large" on tiny devices.
const png = runtime.render_png("plot(x=1:3,y=3:1,col='red')", 320, 240);
if (png[0] !== 137 || png[1] !== 80 || png.length < 100) throw new Error('render bridge');
runtime.eval_checked("x<-seq(0,1,length.out=15); y<-sin(5*x)+x^2; f<-loess(y~x); stopifnot(abs(f$fitted[1]+.02619684)<1e-8)");
const smooth = runtime.render_png("plot(x,y,main='LOESS μ'); lines(x,predict(f),col='red',lwd=2)",320,240);
if (smooth.length < 1000) throw new Error('LOESS layered render bridge');
const isolated = new WasmRSession();
if (isolated.global_binding_names().includes('a')) throw new Error('session isolation');
for (const instance of [runtime, isolated]) { instance.close(); instance.free(); }
s.free();
console.log('Rust WASM owned values, errors, numeric contracts, graphics and isolation passed');
