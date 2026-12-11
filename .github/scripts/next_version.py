"""Print the next release version, or nothing if main has no releasable commits."""

import io
import json
import re
import subprocess
import tarfile
import tomllib
from pathlib import Path


def fetch(url):
    return subprocess.check_output(
        ["curl", "--fail", "--silent", "--show-error", "--location", "--retry", "3", url]
    )


def latest_version(versions, manifest_major):
    # Yanked versions still occupy their version number on crates.io.
    stable = (
        tuple(map(int, version.split(".")))
        for version in versions
        if re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version)
    )
    return max(version for version in stable if version[0] <= manifest_major)


def published_release(name, manifest_major):
    index = fetch(f"https://index.crates.io/{name[:2]}/{name[2:4]}/{name}")
    versions = (json.loads(line)["vers"] for line in index.splitlines())
    latest = latest_version(versions, manifest_major)
    archive = f"{name}-" + ".".join(map(str, latest))
    data = fetch(f"https://static.crates.io/crates/{name}/{archive}.crate")
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as crate:
        vcs = json.load(crate.extractfile(f"{archive}/.cargo_vcs_info.json"))
    return latest, vcs["git"]["sha1"]


def next_version(version, messages):
    major, minor, patch = version
    bump = None
    for message in messages:
        subject, _, body = message.partition("\n")
        header = re.fullmatch(r"([\w-]+)(?:\([^)]+\))?(!)?: .+", subject)
        if (header and header[2]) or re.search(r"^BREAKING[ -]CHANGE: .+", body, re.M):
            if major == 0:
                return 0, minor + 1, 0
            return major + 1, 0, 0
        if header and header[1] == "feat":
            bump = (major, minor + 1, 0)
        elif header and header[1] in {"fix", "perf", "revert"} and bump is None:
            bump = (major, minor, patch + 1)
    return bump


if __name__ == "__main__":
    package = tomllib.loads(Path("Cargo.toml").read_text())["package"]
    manifest_major = int(package["version"].split(".")[0])
    version, commit = published_release(package["name"], manifest_major)
    subprocess.run(["git", "merge-base", "--is-ancestor", commit, "HEAD"], check=True)
    history = subprocess.check_output(
        ["git", "log", "-z", "--format=%B", f"{commit}..HEAD"], text=True
    )
    release = next_version(version, history.split("\0"))
    if release:
        print(".".join(map(str, release)))
