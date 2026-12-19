"""Embed exact source/dependency notices inside the actual Android APK assets."""
from __future__ import annotations
import argparse,importlib.util,json,shutil
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
def main():
    parser=argparse.ArgumentParser();parser.add_argument("--inventory",required=True,type=Path);args=parser.parse_args()
    target=ROOT/"apps/mobile/android/app/src/main/assets/native-legal"
    if target.is_symlink():raise ValueError("Generated legal assets cannot be a symlink")
    if target.exists():shutil.rmtree(target)
    target.mkdir(parents=True)
    shutil.copytree(ROOT/"apps/native-licenses",target/"licenses")
    spec=importlib.util.spec_from_file_location("mobile_package",ROOT/"scripts/mobile/mobile-package.py")
    module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
    report=module.copy_runtime_notices(args.inventory,target)
    print(json.dumps(report))
if __name__=="__main__":main()
