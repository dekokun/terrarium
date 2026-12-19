"""Print an exact source-only publication manifest; do not upload anything."""
import json
from pathlib import Path
from release import audit_tree

if __name__ == '__main__':
    root = Path(__file__).resolve().parents[1]
    allowed = json.loads((root / 'PUBLIC_FILES.json').read_text())
    print(json.dumps(audit_tree(root, allowed), indent=2))
