"""Verify real Cargo dependency/workspace boundaries without building frozen lessons."""
import json
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parents[1]


def metadata(manifest):
    result = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--manifest-path", str(manifest)],
        check=True, capture_output=True, text=True, cwd=root,
    )
    return json.loads(result.stdout)


workspace = metadata(root / "Cargo.toml")
members = set(workspace["workspace_members"])
packages = [package for package in workspace["packages"] if package["id"] in members]
assert len(packages) == 20, "M11-M30 must contain the twenty implemented crates"
assert all("lessons" not in Path(package["manifest_path"]).relative_to(root).parts for package in packages)
core = next(package for package in packages if package["name"] == "agent-core")
allowed_core_dependencies = {"agent-protocol", "serde", "tokio", "tokio-util", "uuid"}
assert {dependency["name"] for dependency in core["dependencies"]} <= allowed_core_dependencies
core_source = "\n".join(path.read_text() for path in (root / "crates/agent-core/src").glob("*.rs"))
for forbidden in ["reqwest::", "serde_json::", "std::env", "println!", "eprintln!", "std::io"]:
    assert forbidden not in core_source, f"core contains an adapter/credential/UI dependency: {forbidden}"
for number in range(1, 11):
    lesson = root / f"lessons/m{number:02}"
    data = metadata(lesson / "Cargo.toml")
    assert Path(data["workspace_root"]).resolve() == lesson.resolve(), f"{lesson.name} joined the root workspace"
    assert len(data["workspace_members"]) == 1, f"{lesson.name} lost its standalone Cargo project"
for package in packages:
    if package["name"] != "agent-cli":
        assert "agent-cli" not in {dep["name"] for dep in package["dependencies"]}, "libraries must not depend on CLI presentation"
print("Architecture boundaries passed: 20 engine crates; isolated core; shared host; all 10 lessons remain standalone.")
