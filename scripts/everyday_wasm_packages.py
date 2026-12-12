"""Exercise pinned source packages twice in the production browser module.

This is the Wasm smoke check. The full everyday session runner independently
compares transcripts and rendered figures against the installed GNU packages.
"""

import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile

from everyday_analysis_sessions import ROOT, FIXTURES, SOURCE_PACKAGE_WORKFLOWS, file_digest


def check_packages(module):
    digest = file_digest(module / 'r_wasm_bg.wasm')
    browser = ROOT / 'tests/browser'
    r6 = json.loads(subprocess.check_output(
        ['node', browser / 'everyday-pure-r-package.mjs', module], timeout=300))
    if r6['wasm_sha256'] != digest:
        raise ValueError('R6 ran on a different Wasm module')
    print(json.dumps(r6))

    for workflow in SOURCE_PACKAGE_WORKFLOWS:
        fixture = FIXTURES / workflow
        spec = json.loads((fixture / 'package.json').read_text())
        archive = ROOT / 'tests/real-packages/vendor' / spec['archive']
        if file_digest(archive) != spec['sha256']:
            raise ValueError(f'{workflow}: unexpected package archive')
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            with tarfile.open(archive) as package:
                package.extractall(work / 'library', filter='data')
            for run in ('0', '1'):
                (work / run).mkdir()
            result = json.loads(subprocess.check_output([
                'node', browser / 'everyday-source-package.mjs', module,
                fixture, work / 'library', work], timeout=300))
            outputs = result['outputs']
            if (result['wasm_sha256'] != digest or len(outputs) != 2
                    or not outputs[0] or outputs[0] != outputs[1]):
                raise ValueError(f'{workflow}: inconsistent fresh sessions')
            if 'pdf' in spec:
                for run in ('0', '1'):
                    with (work / run / spec['pdf']).open('rb') as pdf:
                        if pdf.read(5) != b'%PDF-':
                            raise ValueError(f'{workflow}: expected PDF output')
            print(json.dumps(dict(workflow=workflow, wasm_sha256=digest,
                                  archive_sha256=spec['sha256'], runs=len(outputs))))


if __name__ == '__main__':
    check_packages(Path(sys.argv[1]).resolve())
