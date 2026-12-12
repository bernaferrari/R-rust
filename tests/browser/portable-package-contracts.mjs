import { runDefaultByteDiagnostics } from './default-byte-diagnostic-contract.mjs';
import binaryAdmission from './binary-admission.cjs';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = fileURLToPath(new URL('../..', import.meta.url));
assert.ok(process.argv[2], 'Usage: node portable-package-contracts.mjs <production-wasm-package>');
const packageDirectory = resolve(process.argv[2]);
const moduleBytes = readFileSync(resolve(packageDirectory, 'r_wasm_bg.wasm'));
const { WasmRSession, initSync } = await import(
  new URL('r_wasm.js', pathToFileURL(packageDirectory + sep)).href
);
initSync({ module: moduleBytes });
console.log(JSON.stringify({ wasm_sha256: createHash('sha256').update(moduleBytes).digest('hex') }));

const fixtures = resolve(root, 'crates/r-runtime/tests/fixtures');
const contracts = [
  // Check defaults before later contracts intentionally change session options.
  [resolve(fixtures, 'quote-options-contract.R'), resolve(fixtures, 'quote-options-contract.out')],
  [resolve(fixtures, 'anyna-dispatch/contract.R'), resolve(fixtures, 'anyna-dispatch/contract.out')],
  ...[
    '600_smooth',
    '1201_pbeta_bgrat_underflow',
    '1202_posixlt_difftime',
    '1203_posix_character_na',
    '1204_posixlt_replacement_precision',
    '1205_sprintf_coercion_length',
    '1206_current_local_date',
    '1207_factor_drop_missing_level',
    '1208_everyday_csv_summary',
    '1209_everyday_model_persistence',
    '1210_everyday_categorical_analysis',
    '1211_everyday_calendar_analysis',
    '1212_everyday_missing_data_cleaning',
    '1213_everyday_binomial_model',
    '1214_everyday_matrix_analysis',
    '1215_everyday_seasonal_forecast',
    '1216_everyday_seeded_resampling',
    '1217_everyday_compressed_table',
    '1218_everyday_multifile_project',
    '1220_review_statistics',
    '1221_review_language',
  ].map(name => [
    resolve(root, 'tests/conformance/cases', name + '.R'),
    resolve(root, 'tests/conformance/golden', name + '.out'),
  ]),
  ...readdirSync(resolve(root, 'tests/conformance/cases'))
    .filter(name => /^\d+_utf8_(?:substring|string)_.*\.R$/.test(name))
    .sort()
    .map(name => [
      resolve(root, 'tests/conformance/cases', name),
      resolve(root, 'tests/conformance/golden', name.replace(/\.R$/, '.out')),
    ]),
  ...[
    '260_length_replacement',
    '492_rep_int_len_helpers',
    '288_with_calling_handlers',
    '388_no_print_summary_method_aliases',
    '1094_cat_complex_fft',
    '544_complex_constructor_format_str_parity',
    '551_round_signif_complex_parity',
  ].map(name => [
    resolve(root, 'tests/conformance/cases', name + '.R'),
    ['260_length_replacement', '492_rep_int_len_helpers', '288_with_calling_handlers',
      '388_no_print_summary_method_aliases'].includes(name)
      ? resolve(root, 'tests/conformance/golden', name + '.out')
      : resolve(fixtures, 'complex-original-' + name + '.out'),
  ]),
  ...[
    'encoding-tag-contract',
    'file-path-encoding-contract',
    'iconv-raw-contract',
    'iconv-nul-diagnostic-contract',
    'invalid-utf8-print-contract',
    'complex-print-public-contract',
    'stats-namespace-public-contract',
    'tools-portable-package-contract',
    'get-lazy-mode-public-contract',
    'correlation-public-contract',
    'palette-public-contract',
    'tempfile-public-contract',
    'bincode-public-contract',
    'print-gap-public-contract',
    'arima0-public-contract',
    'utils-console-public-contract',
    'mapply-public-contract',
    'sample-condition-contract',
    'simple-condition-ownership-contract',
    'rep-len-admission-contract',
    'calling-error-handler-public-contract',
    'calling-warning-handler-public-contract',
    's3-methods-public-contract',
    'namespace-s3-startup-contract',
    'base-print-methods-public-contract',
    'compiled-dots-public-contract',
    'vector-print-limits-public-contract',
    'print-digits-public-contract',
    'prmatrix-public-contract',
    'condition-handler-stack-public-contract',
    'attribute-print-public-contract',
    'internal-dput-contract',
    's4-next-method-public-contract',
    's4-cache-new-contract',
    'unicode-print-width-contract',
    'gnu-compiled-source-edit-contract',
    'try-condition-caller-context-contract',
    'try-condition-call-public-contract',
    'unserialize-connection-contract',
    'text-publication-contract',
    'regex-unicode-public-contract',
    'perl-character-class-contract',
    'perl-class-family-contract',
    'grep-owned-index-contract',
    'perl-empty-pattern-contract',
    'gregexpr-capture-attribution-contract',
    'regex-replacement-case-contract',
    'regex-replacement-missing-contract',
    'regex-compile-error-recovery-contract',
    'regex-empty-fixed-contract',
    'public-case-conversion-contract',
    'raw-to-char-contract',
    'declared-latin1-contract',
    'byte-diagnostic-contract',
    'nul-error-lifetime-contract',
    'try-byte-diagnostic-contract',
    'try-construction-contract',
    'path-error-ownership-contract',
  ].map(name => [resolve(fixtures, name + '.R'), resolve(fixtures, name + '.out')]),
];

