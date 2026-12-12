"""Extract GNU R's grammar tables for source locations without an AST evaluator."""

import hashlib
import json
import re
import sys
from pathlib import Path

# Contextual token labels depend on the exact rule numbers in this revision.
data = Path(sys.argv[1]).read_bytes()
if hashlib.sha256(data).hexdigest() != "1f327d8ac9960b7855beab6405ff3fe088fcd450111f80a8d1469cb805283eb5":
    sys.exit("expected GNU R revision 90451 src/main/gram.c")
source = data.decode()
print("""// GNU R, src/main/gram.c, revision 90451. Regenerate with
// python3 scripts/generate_parse_tables.py r-source/src/main/gram.c | rustfmt --edition 2024
// The R Core Team. Distributed under the GNU General Public License.
""")
for name in ("translate", "pact", "defact", "pgoto", "defgoto", "table", "check", "r1", "r2"):
    table = re.search(r" yy" + name + r"\[\] =\s*\{([^}]+)", source).group(1)
    values = [int(value) for value in re.findall("-?[0-9]+", table)]
    print(f"pub(super) const {name.upper()}: &[i16] = &{values};")
names = re.findall(r"^  YYSYMBOL_\S+\s+= (\d+),?\s+/\* (.+?)\s+\*/", source, re.M)
assert len(names) == 88 and names[79] == ("79", "expr")
print("pub(super) const NAMES: &[&str] = &" + json.dumps([s for _, s in names]) + ";")
