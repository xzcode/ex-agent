"""Render the repository-owned EX Agent vector into platform packaging assets.

The shared SVG is the source of geometry/colors. Native export fills its outer
transparent corners with the same indigo for platforms requiring opaque icons.
"""
from __future__ import annotations
import argparse
import hashlib
import json
import xml.etree.ElementTree as ET
from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "assets/brand/ex-agent-icon.svg"
NAMESPACE = "{http://www.w3.org/2000/svg}"

def render(size: int, opaque: bool = True) -> Image.Image:
    text = SOURCE.read_text(encoding="utf-8")
    if "<!DOCTYPE" in text or "<!ENTITY" in text:
        raise ValueError("SVG declarations are not supported")
    tree = ET.fromstring(text)
    if tree.attrib.get("viewBox") != "0 0 512 512":
        raise ValueError("Expected the shared 512-unit icon")
    scale = size * 4 / 512
    image = Image.new("RGBA", (size * 4, size * 4), "#6256e8" if opaque else (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    for element in tree:
        tag = element.tag.removeprefix(NAMESPACE)
        if tag == "title":
            continue
        fill = element.attrib["fill"]
        if tag == "rect":
            x, y, w, h = (float(element.attrib[k]) * scale for k in ("x", "y", "width", "height"))
            radius = float(element.attrib.get("rx", 0)) * scale
            draw.rounded_rectangle((x, y, x + w, y + h), radius=radius, fill=fill)
        elif tag == "polygon":
            points = [tuple(float(v) * scale for v in pair.split(",")) for pair in element.attrib["points"].split()]
            draw.polygon(points, fill=fill)
        else:
            raise ValueError("Unexpected SVG element: " + tag)
    return image.resize((size, size), Image.Resampling.LANCZOS)

def save(image: Image.Image, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(path)

def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--ios", action="store_true")
    args = parser.parse_args()
    desktop = ROOT / "apps/desktop/src-tauri/icons"
    desktop.mkdir(parents=True, exist_ok=True)
    for size, name in [(32, "32x32.png"), (128, "128x128.png"), (256, "128x128@2x.png")]:
        save(render(size), desktop / name)
    render(256).save(desktop / "icon.ico", sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    render(1024).save(desktop / "icon.icns")
    android = ROOT / "apps/mobile/android/app/src/main/res"
    for density, size in [("mdpi", 48), ("hdpi", 72), ("xhdpi", 96), ("xxhdpi", 144), ("xxxhdpi", 192)]:
        save(render(size), android / ("mipmap-" + density) / "ic_launcher.png")
    save(render(192), android / "drawable" / "brand_icon.png")
    if args.ios:
        catalog = ROOT / "apps/mobile/ios/EXAgentMobile/Assets.xcassets"
        save(render(1024).convert("RGB"), catalog / "AppIcon.appiconset" / "icon-1024.png")
        save(render(256), catalog / "BrandIcon.imageset" / "brand.png")
    print(json.dumps({"source": str(SOURCE.relative_to(ROOT)), "sha256": hashlib.sha256(SOURCE.read_bytes()).hexdigest(), "ios": args.ios}))

if __name__ == "__main__":
    main()
