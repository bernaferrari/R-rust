#!/usr/bin/env python3
"""Compare reviewed vendored package probes with fresh GNU R installations."""

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unicodedata

from validate_r_oracle import DEFAULT_MANIFEST, load_manifest, manifest_digest

ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / 'tests/real-packages'
# Trust applies to the archive digests *and* the executable R snippets.
REVIEWED_MANIFEST = '9bf859ea7d9c7e2a345376b239761d2047816c91a0f056c340719442083a093f'


# Only these two reviewed archives can exercise the corresponding registered
# Rust providers. GNU compiles the original package sources for comparison.
PROVIDERS = {'KernSmooth': 'registered-fortran', 'nnet': 'registered-c'}


def isolated_environment(root):
    return dict(PATH=os.defpath, HOME=str(root), TMPDIR=str(root), TZ='UTC', TERM='dumb',
                R_LIBS_USER='', R_LIBS_SITE='', R_ENVIRON_USER=os.devnull, R_PROFILE_USER=os.devnull,
                RPORT_RUNTIME_PACKAGE_POLICY='native', LC_ALL='C')


def validate_members(package, name):
    seen = set()
    spellings = {}
    for member in package:
        parts = PurePosixPath(member.name).parts
        if (not parts or parts[0] != name or '..' in parts or '\\' in member.name
                or not (member.isfile() or member.isdir())):
            raise ValueError(f'{name}: unsafe archive member {member.name}')
        normalized = tuple(unicodedata.normalize('NFC', part).casefold() for part in parts)
        if normalized in seen:
            raise ValueError(f'{name}: duplicate archive member {member.name}')
        seen.add(normalized)
        for i in range(1, len(parts) + 1):
            if spellings.setdefault(normalized[:i], parts[:i]) != parts[:i]:
                raise ValueError(f'{name}: conflicting archive paths at {member.name}')
        if len(parts) > 1 and ((normalized[1] == 'src' and name not in PROVIDERS)
                               or normalized[1] in {'configure', 'configure.win', 'cleanup', 'cleanup.win'}):
            raise ValueError(f'{name}: unexpected native code or install hooks')


def stage(row, source):
    name = row['name']
    archive = CORPUS / row['tarball']
    if archive != CORPUS / 'vendor' / f"{name}_{row['version']}.tar.gz":
        raise ValueError(f'{name}: unexpected archive path')
    # Stage one verified copy for extraction and GNU installation. A later
    # change to the checkout cannot swap the archive between these steps.
    if archive.is_symlink():
        raise ValueError(f'{name}: unexpected archive symlink')
    payload = archive.read_bytes()
    if hashlib.sha256(payload).hexdigest() != row['sha256']:
        raise ValueError(f'{name}: archive failed SHA-256 verification')
    archive = source.parent / archive.name
    with archive.open('xb') as output:
        output.write(payload)
    with tarfile.open(archive, 'r:gz') as package:
        validate_members(package, name)
        package.extractall(source, filter='data')

    # The source loader does not run R CMD INSTALL. Model the installed
    # location of inst/ data without rewriting any package R code.
    root = source / name
    # Source po/ catalogs and installed inst/po/ translations may share
    # directories. Merge only directories and create every file exclusively.
    resources = root / 'inst'
    for item in sorted(resources.rglob('*')):
        relative = item.relative_to(resources)
        if relative.parts[0].casefold() == 'inst':
            raise ValueError(f'{name}: recursive inst path')
        target = root / relative
        if item.is_dir():
            target.mkdir(exist_ok=True)
        else:
            with item.open('rb') as src, target.open('xb') as dest:
                shutil.copyfileobj(src, dest)
    return archive


def program(row, library, engine, aliases):
    name = row['name']
    lines = [
        f'.libPaths({json.dumps(str(library), ensure_ascii=False)})',
        'options(crayon.enabled=FALSE)',
        f'page <- utils::help("{row["help_topic"]}", package="{name}")',
    ]
    if engine == 'unstaged':
        return '\n'.join(lines + ['cat(length(page),"\\n",sep="")']) + '\n'
    lines.extend([
        'stopifnot(length(page) == 1L, inherits(page, "help_files_with_topic"))',
        f'for (alias in c({", ".join(map(json.dumps, aliases))})) {{',
        f'    entry <- utils::help(alias, package="{name}")',
        '    stopifnot(length(entry) == 1L, inherits(entry,"help_files_with_topic"),',
        '              identical(attr(entry,"topic"),alias))',
        '    cat(alias, basename(entry), sep="\\t", fill=TRUE)',
        '}',
    ])
    if engine == 'gnu':
        lines.extend([
            'rd <- utils:::.getHelpFile(page)',
            'title <- Filter(function(x) identical(attr(x,"Rd_tag"),"\\\\title"), rd)[[1L]]',
            'title <- trimws(paste(as.character(title), collapse=""))',
        ])
    else:
        # The reviewed pages use plain titles either inline or on the next line.
        lines.extend([
            'rd <- file.path(dirname(dirname(page)), "man", paste0(basename(page), ".Rd"))',
            'text <- readLines(rd, warn=FALSE)',
            'i <- which(startsWith(text, "\\\\title{"))',
            'stopifnot(length(i) == 1L)',
            'title <- if (nchar(text[i]) == 7L) text[i+1L] else substring(text[i],8L,nchar(text[i])-1L)',
        ])
    lines.extend([
        'stopifnot(length(title) == 1L, nzchar(title))',
        'cat("title=", title, "\\n", sep="")',
        f'suppressPackageStartupMessages(library({name}))',
        f'cat("load={name} ", as.character(packageVersion("{name}")), "\\n", sep="")',
        row.get('setup', ''),
    ])
    for i, expr in enumerate(row['probes'], 1):
        lines.append(f'cat("{i}=", {{{expr}}}, "\\n", sep="")')
    return '\n'.join(lines) + '\n'


