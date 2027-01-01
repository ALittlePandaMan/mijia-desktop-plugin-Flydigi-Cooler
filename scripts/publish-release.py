"""Publish one tested plugin ZIP through a resumable GitHub Release draft."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from zipfile import ZipFile


MARKER = "<!-- mijia-plugin-auto-release -->"


def gh(*args: str) -> str:
    return subprocess.check_output(["gh", *args], text=True, encoding="utf-8")


def upload(repo, release_id, name, content):
    query = urlencode({"name": name})
    endpoint = f"https://uploads.github.com/repos/{repo}/releases/{release_id}/assets?{query}"
    request = Request(endpoint, data=content, method="POST", headers={
        "Authorization": f"Bearer {os.environ['GH_TOKEN']}",
        "Content-Type": "application/zip",
        "Accept": "application/vnd.github+json",
        "User-Agent": "mijia-flydigi-plugin-release",
    })
    with urlopen(request, timeout=30) as response:
        if response.status != 201:
            raise ValueError("GitHub did not create the plugin asset")


def main():
    tag, source, previous, path = sys.argv[1:]
    file = Path(path)
    with ZipFile(file) as archive:
        manifest = json.loads(archive.read("plugin.json"))
        if manifest.get("apiVersion") != 3 or manifest["runtime"]["entry"] not in archive.namelist():
            sys.exit("Expected a Plugin API v3 package with its declared entry")
    if file.name != "mijia-plugin.zip" or (manifest["id"], f"v{manifest['version']}") != ("flydigi.bs2-pro", tag):
        sys.exit(f"Plugin manifest does not match release {tag}")

    repo = os.environ["GITHUB_REPOSITORY"]
    endpoint = f"repos/{repo}/releases"
    pages = json.loads(gh("api", "--paginate", "--slurp", f"{endpoint}?per_page=100"))
    releases = [item for page in pages for item in page]
    title = f"飞智 BS2 Pro {tag}"
    candidates = [item for item in releases if item["tag_name"] == tag]
    if not candidates:
        candidates = [
            item for item in releases
            if item["draft"] and item["tag_name"].startswith("untagged-")
            and item["name"] == title and MARKER in (item["body"] or "")
        ]
    if len(candidates) > 1:
        sys.exit(f"Multiple releases have tag {tag}")

    if candidates:
        draft = candidates[0]
        if not draft["draft"] or MARKER not in (draft["body"] or ""):
            sys.exit(f"Refusing to modify an existing release {tag}")
        if draft["target_commitish"] != source:
            subprocess.run(
                ["git", "merge-base", "--is-ancestor", draft["target_commitish"], source],
                check=True,
            )
        if (draft["target_commitish"], draft["tag_name"]) != (source, tag):
            draft = json.loads(gh(
                "api", "--method", "PATCH", f"{endpoint}/{draft['id']}",
                "-f", f"tag_name={tag}", "-f", f"target_commitish={source}",
            ))
    else:
        # Creating a draft for a new tag leaves the tag uncreated until publish.
        notes = json.loads(gh(
            "api", "--method", "POST", f"{endpoint}/generate-notes",
            "-f", f"tag_name={tag}", "-f", f"target_commitish={source}",
            "-f", f"previous_tag_name={previous}",
        ))
        draft = json.loads(gh(
            "api", "--method", "POST", endpoint,
            "-f", f"tag_name={tag}", "-f", f"target_commitish={source}",
            "-F", "draft=true", "-f", f"name={title}",
            "-f", f"body={MARKER}\n\n适用于 Windows 版米家 Desktop {manifest['minHost']} 及以上版本（Plugin API v3）。升级客户端后请重新安装并授权。旧版客户端请保留 0.1.0。\n\n下载 `mijia-plugin.zip`，打开 **设置 → 插件 → 商店 → 本地上传** 安装。\n\n{notes['body']}",
        ))

    content = file.read_bytes()
    digest = hashlib.sha256(content).hexdigest()
    existing = [asset for asset in draft["assets"] if asset["name"] == file.name]
    if len(existing) > 1:
        sys.exit(f"Duplicate plugin assets in draft {tag}")
    expected = ("uploaded", len(content), f"sha256:{digest}")
    if not existing or (existing[0]["state"], existing[0]["size"], existing[0]["digest"]) != expected:
        if existing:
            gh("api", "--method", "DELETE", f"{endpoint}/assets/{existing[0]['id']}")
        upload(repo, draft["id"], file.name, content)
    for attempt in range(4):
        current = json.loads(gh("api", f"{endpoint}/{draft['id']}"))
        if not current["draft"] or current["target_commitish"] != source:
            sys.exit(f"Unexpected state for release draft {tag}")
        assets = [asset for asset in current["assets"] if asset["name"] == file.name]
        if len(assets) == 1:
            asset = assets[0]
            if (asset["state"], asset["size"], asset["digest"]) == expected:
                break
        if attempt < 3:
            time.sleep(2 ** attempt)
    else:
        sys.exit(f"GitHub asset verification failed for {tag}")

    published = json.loads(gh(
        "api", "--method", "PATCH", f"{endpoint}/{draft['id']}",
        "-F", "draft=false", "-f", "make_latest=true",
        "-f", f"tag_name={tag}", "-f", f"target_commitish={source}",
    ))
    if published["draft"] or published["tag_name"] != tag:
        sys.exit(f"GitHub did not publish {tag}")
    print(published["html_url"])


if __name__ == "__main__":
    main()
