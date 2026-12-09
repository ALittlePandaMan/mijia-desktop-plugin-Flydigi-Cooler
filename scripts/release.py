"""Version, publish, and verify this plugin's GitHub Release."""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
from urllib.request import Request, urlopen
from zipfile import ZipFile

PLUGIN_ID = "flydigi-cooler"
FIRST_VERSION = "0.1.0"
MARKER = "<!-- flydigi-plugin-release -->"
TAG = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
PACKAGE_INPUTS = (
    "flydigi-cooler", "sdk", "contract", "Cargo.toml", "Cargo.lock",
    "rust-toolchain.toml", "package.py", "manifest-v2.schema.json",
)


def gh_json(*args, payload=None):
    command = ["gh", "api", *args]
    if payload is not None:
        command.extend(["--input", "-"])
    return json.loads(subprocess.check_output(
        command, text=True, encoding="utf-8",
        input=None if payload is None else json.dumps(payload),
    ))


def releases(repo):
    pages = gh_json("--paginate", "--slurp", f"repos/{repo}/releases?per_page=100")
    return [release for page in pages for release in page]


def stable_version(release):
    match = TAG.fullmatch(release["tag_name"])
    if match and not release["draft"] and not release["prerelease"]:
        return tuple(map(int, match.groups()))
    return None


def git_head():
    return subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()


def plan(repo, event):
    stable = [v for item in releases(repo) if (v := stable_version(item)) is not None]
    source = git_head()
    if not stable:
        if event != "workflow_dispatch":
            print("Use the manual workflow to publish the first release.")
            return
        version = FIRST_VERSION
    else:
        major, minor, patch = max(stable)
        previous = f"v{major}.{minor}.{patch}"
        subprocess.run(["git", "merge-base", "--is-ancestor", previous, source], check=True)
        diff = subprocess.run(["git", "diff", "--quiet", previous, source, "--", *PACKAGE_INPUTS])
        if diff.returncode == 0:
            print("The package inputs already match the latest stable release.")
            return
        if diff.returncode != 1:
            diff.check_returncode()
        version = f"{major}.{minor}.{patch + 1}"
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as outputs:
        outputs.write(f"version={version}\ncommit={source}\n")


def upload(repo, release_id, data):
    request = Request(
        f"https://uploads.github.com/repos/{repo}/releases/{release_id}/assets?name=mijia-plugin.zip",
        data=data,
        method="POST",
        headers={
            "Authorization": f"Bearer {os.environ['GH_TOKEN']}",
            "Content-Type": "application/zip",
            "Accept": "application/vnd.github+json",
            "User-Agent": "flydigi-plugin-release",
        },
    )
    with urlopen(request, timeout=45) as response:
        if response.status != 201:
            raise ValueError("GitHub did not create the ZIP asset")


def zip_asset(release):
    matches = [asset for asset in release["assets"] if asset["name"] == "mijia-plugin.zip"]
    if len(matches) > 1:
        raise ValueError("Multiple mijia-plugin.zip assets in one release")
    return matches[0] if matches else None


def publish(repo, version, source, path):
    tag = f"v{version}"
    if not TAG.fullmatch(tag) or source != git_head():
        raise ValueError("The release version or tested commit is invalid")
    ref = f"refs/tags/{tag}"
    tagged = dict(line.split()[::-1] for line in subprocess.check_output(
        ["git", "ls-remote", "--tags", "origin", ref, f"{ref}^{{}}"],
        text=True,
    ).splitlines())
    if tagged and tagged.get(f"{ref}^{{}}", tagged.get(ref)) != source:
        raise ValueError(f"Existing tag {tag} does not point to the tested commit")
    with ZipFile(path) as archive:
        manifest = json.loads(archive.read("manifest.json"))
    if path.name != "mijia-plugin.zip" or (
        manifest["id"], manifest["version"], manifest["host"]
    ) != (PLUGIN_ID, version, ">=0.1.5"):
        raise ValueError("The package ID, version or minimum client does not match the release")

    data = path.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    expected = {"state": "uploaded", "size": len(data), "digest": f"sha256:{digest}"}
    title = f"飞智散热器 {tag}"
    notes = "\n".join([
        MARKER,
        "",
        "适用于米家 Desktop 0.1.5 及以上版本。",
        "",
        "- BS2 Pro 标准版支持查看转速、电压和温度，以及调节风速、温控曲线、RGB 灯光和底座设置。",
        "- BS2 Pro EVA 和 BS1 支持查看设备状态。",
        "",
        "在 Windows 配对散热器后，打开 **设置 → 插件 → 商店**。粘贴本 Release 链接并点击 **查看插件**，"
        "或通过 **本地上传** 安装附件 `mijia-plugin.zip`。",
        "",
        f"SHA-256 `{digest}`",
    ])
    endpoint = f"repos/{repo}/releases"
    candidates = [
        item for item in releases(repo)
        if item["tag_name"] == tag or (
            item["draft"] and item["name"] == title and MARKER in (item["body"] or "")
        )
    ]
    if len(candidates) > 1:
        raise ValueError(f"Multiple releases for {tag}")
    if candidates:
        draft = candidates[0]
        if not draft["draft"] or MARKER not in (draft["body"] or ""):
            raise ValueError(f"Refusing to replace an existing release {tag}")
        if draft["target_commitish"] != source:
            subprocess.run(
                ["git", "merge-base", "--is-ancestor", draft["target_commitish"], source],
                check=True,
            )
        draft = gh_json("--method", "PATCH", f"{endpoint}/{draft['id']}", payload={
            "tag_name": tag, "target_commitish": source, "body": notes,
        })
    else:
        draft = gh_json("--method", "POST", endpoint, payload={
            "tag_name": tag, "target_commitish": source, "name": title,
            "body": notes, "draft": True, "prerelease": False,
        })

    def matches(asset):
        return asset is not None and all(asset.get(key) == value for key, value in expected.items())

    asset = zip_asset(draft)
    if not matches(asset):
        if asset:
            subprocess.run(["gh", "api", "--method", "DELETE", f"{endpoint}/assets/{asset['id']}"],
                           check=True)
        upload(repo, draft["id"], data)

    location = f"{endpoint}/{draft['id']}"
    for attempt in range(4):
        ready = gh_json(location)
        if not ready["draft"] or ready["target_commitish"] != source:
            raise ValueError("Unexpected release draft state")
        if matches(zip_asset(ready)):
            break
        if attempt < 3:
            time.sleep(2 ** attempt)
    else:
        raise ValueError("GitHub ZIP checksum did not match the tested package")
    published = gh_json("--method", "PATCH", location, payload={
        "tag_name": tag, "target_commitish": source, "draft": False, "make_latest": "true",
    })
    if published["draft"] or published["tag_name"] != tag or not matches(zip_asset(published)):
        raise ValueError("GitHub did not publish the verified ZIP")
    print(published["html_url"])


if __name__ == "__main__":
    repository = os.environ["GITHUB_REPOSITORY"]
    if sys.argv[1:] == ["plan"]:
        plan(repository, os.environ["GITHUB_EVENT_NAME"])
    elif len(sys.argv) == 5 and sys.argv[1] == "publish":
        publish(repository, sys.argv[2], sys.argv[3], Path(sys.argv[4]))
    else:
        sys.exit("usage: release.py plan | release.py publish VERSION COMMIT ZIP")
