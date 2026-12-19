"""Install the actual desktop package and produce an exact-source distribution manifest."""
from __future__ import annotations
import argparse,hashlib,json,os,shutil,subprocess,sys,tempfile,time,tomllib
from pathlib import Path
from installed_smoke import REQUIRED_CHECKS, verified_export_bytes
ROOT=Path(__file__).resolve().parents[2]
TARGETS={
 "x86_64-unknown-linux-gnu":("linux-x86_64",".deb"),
 "x86_64-pc-windows-msvc":("windows-x86_64","-setup.exe"),
 "aarch64-apple-darwin":("macos-arm64",".dmg"),
 "x86_64-apple-darwin":("macos-x86_64",".dmg"),
}
def run(args,**kwargs):
    return subprocess.run([str(v) for v in args],check=True,timeout=kwargs.pop("timeout",180),**kwargs)
def digest(path):return {"bytes":path.stat().st_size,"sha256":hashlib.sha256(path.read_bytes()).hexdigest()}
def one(paths):
    found=list(paths)
    if len(found)!=1:raise ValueError("Expected one native package, got "+str(found))
    return found[0]
def create_dmg(staging:Path,destination:Path,evidence:Path)->None:
    for attempt in range(1,4):
        # staging.parent belongs to this invocation's fresh TemporaryDirectory.
        # Each attempt gets a new output; no existing image or mounted volume is touched.
        image=staging.parent/f"dmg-attempt-{attempt}.dmg"
        if image.exists() or image.is_symlink():raise ValueError("Owned DMG attempt output already exists")
        command=["hdiutil","create","-volname","EX Agent","-srcfolder",str(staging),"-format","UDZO",str(image)]
        try:
            result=subprocess.run(command,timeout=240,capture_output=True,text=True,encoding="utf-8",errors="replace")
        except subprocess.TimeoutExpired as error:
            output=(error.stdout or b"")+b"\n"+(error.stderr or b"")
            (evidence/f"dmg-create-{attempt}.log").write_bytes(output+b"\nDMG creation timed out; not retried.\n")
            raise
        (evidence/f"dmg-create-{attempt}.log").write_text(result.stdout+result.stderr,encoding="utf-8")
        if result.stdout:print(result.stdout,end="",flush=True)
        if result.stderr:print(result.stderr,end="",file=sys.stderr,flush=True)
        if result.returncode==0:
            with image.open("rb") as built,destination.open("xb") as published:
                shutil.copyfileobj(built,published)
            return
        busy="hdiutil: create failed - Resource busy" in result.stderr.splitlines()
        if result.returncode!=1 or not busy or attempt==3:
            raise subprocess.CalledProcessError(result.returncode,command,output=result.stdout,stderr=result.stderr)
        # subprocess.run has reaped the failed process. Only this exact transient
        # error is retried; checksum, signature, installation and UI gates still follow.
        print(f"DMG creation attempt {attempt} exited with Resource busy; retrying in 3 seconds",flush=True)
        time.sleep(3)
