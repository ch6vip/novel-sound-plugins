#!/usr/bin/env python3
"""Build every plugin under plugins/<id>/, package dist/<id>.zip, and update index.json.

Optional Ed25519 signing (for official/publisher badge only; third-party plugins
do not require a signature to install):
    python scripts/build_all.py --sign-key /path/to/ed25519.pem
"""
import argparse
import datetime
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
PLUGINS_DIR = ROOT / "plugins"
DIST_DIR = ROOT / "dist"
REPO_RAW_BASE = "https://raw.githubusercontent.com/ch6vip/novel-sound-plugins/main"


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sign_manifest_ed25519(manifest_bytes: bytes, key_path: pathlib.Path) -> bytes:
    with tempfile.TemporaryDirectory() as td:
        in_path = pathlib.Path(td) / "manifest.json"
        sig_path = pathlib.Path(td) / "manifest.sig"
        in_path.write_bytes(manifest_bytes)
        subprocess.run(
            [
                "openssl",
                "pkeyutl",
                "-sign",
                "-inkey",
                str(key_path),
                "-rawin",
                "-in",
                str(in_path),
                "-out",
                str(sig_path),
            ],
            check=True,
        )
        return sig_path.read_bytes()


def build_plugin(plugin_dir: pathlib.Path, sign_key: pathlib.Path | None) -> dict:
    tpl_path = plugin_dir / "manifest.template.json"
    if not tpl_path.is_file():
        raise RuntimeError(f"Missing manifest.template.json in {plugin_dir}")
    tpl = json.loads(tpl_path.read_text(encoding="utf-8"))
    plugin_id = tpl["id"]
    if plugin_id != plugin_dir.name:
        raise RuntimeError(f"Directory {plugin_dir.name} != manifest id {plugin_id}")

    print(f"Building {plugin_id} ...")
    subprocess.run(
        ["cargo", "build", "--release", "--target", "wasm32-wasip1"],
        cwd=plugin_dir,
        check=True,
    )
    wasm_files = list((plugin_dir / "target" / "wasm32-wasip1" / "release").glob("*.wasm"))
    if not wasm_files:
        raise RuntimeError(f"No .wasm artifact produced for {plugin_id}")
    wasm_bytes = wasm_files[0].read_bytes()
    wasm_sha = sha256_bytes(wasm_bytes)

    tier = tpl.pop("tier", "community")
    manifest = dict(tpl)
    manifest["sha256"] = wasm_sha
    manifest_bytes = (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode("utf-8")

    sig_bytes = sign_manifest_ed25519(manifest_bytes, sign_key) if sign_key else None

    DIST_DIR.mkdir(parents=True, exist_ok=True)
    zip_path = DIST_DIR / f"{plugin_id}.zip"
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zinfo_m = zipfile.ZipInfo("manifest.json", date_time=(2026, 1, 1, 0, 0, 0))
        zf.writestr(zinfo_m, manifest_bytes)
        if sig_bytes is not None:
            zinfo_s = zipfile.ZipInfo("manifest.sig", date_time=(2026, 1, 1, 0, 0, 0))
            zf.writestr(zinfo_s, sig_bytes)
        zinfo_w = zipfile.ZipInfo(manifest["entry"], date_time=(2026, 1, 1, 0, 0, 0))
        zf.writestr(zinfo_w, wasm_bytes)

    zip_bytes = zip_path.read_bytes()
    zip_sha = sha256_bytes(zip_bytes)
    print(f"Packaged {zip_path.name}: {len(zip_bytes)} bytes, sha256={zip_sha}")

    return {
        "id": plugin_id,
        "name": manifest["name"],
        "author": manifest["author"],
        "publisher": manifest.get("publisher", "unsigned"),
        "version": manifest["version"],
        "description": manifest.get("description", ""),
        "apiVersion": manifest["apiVersion"],
        "tier": tier,
        "capabilities": manifest.get("capabilities", []),
        "permissions": manifest.get("permissions", {}),
        "downloadUrl": f"{REPO_RAW_BASE}/dist/{plugin_id}.zip",
        "sha256": zip_sha,
        "size": len(zip_bytes),
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--sign-key",
        default=os.environ.get("FQ_PLUGIN_SIGN_KEY", ""),
        help="Optional Ed25519 private key PEM to attach manifest.sig",
    )
    args = parser.parse_args()
    sign_key = pathlib.Path(args.sign_key) if args.sign_key else None

    entries = []
    for sub in sorted(PLUGINS_DIR.iterdir()):
        if sub.is_dir() and (sub / "Cargo.toml").is_file():
            entries.append(build_plugin(sub, sign_key))
    if not entries:
        raise RuntimeError("No plugins found under plugins/")

    index = {
        "schemaVersion": 1,
        "updatedAt": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "plugins": entries,
    }
    (ROOT / "index.json").write_text(
        json.dumps(index, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"Updated index.json with {len(entries)} plugin(s).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
