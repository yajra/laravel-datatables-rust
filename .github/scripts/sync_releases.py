"""Create GitHub Releases for a published version or all stable, non-yanked versions."""

import json
import subprocess
import sys
import time
import tomllib
from pathlib import Path

from next_version import published_commit, published_versions, stable_versions


def github_items(endpoint):
    pages = subprocess.check_output([
        "gh", "api", "--paginate", "--slurp", f"repos/{{owner}}/{{repo}}/{endpoint}?per_page=100",
    ])
    return (item for page in json.loads(pages) for item in page)


def release_versions(name, manifest_version, target):
    # A fresh runner can see a stale sparse index just after cargo publish.
    expected = manifest_version if target == "all" else target
    for delay in (0, 5, 10, 20):
        if delay:
            time.sleep(delay)
        rows = published_versions(name)
        if expected in rows:
            break
    if target == "all" and expected not in rows:
        print(f"::warning::{name} {expected} is absent from the index. Syncing visible versions only.")
    manifest_major = int(manifest_version.split(".")[0])
    versions = {}
    for parts in sorted(stable_versions(rows, manifest_major)):
        version = ".".join(map(str, parts))
        if not rows[version]["yanked"]:
            versions[version] = rows[version]["cksum"]
    if target != "all" and target not in versions:
        raise SystemExit(f"{name} {target} is not a published, non-yanked stable version.")
    return versions


def sync_releases(name, manifest_version, target):
    versions = release_versions(name, manifest_version, target)
    releases = {item["tag_name"]: item for item in github_items("releases")}
    tags = {item["name"]: item["commit"]["sha"] for item in github_items("tags")}
    published = [
        tag.removeprefix("v") for tag, release in releases.items()
        if not release["draft"] and not release["prerelease"]
    ]
    latest = max(stable_versions([*versions, *published]), default=None)
    selected = versions if target == "all" else [target]
    # Check the entire backfill for conflicts before creating any public tags.
    pending = []
    for version in selected:
        tag = f"v{version}"
        commit = published_commit(name, version, versions[version])
        if target == "all":
            subprocess.run(["git", "merge-base", "--is-ancestor", commit, "HEAD"], check=True)
        elif commit != subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip():
            raise SystemExit(f"{tag} was published from a different commit than the release job.")
        if tag in tags and tags[tag] != commit:
            raise SystemExit(f"{tag} points to {tags[tag]}, expected {commit}. Refusing to move it.")
        if tag in releases:
            if tag not in tags or releases[tag]["draft"] or releases[tag]["prerelease"]:
                raise SystemExit(f"Review the existing GitHub Release for {tag} before syncing.")
            print(f"{tag} already matches {commit}.")
            continue

        pending.append((version, commit))

    for version, commit in pending:
        tag = f"v{version}"
        url = f"https://crates.io/crates/{name}/{version}"
        command = [
            "gh", "release", "create", tag, "--target", commit, "--title", tag,
            "--generate-notes", "--notes", f"[{name} {version} on crates.io]({url})",
        ]
        if version != ".".join(map(str, latest)):
            command.append("--latest=false")
        subprocess.run(command, check=True)


if __name__ == "__main__":
    package = tomllib.loads(Path("Cargo.toml").read_text())["package"]
    sync_releases(package["name"], package["version"], sys.argv[1])
