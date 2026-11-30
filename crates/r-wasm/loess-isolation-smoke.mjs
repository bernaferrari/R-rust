// Exercise actual Wasm sessions with independent fixtures exactly as native
// embedding. The gnu-loess-surface.rds fixture is a native RBG1 blob holding
// an rport loess model plus the GNU oracle's expected predictions. Accept either a bindgen web or nodejs package directory.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
const directory=path.resolve(process.argv[2] ?? 'crates/r-wasm/pkg');
const runtime=await import(pathToFileURL(path.join(directory,'r_wasm.js')).href);
if (runtime.initSync) runtime.initSync({module:fs.readFileSync(path.join(directory,'r_wasm_bg.wasm'))});
const fixture=fs.readFileSync(new URL('../r-runtime/tests/fixtures/loess-isolation.R',import.meta.url),'utf8');
const gnu=fs.readFileSync(new URL('../r-runtime/tests/fixtures/gnu-loess-surface.rds',import.meta.url));
let checks=0;
function check(session,code) { assert.equal(session.eval_checked(code).trim(),'[1] TRUE',code);checks++; }
function dispose(session) {session.close();session.free();}
const original=new runtime.WasmRSession();
let bytes;
try {
    check(original,fixture);
    original.eval_checked("x<-seq(0,1,length.out=30);y<-sin(5*x);f<-loess(y~x);q<-c(.15,.45,.75);expected<-predict(f,q);saveRDS(list(model=f,q=q,expected=expected),'model.rds',compress=FALSE)");
    bytes=original.export_file('model.rds');
} finally {dispose(original);}
const restored=new runtime.WasmRSession();
try {
    restored.import_file('model.rds',bytes);
    check(restored,"saved<-readRDS('model.rds');identical(saved$expected,predict(saved$model,saved$q))");
} finally {dispose(restored);}
const independent=new runtime.WasmRSession();
try {
    independent.import_file('gnu.rds',gnu);
    check(independent,"saved<-readRDS('gnu.rds');max(abs(saved$expected-predict(saved$model,saved$q)))<1e-9");
    // rport's loess stores its prediction state in `.x`/`.y` rather than
    // GNU's kd tree, so the corruption probes mutate those components and
    // confirm the predictions actually move; the pristine re-read after
    // each mutation is the deep-copy isolation property under test.
    for(const mutation of ['saved$model[[".y"]][1]<-999','saved$model[[".x"]][1]<-999','saved$model[[".y"]]<-rev(saved$model[[".y"]])']) {
        check(independent,`saved<-readRDS('gnu.rds');${mutation};max(abs(predict(saved$model,saved$q)-saved$expected))>1e-9`);
        check(independent,"saved<-readRDS('gnu.rds');max(abs(saved$expected-predict(saved$model,saved$q)))<1e-9");
    }
} finally {dispose(independent);}
console.log(`LOESS isolation: ${checks} checks passed`);
