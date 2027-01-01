"""Build a deterministic Plugin API v3 release archive (`mijia-plugin.zip`) for 飞智 BS2 Pro."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import zipfile

ROOT = Path(__file__).resolve().parent
MAX_MANIFEST = 256 * 1024
MAX_JS_FILES = 16
MAX_JS_BYTES = 4 * 1024 * 1024
MAX_ASSET_BYTES = 2 * 1024 * 1024
MAX_ZIP_BYTES = 16 * 1024 * 1024
RELEASE_VERSION = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)")


def check_bitmap_magic(path: Path, data: bytes) -> bool:
    ext = path.suffix.lower()
    if ext == ".png":
        return data.startswith(b"\x89PNG\r\n\x1a\n")
    if ext == ".webp":
        return len(data) >= 12 and data[0:4] == b"RIFF" and data[8:12] == b"WEBP"
    if ext in (".jpg", ".jpeg"):
        return data.startswith(b"\xff\xd8\xff")
    return False


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("plugin", type=Path, help="Plugin directory containing plugin.json, dist/, and assets/")
    p.add_argument("--output", type=Path)
    p.add_argument("--version", help="Override the plugin.json version when building a tagged release")
    args = p.parse_args()

    directory = (ROOT / args.plugin).resolve()
    manifest_path = directory / "plugin.json"
    if not manifest_path.is_file():
        p.error(f"Missing plugin.json in {directory}")

    metadata = json.loads(manifest_path.read_text(encoding="utf-8"))
    if metadata.get("apiVersion") != 3:
        p.error("Expected Plugin API v3 manifest (apiVersion: 3)")
    if args.version:
        if not RELEASE_VERSION.fullmatch(args.version):
            p.error("Expected a stable release version such as 0.1.1")
        metadata["version"] = args.version

    manifest_bytes = (json.dumps(metadata, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    if len(manifest_bytes) > MAX_MANIFEST:
        p.error("plugin.json exceeds 256 KiB")

    members: list[tuple[str, bytes]] = [("plugin.json", manifest_bytes)]

    # Collect pure ESM files under dist/
    dist_dir = directory / "dist"
    if not dist_dir.is_dir():
        p.error(f"Missing dist/ directory in {directory}")
    js_count = 0
    js_total = 0
    for path in sorted(dist_dir.rglob("*"), key=lambda p: p.relative_to(directory).as_posix()):
        if path.is_symlink():
            p.error(f"Symlink forbidden: {path}")
        if not path.is_file():
            continue
        rel = path.relative_to(directory).as_posix()
        ext = path.suffix.lower()
        if ext not in (".mjs", ".js"):
            p.error(f"Unexpected non-ESM file in dist/: {rel}")
        data = path.read_bytes().replace(b"\r\n", b"\n")
        js_count += 1
        js_total += len(data)
        members.append((rel, data))

    if js_count == 0 or js_count > MAX_JS_FILES:
        p.error(f"JS file count {js_count} out of allowed bounds 1..={MAX_JS_FILES}")
    if js_total > MAX_JS_BYTES:
        p.error(f"Total JS size {js_total} exceeds {MAX_JS_BYTES} bytes")

    entry = metadata.get("runtime", {}).get("entry")
    if not any(rel == entry for rel, _ in members):
        p.error(f"Declared runtime.entry '{entry}' not found under {directory}")

    # Collect bitmap assets under assets/
    assets_dir = directory / "assets"
    if assets_dir.is_dir():
        for path in sorted(assets_dir.rglob("*"), key=lambda p: p.relative_to(directory).as_posix()):
            if path.is_symlink():
                p.error(f"Symlink forbidden: {path}")
            if not path.is_file():
                continue
            rel = path.relative_to(directory).as_posix()
            if path.suffix.lower() not in (".png", ".webp", ".jpg", ".jpeg"):
                p.error(f"Forbidden non-bitmap asset (SVG disallowed): {rel}")
            data = path.read_bytes()
            if len(data) > MAX_ASSET_BYTES:
                p.error(f"Asset exceeds 2 MiB: {rel}")
            if not check_bitmap_magic(path, data):
                p.error(f"Asset magic header mismatch: {rel}")
            members.append((rel, data))

    output = (args.output or ROOT / "dist" / directory.name / "mijia-plugin.zip").resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(output, "w") as archive:
        for name, data in members:
            member = zipfile.ZipInfo(name)
            member.create_system = 3
            member.external_attr = 0o100644 << 16
            archive.writestr(member, data, compress_type=zipfile.ZIP_STORED)

    zip_bytes = output.read_bytes()
    if len(zip_bytes) > MAX_ZIP_BYTES:
        p.error(f"ZIP size {len(zip_bytes)} exceeds 16 MiB limit")
    print(f"{metadata['id']} {metadata['version']} {output}")
    print(hashlib.sha256(zip_bytes).hexdigest())


if __name__ == "__main__":
    main()
