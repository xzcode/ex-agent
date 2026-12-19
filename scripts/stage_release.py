"""Stage only the five exact-source controller packages from named CI artifacts."""
from pathlib import Path
import shutil
import subprocess
from release_support import TARGETS, archive_name, require, sha256_file, version_at

def stage(root: Path) -> None:
    version = version_at(root)
    output = root / "dist"
    output.mkdir(exist_ok=True)
    names = []
    for target in TARGETS:
        name = archive_name(version, target)
        directory = root / "downloaded" / ("ex-agent-" + target)
        require(directory.is_dir() and not directory.is_symlink(), "missing controller artifact: " + target)
        for filename in (name, name + ".sha256"):
            source = directory / filename
            require(source.is_file() and not source.is_symlink(), "missing regular controller payload: " + filename)
            destination = output / filename
            if destination.exists():
                require(destination.is_file() and not destination.is_symlink()
                        and sha256_file(destination) == sha256_file(source),
                        "refusing to replace a different staged controller payload")
            else:
                shutil.copyfile(source, destination)
            names.append(filename)
    print("Staged " + str(len(names)) + " controller archive/checksum files; publisher verifies contents before tagging.")

if __name__ == "__main__":
    stage(Path(__file__).resolve().parents[1])
