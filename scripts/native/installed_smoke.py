"""Launch an installed EX Agent app, verify its real WebView task flow and capture pixels."""
from __future__ import annotations
import argparse, hashlib, json, os, platform, re, subprocess, time
from pathlib import Path

REQUIRED_CHECKS={"cookie-session","csrf-origin","native-controls","selected-conversation",
                 "visible-result","session-create","task-run","submission-receipt",
                 "event-cursor","rendered-transcript","conversation-export","confirmed-cleanup"}

def verified_export_bytes(value:dict,path:Path)->bytes:
    if (not isinstance(value,dict) or value.get("status")!="saved"
            or value.get("content_verified") is not True):
        raise ValueError("Native export did not report a verified completed download")
    if (not path.is_absolute() or path.suffix!=".md" or path.is_symlink()
            or not path.is_file() or not 0<path.stat().st_size<=1_048_576):
        raise ValueError("Native export evidence is not a bounded regular Markdown file")
    data=path.read_bytes()
    if (type(value.get("bytes")) is not int or value["bytes"]!=len(data)
            or value.get("sha256")!=hashlib.sha256(data).hexdigest()):
        raise ValueError("Native export bytes differ from the completed download evidence")
    text=data.decode("utf-8")
    if not text.startswith("# ") or "/chain" not in text or "600" not in text:
        raise ValueError("Native export does not contain the actual smoke conversation")
    return data

def preserve_export(value:dict,output:Path)->dict:
    if not isinstance(value,dict) or not isinstance(value.get("path"),str):
        raise ValueError("Native export completion evidence is missing")
    source=Path(value["path"])
    if not re.fullmatch(r"ex-agent-conversation-[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\.md",source.name):
        raise ValueError("Native export did not use its generated destination filename")
    data=verified_export_bytes(value,source)
    destination=output/"conversation.md"
    with destination.open("xb") as stream:
        stream.write(data)
    return {**value,"file":destination.name}

def capture(output:Path)->str:
    try:
        if platform.system()=="Darwin":
            subprocess.run(["screencapture","-x",str(output)],check=True,timeout=15,capture_output=True)
        else:
            from PIL import ImageGrab
            ImageGrab.grab().save(output)
        if not output.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"):raise ValueError("Not a PNG")
        return "captured"
    except Exception as error:
        output.with_suffix(".capture-error.txt").write_text(str(error)+"\n", encoding="utf-8")
        return "unavailable"

def main()->None:
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",required=True,type=Path)
    parser.add_argument("--output",required=True,type=Path)
    parser.add_argument("--revision",required=True)
    args=parser.parse_args()
    args.output.mkdir(parents=True,exist_ok=True)
    log=args.output/"native-webview.log"
    with log.open("wb") as stream:
        process=subprocess.Popen([str(args.binary.resolve()),"--ui-smoke-test"],stdout=stream,stderr=subprocess.STDOUT)
        deadline=time.monotonic()+170
        observed=None;image="not_reached"
        while process.poll() is None and time.monotonic()<deadline:
            for line in log.read_text(errors="replace", encoding="utf-8").splitlines():
                try:value=json.loads(line)
                except json.JSONDecodeError:continue
                if "nativeWebview" in value:observed=value
            if observed and image=="not_reached":
                image=capture(args.output/"desktop-workspace.png")
            time.sleep(.15)
        if process.poll() is None:
            # Preserve the process/error evidence: timeout is not verified execution cleanup.
            (args.output/"failure.json").write_text(json.dumps({"commit":args.revision,"status":"timeout","pid":process.pid})+"\n", encoding="utf-8")
            raise RuntimeError("Native task/cleanup did not finish before the deadline")
        if process.returncode!=0 or not observed or observed.get("nativeWebview")!="passed":
            (args.output/"failure.json").write_text(json.dumps({"commit":args.revision,"status":"failed","exit_code":process.returncode})+"\n", encoding="utf-8")
            raise RuntimeError("Installed native WebView verification failed; see native-webview.log")
        if not REQUIRED_CHECKS.issubset(set(observed.get("checks",[]))):
            (args.output/"failure.json").write_text(json.dumps({"commit":args.revision,"status":"failed","checks":observed.get("checks")})+"\n", encoding="utf-8")
            raise RuntimeError("Native workbench did not verify all actual UI and receipt checks")
        if image!="captured":
            (args.output/"failure.json").write_text(json.dumps({"commit":args.revision,"status":"failed","screenshot":image})+"\n", encoding="utf-8")
            raise RuntimeError("Native task completed but its actual screenshot could not be captured")
        from PIL import Image
        picture=args.output/"desktop-workspace.png"
        try:
            with Image.open(picture) as frame:
                width,height=frame.size
                if frame.format!="PNG" or width<320 or height<240:
                    raise RuntimeError("Native screenshot has invalid format or dimensions")
                frame.verify()
        except Exception as error:
            (args.output/"failure.json").write_text(json.dumps({"commit":args.revision,"status":"failed","screenshot_error":str(error)})+"\n", encoding="utf-8")
            raise
        try:
            exported=preserve_export(observed.get("conversationExport"),args.output)
        except Exception as error:
            (args.output/"failure.json").write_text(json.dumps({"commit":args.revision,"status":"failed","export_error":str(error)})+"\n", encoding="utf-8")
            raise
    result={"commit":args.revision,"status":"passed","installed_native_task":"passed",
            "checks":observed["checks"],"screenshot":image,"live_provider":"NOT_RUN",
            "screenshot_sha256":hashlib.sha256(picture.read_bytes()).hexdigest(),
            "screenshot_width":width,"screenshot_height":height,
            "conversationExport":exported,
            "physical_user_device":"NOT_RUN","exit_code":process.returncode}
    (args.output/"result.json").write_text(json.dumps(result,indent=2)+"\n", encoding="utf-8")
    print(json.dumps(result))

if __name__=="__main__":main()
