from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts.wasm_size_report import embedded_files


class WasmSizeReportTests(unittest.TestCase):
    def test_generated_archives_require_exact_matches_and_count_once(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            data = b'prefix-RPK1-current-package-suffix'
            for variant, content in [('first', b'RPK1-current-package'),
                                     ('duplicate', b'RPK1-current-package'),
                                     ('old', b'RPK1-other-package')]:
                (root / variant).mkdir()
                (root / variant / 'stats.rpk').write_bytes(content)
            with patch('scripts.wasm_size_report.subprocess.check_output', return_value=b''):
                self.assertEqual(embedded_files(data, root, root),
                                 [{'path': 'generated/stats.rpk', 'bytes': 20}])
                self.assertEqual(embedded_files(data, root, root / 'absent'), [])
