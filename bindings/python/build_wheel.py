"""Build a pure Python wheel containing the locked release Wasm module."""

import base64
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
DIST = HERE / "dist"
DEPS = DIST / "deps"
TARGET = "wasm32-unknown-unknown"
CONFIG = tomllib.loads((HERE / "pyproject.toml").read_text(encoding="utf-8"))
PROJECT = CONFIG["project"]
REQUIREMENT, = PROJECT["dependencies"]
HASHES = CONFIG["tool"]["metro-map"]["wasmtime-sha256"]


def compile_wasm():
    subprocess.run([
        "cargo", "--locked", "build", "--release", "--target", TARGET,
        "-p", "auto-metro-map-wasm", "--target-dir", "target",
        "--config", 'profile.release.trim-paths="all"',
        "--config", 'profile.release.strip="symbols"',
    ], cwd=ROOT, check=True)
    wasm = ROOT / "target" / TARGET / "release" / "auto_metro_map_wasm.wasm"
    data = wasm.read_bytes()
    if not data.startswith(b"\0asm\x01\0\0\0"):
        raise ValueError("expected a WebAssembly module")
    return data


def build_wheel(wheel_directory, config_settings=None, metadata_directory=None):
    """PEP 517 entry point. Only the explicit members below are shipped."""
    stem = PROJECT["name"].replace("-", "_") + "-" + PROJECT["version"]
    info = f"{stem}.dist-info"
    metadata = (
        "Metadata-Version: 2.4\n"
        f"Name: {PROJECT['name']}\n"
        f"Version: {PROJECT['version']}\n"
        f"Summary: {PROJECT['description']}\n"
        f"Requires-Python: {PROJECT['requires-python']}\n"
        f"Requires-Dist: {REQUIREMENT}\n"
        f"License-Expression: {PROJECT['license']}\n"
        "License-File: LICENSE\n\n"
    )
    members = {
        "metro_map/__init__.py": (HERE / "metro_map/__init__.py").read_bytes(),
        "metro_map/metro.wasm": compile_wasm(),
        f"{info}/METADATA": metadata.encode("utf-8"),
        f"{info}/WHEEL": b"Wheel-Version: 1.0\nRoot-Is-Purelib: true\nTag: py3-none-any\n",
        f"{info}/licenses/LICENSE": (ROOT / "LICENSE").read_bytes(),
    }
    paths = (os.fsencode(ROOT), os.fsencode(Path.home()), b".cargo/registry/", b"registry/src/")
    record = []
    for name, data in members.items():
        if any(marker in data for marker in paths):
            raise ValueError(f"build path in {name}")
        digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=")
        record.append(f"{name},sha256={digest.decode('ascii')},{len(data)}\n")
    record.append(f"{info}/RECORD,,\n")
    members[f"{info}/RECORD"] = "".join(record).encode("utf-8")

    path = Path(wheel_directory) / f"{stem}-py3-none-any.whl"
    path.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(path, "w") as wheel:
        for name, data in members.items():
            # Fixed timestamps and permissions, independent of the checkout.
            entry = ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            wheel.writestr(entry, data, compress_type=ZIP_DEFLATED)
    return path.name


def dependency_wheel():
    """Reject unpinned downloads before passing anything to the installer."""
    prefix = REQUIREMENT.replace("==", "-") + "-py3-none-"
    wheels = list(DEPS.glob("*.whl"))
    if len(wheels) != 1 or not wheels[0].name.startswith(prefix):
        raise ValueError("expected one pinned Wasmtime wheel in dist/deps")
    wheel = wheels[0]
    platform = wheel.stem.removeprefix(prefix)
    if hashlib.sha256(wheel.read_bytes()).hexdigest() != HASHES.get(platform):
        raise ValueError("Wasmtime wheel does not match the lock in pyproject.toml")
    return wheel


def prefetch():
    if not any(DEPS.glob("*.whl")):
        subprocess.run([
            sys.executable, "-I", "-m", "pip", "--isolated", "--disable-pip-version-check",
            "--no-cache-dir", "download", "--only-binary=:all:", "--no-deps",
            "--dest", DEPS, REQUIREMENT,
        ], check=True)
    return dependency_wheel()


if __name__ == "__main__":
    print("Built", build_wheel(DIST))
    print("Verified", prefetch().name)
