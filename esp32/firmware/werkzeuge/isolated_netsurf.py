"""Copy prepared upstream sources so a firmware build cannot modify another checkout's cache."""

import argparse
from pathlib import Path
import shutil
import tempfile


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("source", type=Path)
parser.add_argument("destination", type=Path)
args = parser.parse_args()
marker = args.source / ".fertig"
if not marker.is_file():
    raise SystemExit("Prepare NetSurf sources first: python esp32\\netsurf\\werkzeuge\\quellen_holen.py")
sources = {
    "3.11": args.source,
    "zlib-1.4": args.source.parent / "zlib-1.4",
    "quickjs-0.18.0": args.source.parent / "quickjs-0.18.0",
}


def copy_sources(source, destination):
    destination.mkdir()
    for path in source.iterdir():
        target = path
        if path.is_symlink():
            # Normalize upstream POSIX link targets before Windows file access.
            target = path.parent / path.readlink()
            if not target.exists():
                print(f"Skipping unavailable upstream symlink: {path}")
                continue
        copied = destination / path.name
        if target.is_dir():
            copy_sources(target, copied)
        else:
            shutil.copy2(target, copied)
    shutil.copystat(source, destination)


for source in sources.values():
    if not source.is_dir():
        raise SystemExit(f"Required prepared source directory is missing: {source}")
if args.destination.exists():
    saved = args.destination / "3.11" / ".fertig"
    if not saved.is_file() or saved.read_bytes() != marker.read_bytes():
        raise SystemExit(f"Existing isolated sources differ or are incomplete: {args.destination}")
    for name in sources:
        if not (args.destination / name).is_dir():
            raise SystemExit(f"Existing isolated sources are incomplete: {args.destination}")
else:
    args.destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="ns-copy-", dir=args.destination.parent) as temporary:
        stage = Path(temporary) / "sources"
        stage.mkdir()
        for name, source in sources.items():
            copy_sources(source, stage / name)
        stage.rename(args.destination)
print(f"Isolated NetSurf sources: {args.destination}")
