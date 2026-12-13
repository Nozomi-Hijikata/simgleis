"""Scan working files without traversing ignored build outputs or linked directories."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile


def main():
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
    )
    with tempfile.TemporaryDirectory(prefix="simgleis-scan-") as temp:
        for name in files.split(b"\0"):
            if not name:
                continue
            source = Path(os.fsdecode(name))
            if source.is_symlink() or not source.is_file():
                continue
            dest = Path(temp) / source
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, dest)
        subprocess.run(["betterleaks", "dir", "--redact", temp], check=True)


if __name__ == "__main__":
    main()
