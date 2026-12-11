"""Plan one precise crates.io security update for the scanned revision."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import tomllib
from urllib.request import urlopen

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}")
VERSION = re.compile(r"(?:0|[1-9][0-9]{0,8})\.(?:0|[1-9][0-9]{0,8})\.(?:0|[1-9][0-9]{0,8})")
ADVISORY = re.compile(r"(?:CVE-[0-9]{4}-[0-9]{4,19}|GHSA(?:-[a-z0-9]{4}){3}|RUSTSEC-[0-9]{4}-[0-9]{4,})")
MAX_ATTEMPTS = 8


def lock_packages(raw):
    return tomllib.loads(raw.decode())["package"]


def versions(packages, name, source=CRATES_IO):
    return {package["version"] for package in packages
            if package["name"] == name and package.get("source") == source}


def semver(version):
    return tuple(map(int, version.split(".")))


def registry_checksum(name, target):
    crate = name.lower()
    prefixes = {1: "1", 2: "2", 3: f"3/{crate[0]}"}
    prefix = prefixes.get(len(crate), f"{crate[:2]}/{crate[2:4]}")
    with urlopen(f"https://index.crates.io/{prefix}/{crate}", timeout=15) as response:
        if response.url != f"https://index.crates.io/{prefix}/{crate}":
            raise ValueError("unexpected registry URL")
        data = response.read(4 * 1024 * 1024 + 1)
    if len(data) > 4 * 1024 * 1024:
        raise ValueError("oversized registry response")
    for line in data.splitlines():
        version = json.loads(line)
        if version["vers"] == target and version["yanked"] is False:
            return version["cksum"]
    return None


def candidate(item, packages):
    if not isinstance(item, dict) or item.get("pkg_type") not in {"rust-crate", "rust"} or item.get("platforms") != ["orb-software"]:
        return None
    name, target, current = item.get("package"), item.get("target_version"), item.get("current_versions")
    if not (isinstance(name, str) and NAME.fullmatch(name) and isinstance(target, str) and VERSION.fullmatch(target)
            and isinstance(current, list) and 0 < len(current) <= 8
            and all(isinstance(v, str) and VERSION.fullmatch(v) and semver(v) < semver(target) for v in current)):
        return None
    if not set(current) <= versions(packages, name):
        return None
    # Cargo's name@version selector must identify the crates.io entry uniquely.
    if any(sum(row["name"] == name and row["version"] == version for row in packages) != 1 for version in current):
        return None
    advisories = sorted({row["id"] for row in item.get("cves", [])
                         if isinstance(row, dict) and isinstance(row.get("id"), str) and ADVISORY.fullmatch(row["id"])
                         and isinstance(row.get("fixes"), list) and target in row["fixes"]})
    if not advisories:
        return None
    return name, target, sorted(set(current), key=semver), advisories


def run_update(lock, packages, name, target, current, checksum):
    try:
        for version in current:
            if version not in versions(lock_packages(lock.read_bytes()), name):
                continue
            subprocess.run(["cargo", "update", "--package", f"{name}@{version}", "--precise", target],
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=100, check=True)
        changed = lock_packages(lock.read_bytes())
        if set(current) & versions(changed, name):
            return False
        if {package["source"] for package in packages if package.get("source", "").startswith("git+")} != {
            package["source"] for package in changed if package.get("source", "").startswith("git+")
        }:
            return False
        return any(package["name"] == name and package["version"] == target
                   and package.get("source") == CRATES_IO and package.get("checksum") == checksum for package in changed)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
        return False


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--queue", type=Path, required=True)
    parser.add_argument("--blocked", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.queue.stat().st_size > 20 * 1024 * 1024:
        raise ValueError("oversized vulnerability queue")
    queue = json.loads(args.queue.read_text())
    blocked = set(args.blocked.read_text().splitlines())
    lock = Path("Cargo.lock")
    original = lock.read_bytes()
    packages = lock_packages(original)
    attempts = 0
    for item in queue["items"]:
        selected = candidate(item, packages)
        if not selected:
            continue
        name, target, current, advisories = selected
        branch = f"security/cargo-bump/{name}/{'_'.join(current)}-to-{target}"
        if branch in blocked:
            continue
        attempts += 1
        if attempts > MAX_ATTEMPTS:
            break
        verified = False
        try:
            checksum = registry_checksum(name, target)
            if checksum:
                verified = run_update(lock, packages, name, target, current, checksum)
        except (OSError, ValueError):
            verified = False
        finally:
            if not verified:
                lock.write_bytes(original)
        if not verified:
            print(f"Skipping {name} {target}; Cargo could not verify a lockfile-only bump.")
            continue
        args.output.mkdir()
        (args.output / "pr.json").write_text(json.dumps({
            "branch": branch, "title": f"fix(deps): bump {name} to {target}",
        }))
        (args.output / "body.md").write_text(
            f"Updates `{name}` from `{', '.join(current)}` to `{target}` in Cargo.lock.\n\n"
            f"Targeted advisories: {', '.join(advisories)}.\n"
        )
        (args.output / "Cargo.lock").write_bytes(lock.read_bytes())
        print(f"Prepared {name} {target} for review.")
        return
    print("No compatible, unreviewed Cargo security updates found.")


if __name__ == "__main__":
    main()
