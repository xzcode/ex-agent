"""Stage the exact EX Agent service, Web files and preserved legal notices."""
from __future__ import annotations
import argparse, hashlib, json, os, shutil, subprocess, tomllib
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
WEB_FILES=("index.html","app.js","domain.js","markdown.js","i18n.js","styles.css","icon.svg")

def digest(path:Path)->dict:
    return {"bytes":path.stat().st_size,"sha256":hashlib.sha256(path.read_bytes()).hexdigest()}

def main()->None:
    parser=argparse.ArgumentParser()
    parser.add_argument("--target",required=True)
    parser.add_argument("--revision",required=True)
    parser.add_argument("--binary-dir",type=Path,default=ROOT/"target/release")
    parser.add_argument("--cargo-metadata",type=Path)
    args=parser.parse_args()
    revision=subprocess.check_output(["git","rev-parse","HEAD"],cwd=ROOT,text=True).strip()
    if revision!=args.revision:raise ValueError("Desktop inputs must belong to the checked-out source")
    version=tomllib.loads((ROOT/"Cargo.toml").read_text( encoding="utf-8"))["workspace"]["package"]["version"]
    desktop=tomllib.loads((ROOT/"apps/desktop/src-tauri/Cargo.toml").read_text( encoding="utf-8"))["package"]["version"]
    if version!=desktop:raise ValueError("Desktop and engine versions differ")
    output=ROOT/"apps/desktop/src-tauri/resources"
    if output.is_symlink():raise ValueError("Resources must not be a symlink")
    if output.exists():shutil.rmtree(output)
    (output/"bin").mkdir(parents=True)
    (output/"web").mkdir()
    binary="ex-agent-service"+(".exe" if "windows" in args.target else "")
    source=args.binary_dir/binary
    if source.is_symlink() or not source.is_file():raise ValueError("The native service binary is missing")
    shutil.copy2(source,output/"bin"/binary)
    if "apple" in args.target:
        subprocess.run(["codesign","--force","--sign","-",str(output/"bin"/binary)],check=True)
    for name in WEB_FILES:
        src=ROOT/"apps/web"/name
        if src.is_symlink() or not src.is_file():raise ValueError("Required Web asset is missing: "+name)
        shutil.copyfile(src,output/"web"/name)
    if (ROOT/"assets/brand/ex-agent-icon.svg").read_bytes()!=(output/"web/icon.svg").read_bytes():
        raise ValueError("Web and native EX Agent artwork differ")
    shutil.copytree(ROOT/"apps/native-licenses",output/"licenses")
    if args.cargo_metadata:
        data=json.loads(args.cargo_metadata.read_text( encoding="utf-8"))
        notices=[]
        for package in data["packages"]:
            if not package.get("source"):continue
            folder=Path(package["manifest_path"]).parent
            destination=output/"licenses/rust"/(package["name"]+"-"+package["version"])
            entries=[]
            for path in sorted(folder.iterdir()):
                if not path.is_file() or path.is_symlink() or path.stat().st_size>1_048_576:continue
                if not path.name.upper().startswith(("LICENSE","NOTICE","COPYING","AUTHORS")):continue
                destination.mkdir(parents=True,exist_ok=True)
                shutil.copyfile(path,destination/path.name)
                entries.append({"file":(destination/path.name).relative_to(output).as_posix(),**digest(path)})
            notices.append({"name":package["name"],"version":package["version"],"declared_license":package.get("license"),"source":package.get("source"),"files":entries})
        p=output/"licenses/rust/manifest.json";p.parent.mkdir(parents=True,exist_ok=True);p.write_text(json.dumps(notices,indent=2)+"\n", encoding="utf-8")
    shutil.copyfile(ROOT/"docs/clients-native.md",output/"clients-native.md")
    files={p.relative_to(output).as_posix():digest(p) for p in sorted(output.rglob("*")) if p.is_file()}
    manifest={"schema":"ex-agent-desktop-resources/v1","version":version,"commit":revision,"target":args.target,"files":files}
    (output/"bundle-manifest.json").write_text(json.dumps(manifest,indent=2)+"\n", encoding="utf-8")
    print(json.dumps({"version":version,"commit":revision,"target":args.target,"resource_count":len(files)}))

if __name__=="__main__":main()