def compare(row, root, gnu, native):
    name = row['name']
    result = {key: row[key] for key in ('name', 'version', 'sha256', 'tarball')}
    result['mode'] = PROVIDERS.get(name, 'pure-r')
    if row['needs_compilation'] != (name in PROVIDERS):
        return dict(result, status='unsupported-native-code')
    source, installed = root / 'source', root / 'installed'
    installed.mkdir()
    archive = stage(row, source)
    env = isolated_environment(root)
    build_env = dict(env, R_LIBS=str(installed))
    if name == 'KernSmooth' and (compiler := shutil.which('gfortran')):
        build_env['PATH'] += os.pathsep + str(Path(compiler).parent)
    install = subprocess.run(
        [gnu.with_name('R'), 'CMD', 'INSTALL', '--no-html', '--no-byte-compile', '-l', installed, archive],
        cwd=root, env=build_env, capture_output=True, timeout=120)
    if install.returncode:
        return dict(result, status='oracle-install-failed', error=install.stderr.decode(errors='replace'))

    def run(engine, command, library, cwd, aliases=()):
        script = root / f'{engine}.R'
        script.write_text(program(row, library, engine, aliases), encoding='utf-8')
        p = subprocess.run([*command, script], cwd=cwd, env=dict(env, R_LIBS=str(library)),
                           capture_output=True, timeout=60)
        result[engine] = dict(exit=p.returncode, stdout=p.stdout.decode(), stderr=p.stderr.decode())
        return p

    package = source / name
    raw = run('unstaged', [native], source, package)
    if raw.returncode or raw.stderr or raw.stdout not in {b'0\n', b'1\n'}:
        return dict(result, status='regression')
    result['unstaged_help'] = 'missing-runtime-behavior' if raw.stdout == b'0\n' else 'pass'

    subprocess.run([gnu, '--vanilla', ROOT / 'scripts/stage_source_help.R', package],
                   cwd=root, env=env, check=True, timeout=30)
    staged = sorted((package / 'help/AnIndex').read_bytes().splitlines())
    reference = sorted((installed / name / 'help/AnIndex').read_bytes().splitlines())
    if not staged or staged != reference:
        return dict(result, status='index-mismatch')
    aliases = [line.split(b'\t')[0].decode() for line in staged]
    result['alias_count'] = len(aliases)
    oracle = run('gnu', [gnu, '--vanilla'], installed, root, aliases)
    expected = oracle.stdout.splitlines()
    prefix = len(aliases) + 2  # aliases, title, load version
    if (oracle.returncode or oracle.stderr or expected[:len(aliases)] != staged
            or len(expected) != prefix + len(row['probes'])):
        return dict(result, status='oracle-probe-failed')
    actual = run('native', [native], source, package, aliases)
    if actual.returncode or actual.stderr or actual.stdout != oracle.stdout:
        return dict(result, status='regression')
    return dict(result, status='pass')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--gnu', type=Path, default=shutil.which('Rscript'), help='pinned GNU Rscript')
    parser.add_argument('--native', type=Path, help='existing conformance runner, otherwise build one')
    parser.add_argument('--strict', action='store_true', help='fail on known differences too')
    args = parser.parse_args()
    if args.gnu is None:
        parser.error('supply --gnu or put the pinned Rscript on PATH')
    manifest = (CORPUS / 'manifest.toml').read_bytes()
    if hashlib.sha256(manifest).hexdigest() != REVIEWED_MANIFEST:
        parser.error('review package archives and executable probes before updating REVIEWED_MANIFEST')
    rows = tomllib.loads(manifest.decode())['package']
    oracle = load_manifest(DEFAULT_MANIFEST)
    with tempfile.TemporaryDirectory(prefix='real-packages-') as temp:
        directory = Path(temp)
        subprocess.run(
            [sys.executable, ROOT / 'scripts/validate_r_oracle.py', '--runtime', args.gnu.resolve()],
            env=isolated_environment(directory), cwd=directory, stdout=subprocess.DEVNULL,
            timeout=30, check=True)
        if args.native is None:
            from everyday_analysis_sessions import build_native_runner, configure_environment
            args.native = Path(build_native_runner(directory, configure_environment())[0])
        with args.native.open('rb') as runner:
            runner_sha256 = hashlib.file_digest(runner, 'sha256').hexdigest()
        results = []
        for row in rows:
            root = directory / row['name']
            root.mkdir()
            results.append(compare(row, root, args.gnu.resolve(), args.native.resolve()))
    print(json.dumps({
        'oracle_commit': oracle['source']['commit'],
        'oracle_manifest_sha256': manifest_digest(DEFAULT_MANIFEST),
        'corpus_manifest_sha256': REVIEWED_MANIFEST,
        'native_sha256': runner_sha256,
        'packages': results,
        'counts': Counter(r['status'] for r in results),
        'by_mode': {mode: Counter(r['status'] for r in results if r['mode'] == mode)
                    for mode in ('pure-r', *PROVIDERS.values())},
        'unstaged_help': Counter(r.get('unstaged_help', 'unavailable') for r in results),
    }, indent=2))
    allowed = {'pass'} if args.strict else {'pass', 'missing-runtime-behavior'}
    return int(any(r['status'] != 'pass' or r.get('unstaged_help') not in allowed for r in results))


if __name__ == '__main__':
    raise SystemExit(main())