def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--target",choices=TARGETS,required=True)
    parser.add_argument("--revision",required=True)
    parser.add_argument("--output",required=True,type=Path)
    parser.add_argument("--evidence",required=True,type=Path)
    args=parser.parse_args()
    head=subprocess.check_output(["git","rev-parse","HEAD"],cwd=ROOT,text=True).strip()
    if head!=args.revision:raise ValueError("Native source revision mismatch")
    version=tomllib.loads((ROOT/"Cargo.toml").read_text( encoding="utf-8"))["workspace"]["package"]["version"]
    desktop_version=tomllib.loads((ROOT/"apps/desktop/src-tauri/Cargo.toml").read_text( encoding="utf-8"))["package"]["version"]
    if desktop_version!=version:raise ValueError("Desktop binary version differs from the root workspace version")
    args.output.mkdir(parents=True,exist_ok=False);args.evidence.mkdir(parents=True,exist_ok=True)
    bundle=ROOT/"apps/desktop/src-tauri/target/release/bundle"
    name,suffix=TARGETS[args.target]
    destination=args.output/f"EX-Agent-{version}-{name}{suffix}"
    checks={}
    temporary=Path(tempfile.mkdtemp(prefix="ex-agent-installed-")).resolve()
    binary=None
    try:
        if "linux" in args.target:
            shutil.copyfile(one((bundle/"deb").glob("*.deb")),destination)
            run(["dpkg-deb","-x",destination,temporary])
            binary=temporary/"usr/bin/ex-agent-desktop"
            checks["deb_extraction"]="passed"
        elif "windows" in args.target:
            shutil.copyfile(one((bundle/"nsis").glob("*.exe")),destination)
            run([destination,"/S","/D="+str(temporary)],timeout=180)
            binary=temporary/"ex-agent-desktop.exe"
            checks["nsis_installation"]="passed"
        else:
            app=bundle/"macos/EX Agent.app"
            if not app.is_dir():raise ValueError("The built macOS app is missing")
            run(["codesign","--force","--sign","-",app])
            run(["codesign","--verify","--deep","--strict",app])
            staging=temporary/"image";staging.mkdir()
            run(["ditto",app,staging/"EX Agent.app"])
            os.symlink("/Applications",staging/"Applications")
            create_dmg(staging,destination,args.evidence)
            run(["hdiutil","verify",destination],timeout=120)
            mount=temporary/"mounted";mount.mkdir()
            run(["hdiutil","attach","-nobrowse","-readonly","-mountpoint",mount,destination])
            try:
                installed=temporary/"installed/EX Agent.app";installed.parent.mkdir()
                run(["ditto",mount/"EX Agent.app",installed])
            finally:run(["hdiutil","detach",mount])
            run(["codesign","--verify","--deep","--strict",installed])
            binary=installed/"Contents/MacOS/ex-agent-desktop"
            assessment=subprocess.run(["spctl","--assess","--type","execute","--verbose",str(installed)],capture_output=True,text=True)
            (args.evidence/"gatekeeper.txt").write_text(assessment.stdout+assessment.stderr, encoding="utf-8")
            checks.update({"dmg_checksum":"passed","dmg_installation":"passed","code_seal":"passed",
                           "gatekeeper":"accepted" if assessment.returncode==0 else "rejected_unsigned_preview"})
        if not binary or not binary.is_file():raise ValueError("Installed desktop executable is missing")
        with (args.evidence/"installed-package.log").open("wb") as log:
            run([binary,"--smoke-test"],stdout=log,stderr=subprocess.STDOUT,timeout=120)
        run([sys.executable,ROOT/"scripts/native/installed_smoke.py","--binary",binary,"--output",args.evidence/"webview","--revision",head],timeout=190)
        observed=json.loads((args.evidence/"webview/result.json").read_text( encoding="utf-8"))
        if (observed.get("status")!="passed" or observed.get("screenshot")!="captured"
                or observed.get("commit")!=head or observed.get("exit_code")!=0
                or not REQUIRED_CHECKS.issubset(set(observed.get("checks",[])))):
            raise ValueError("Native WebView/screenshot acceptance is incomplete")
        picture=args.evidence/"webview/desktop-workspace.png"
        if (not picture.is_file() or picture.is_symlink()
                or digest(picture)["sha256"]!=observed.get("screenshot_sha256")):
            raise ValueError("Native screenshot bytes differ from the installed application evidence")
        published_picture=args.output/f"EX-Agent-{version}-{name}-workspace.png"
        shutil.copyfile(picture,published_picture)
        exported=observed.get("conversationExport")
        if not isinstance(exported,dict) or exported.get("file")!="conversation.md":
            raise ValueError("Native conversation export evidence is incomplete")
        conversation=(args.evidence/"webview/conversation.md").absolute()
        data=verified_export_bytes(exported,conversation)
        published_conversation=args.output/f"EX-Agent-{version}-{name}-conversation.md"
        with published_conversation.open("xb") as stream:stream.write(data)
        manifest={"schema":"ex-agent-native/v1","kind":"desktop","version":version,"commit":head,"target":args.target,
                  "assets":{destination.name:digest(destination),published_picture.name:digest(published_picture),
                            published_conversation.name:digest(published_conversation)},
                  "verification":{"package":"passed","smoke":"passed","authenticated_native_task":"passed",
                                  "real_service":True,"conversation_export":"passed",
                                  "physical_device":"NOT_RUN","live_provider":"NOT_RUN","screenshot":observed["screenshot"],**checks},
                  "signing":{"production":"NOT_CONFIGURED","macos_notarized":False,"public_store_release":False}}
        (args.output/"manifest.json").write_text(json.dumps(manifest,indent=2)+"\n", encoding="utf-8")
        print(json.dumps(manifest))
    finally:
        # Only this owned temporary installation is removed after its subprocesses exit.
        if (args.evidence/"webview/failure.json").exists():
            print("Preserved failed native installation:",temporary)
        else:shutil.rmtree(temporary,ignore_errors=True)

if __name__=="__main__":main()