const temporaryNames = new Set();
const failures = [];
for (let generation = 0; generation < 2; generation++) {
  const session = new WasmRSession();
  let passed = 0;
  const check = (name, action) => {
    try {
      action();
      return true;
    } catch (error) {
      failures.push(new Error(`generation=${generation}, ${name}`, { cause: error }));
      return false;
    }
  };
  try {
    for (const [source, expected] of contracts) {
      const started = performance.now();
      const matched = check(source, () => {
        assert.equal(session.eval_checked(readFileSync(source, 'utf8')),
          readFileSync(expected, 'utf8'));
      });
      const recovered = check(`recovery after ${source}`, () => {
        assert.equal(session.eval_checked('1 + 1'), '[1] 2\n');
      });
      if (matched && recovered) passed++;
      console.log(JSON.stringify({ phase: 'public-contract', generation, source,
        elapsed_ms: performance.now() - started, status: matched && recovered ? 'pass' : 'fail' }));
    }
    check('extended UTF-32 conversion matches the browser byte contract', () => {
      const source = resolve(root, 'crates/r-base/tests/fixtures/iconv-utf32.R');
      assert.equal(session.eval_checked(readFileSync(source, 'utf8')), '');
      assert.equal(session.eval_checked('1 + 1'), '[1] 2\n');
    });
    check('recursion unwinds through R handlers and the session remains usable', () => {
      assert.equal(session.eval_checked(`
        recurse <- function() recurse()
        tryCatch(recurse(), error = function(e) cat(conditionMessage(e)))
      `), 'node stack overflow');
      assert.equal(session.eval_checked('1 + 1'), '[1] 2\n');
      session.eval_checked(`
        setClass("RecursiveShow", slots = c(value = "numeric"))
        setMethod("show", "RecursiveShow", function(object) print(object))
        obj <- new("RecursiveShow", value = 1)
      `);
      const recursiveShow = 'tryCatch(show(obj), error = function(e) cat(conditionMessage(e)))';
      assert.match(session.eval_checked(recursiveShow), /node stack overflow/);
      session.eval_checked('oldLimits <- options(expressions = 40)');
      try {
        assert.match(session.eval_checked(recursiveShow), /evaluation nested too deeply/);
      } finally {
        session.eval_checked('options(oldLimits)');
      }
      assert.equal(session.eval_checked('1 + 1'), '[1] 2\n');
    });
    check('GNU XZ workspace, denial and retry', () => {
      const input = readFileSync(resolve(root, 'crates/r-base/tests/fixtures/gnu-large-window.rda'));
      const damaged = Buffer.from(input);
      damaged[20] ^= 1;
      session.import_file('damaged.rda', damaged);
      session.import_file('original.rda', input);
      session.eval_checked('xz_target <- new.env(); xz_target$answer <- 42L');
      assert.throws(() => session.eval_checked('load("damaged.rda", envir=xz_target)'));
      assert.equal(session.eval_checked('xz_target$answer'), '[1] 42\n');
      assert.deepEqual(Buffer.from(session.export_file('damaged.rda')), damaged);
      session.eval_checked(`
        load("original.rda", envir=xz_target)
        stopifnot(identical(xz_target$answer, c(1L, 2L, NA_integer_)))
        save(list="answer", envir=xz_target, file="copy.rda", compress="xz")
        load("copy.rda", envir=xz_target)
        stopifnot(identical(xz_target$answer, c(1L, 2L, NA_integer_)))
        rm(xz_target)
      `);
      assert.deepEqual(Buffer.from(session.export_file('original.rda')), input);
      assert.deepEqual(Buffer.from(session.export_file('copy.rda')).subarray(0, 6), input.subarray(0, 6));
      session.eval_checked('unlink(c("damaged.rda","original.rda","copy.rda"))');
    });
    check('default byte diagnostics', () => {
      const defaultChecks = runDefaultByteDiagnostics(session, generation);
      console.log(JSON.stringify({ generation, default_byte_diagnostic_checks: defaultChecks }));
    });
    check('interactive error transcript and recovery', () => {
      // Rscript --vanilla with stdout and stderr merged in emission order.
      const result = session.eval_interactive(`
        oldTraceOptions <- options(catch.script.errors=TRUE, showErrorCalls=TRUE, warning.length=1000L)
        traceOuter <- function() traceInner()
        traceInner <- function() utils::charClass(65L, "bad")
        cat("before\\n")
        traceOuter()
        withCallingHandlers(absentTraceFunction(), foo=identity)
        cat("after\\n")
        options(oldTraceOptions)
      `, 480, 480);
      try {
        assert.equal(result.has_error(), false);
        assert.equal(result.output(), [
          "before",
          "Error in utils::charClass(65L, \"bad\") : character class \"bad\" is invalid",
          "Calls: traceOuter -> traceInner -> <Anonymous>",
          "Error in absentTraceFunction() : ",
          "  could not find function \"absentTraceFunction\"",
          "Calls: withCallingHandlers",
          "after",
          "",
        ].join('\n'));
      } finally {
        result.free();
      }
      assert.equal(session.eval_checked('1L + 1L'), '[1] 2\n');
    });
    check('browser file import', () => {
      const importChecks = binaryAdmission.checkImportBoundaries(session);
      console.log(JSON.stringify({ generation, browser_file_import_checks: importChecks }));
    });
    check('temporary paths across fresh sessions', () => {
      const name = session.eval_checked("tempfile(pattern='rport',fileext='.tmp')");
      assert.equal(temporaryNames.has(name), false, 'Uncreated names must remain distinct across fresh sessions');
      temporaryNames.add(name);
    });
    console.log(JSON.stringify({ generation, contracts_passed: passed, contracts_executed: contracts.length }));
  } finally {
    session.close();
    session.free();
  }
}
if (failures.length > 0) {
  throw new AggregateError(failures, `${failures.length} portable package checks failed`);
}
