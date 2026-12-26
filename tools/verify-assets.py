#!/usr/bin/env python3
"""Verify SHA-256 hashes and provenance for CHESSLAB offline assets.

Checks:
  - src-tauri/resources/engine/manifest.json
  - src-tauri/resources/openings/manifest.json
  - src-tauri/resources/ocr/manifest.json
  - src/assets/cburnett/ATTRIBUTION.md (all 12 Wikimedia Commons SVGs)
  - Matching licence copies in src-tauri/resources/licenses/ (when present)

Exits 0 if all required checks pass, 1 otherwise.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

EXPECTED_CBURNETT_FILES = {
    f"{color}{piece}.svg" for color in ("w", "b") for piece in ("K", "Q", "R", "B", "N", "P")
}

TABLE_ROW_RE = re.compile(
    r"^\|\s*`([wb][KQRBNP])`\s*"
    r"\|\s*`([^`]+\.svg)`\s*"
    r"\|\s*\[[^\]]+\]\((https://[^)]+)\)\s*"
    r"\|\s*([^|]+?)\s*"
    r"\|\s*([^|]+?)\s*"
    r"\|\s*(\d+)\s*"
    r"\|\s*`([0-9a-f]{64})`\s*\|$"
)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


class Reporter:
    def __init__(self) -> None:
        self.passed = 0
        self.skipped = 0
        self.failed = 0

    def ok(self, label: str, detail: str = "") -> None:
        self.passed += 1
        suffix = f" ({detail})" if detail else ""
        print(f"PASS  {label}{suffix}")

    def skip(self, label: str, detail: str = "") -> None:
        self.skipped += 1
        suffix = f" ({detail})" if detail else ""
        print(f"SKIP  {label}{suffix}")

    def fail(self, label: str, detail: str) -> None:
        self.failed += 1
        print(f"FAIL  {label}: {detail}")


def verify_file_digest(
    rep: Reporter,
    label: str,
    path: Path,
    expected_sha256: str,
    expected_bytes: int | None = None,
    allow_missing: bool = False,
    missing_reason: str = "not present",
) -> None:
    if not path.is_file():
        if allow_missing:
            rep.skip(label, missing_reason)
        else:
            rep.fail(label, f"missing file: {path}")
        return

    actual_bytes = path.stat().st_size
    if expected_bytes is not None and actual_bytes != expected_bytes:
        rep.fail(label, f"size mismatch: expected {expected_bytes} B, got {actual_bytes} B")
        return

    actual_sha = sha256_file(path)
    if actual_sha != expected_sha256.lower():
        rep.fail(label, f"SHA-256 mismatch: expected {expected_sha256}, got {actual_sha}")
        return

    rep.ok(label, f"{actual_bytes} B, sha256={actual_sha[:12]}...")


def verify_engine_manifest(
    rep: Reporter,
    repo_root: Path,
    allow_missing_gitignored: bool,
) -> None:
    engine_dir = repo_root / "src-tauri" / "resources" / "engine"
    manifest_path = engine_dir / "manifest.json"
    if not manifest_path.is_file():
        rep.fail("engine/manifest.json", f"missing manifest: {manifest_path}")
        return

    data = json.loads(manifest_path.read_text(encoding="utf-8"))
    binaries = data.get("binaries", {})
    if not isinstance(binaries, dict) or not binaries:
        rep.fail("engine/manifest.json", "no 'binaries' entries found")
        return

    verified_any_binary = False
    for target_name, entry in sorted(binaries.items()):
        filename = entry.get("binary_filename")
        expected_sha = entry.get("binary_sha256")
        expected_bytes = entry.get("binary_bytes")
        label = f"engine/{filename or target_name}"

        if not filename:
            rep.fail(label, "missing binary_filename in manifest")
            continue

        binary_path = engine_dir / filename
        if not expected_sha or str(expected_sha).upper() == "UNVERIFIED":
            if binary_path.is_file():
                rep.fail(label, "file exists locally but manifest binary_sha256 is UNVERIFIED")
            else:
                rep.skip(label, f"target={target_name}, hash UNVERIFIED and file absent")
            continue

        if not binary_path.is_file():
            # Cross-platform target binaries are gitignored and typically staged per OS.
            rep.skip(label, f"target={target_name} absent locally")
            continue

        verified_any_binary = True
        verify_file_digest(rep, label, binary_path, expected_sha, expected_bytes)

    src_archive = data.get("source_archive") or {}
    if isinstance(src_archive, dict) and src_archive.get("url") and src_archive.get("sha256"):
        archive_name = src_archive["url"].rstrip("/").split("/")[-1]
        archive_path = engine_dir / archive_name
        if archive_path.is_file():
            verify_file_digest(
                rep,
                f"engine/{archive_name}",
                archive_path,
                src_archive["sha256"],
                src_archive.get("bytes"),
            )
        else:
            rep.skip(f"engine/{archive_name}", "source archive not staged in resources/engine")

    if not verified_any_binary and not allow_missing_gitignored:
        rep.skip("engine/*", "no platform engine binary present locally")


def verify_generic_manifest(
    rep: Reporter,
    repo_root: Path,
    rel_dir: str,
    allow_missing_gitignored: bool,
) -> None:
    asset_dir = repo_root / rel_dir
    manifest_path = asset_dir / "manifest.json"
    label_prefix = Path(rel_dir).name
    if not manifest_path.is_file():
        rep.fail(f"{label_prefix}/manifest.json", f"missing manifest: {manifest_path}")
        return

    data = json.loads(manifest_path.read_text(encoding="utf-8"))
    files = data.get("files")
    if not isinstance(files, dict) or not files:
        rep.fail(f"{label_prefix}/manifest.json", "no 'files' map found")
        return

    for filename, meta in sorted(files.items()):
        label = f"{label_prefix}/{filename}"
        expected_sha = meta.get("sha256")
        expected_bytes = meta.get("bytes")
        gitignored = bool(meta.get("gitignored", False))
        if not expected_sha or not re.fullmatch(r"[0-9a-fA-F]{64}", str(expected_sha)):
            rep.fail(label, f"invalid or missing sha256 in manifest: {expected_sha!r}")
            continue
        verify_file_digest(
            rep,
            label,
            asset_dir / filename,
            str(expected_sha),
            expected_bytes if isinstance(expected_bytes, int) else None,
            allow_missing=(allow_missing_gitignored and gitignored),
            missing_reason="gitignored binary absent (--allow-missing-gitignored)",
        )


def verify_cburnett(rep: Reporter, repo_root: Path) -> None:
    cb_dir = repo_root / "src" / "assets" / "cburnett"
    attr_path = cb_dir / "ATTRIBUTION.md"
    if not attr_path.is_file():
        rep.fail("cburnett/ATTRIBUTION.md", f"missing attribution file: {attr_path}")
        return

    text = attr_path.read_text(encoding="utf-8")
    parsed: dict[str, tuple[str, str, int, str]] = {}
    for line in text.splitlines():
        match = TABLE_ROW_RE.match(line.strip())
        if not match:
            continue
        piece_code, filename, url, _artist, _lic, size_str, sha = match.groups()
        if f"{piece_code}.svg" != filename:
            rep.fail(f"cburnett/{filename}", f"piece code {piece_code!r} does not match filename")
            continue
        if not url.startswith("https://commons.wikimedia.org/"):
            rep.fail(
                f"cburnett/{filename}",
                f"provenance URL must be Wikimedia Commons (not lila): {url}",
            )
            continue
        parsed[filename] = (piece_code, url, int(size_str), sha)

    missing_entries = sorted(EXPECTED_CBURNETT_FILES - set(parsed))
    extra_entries = sorted(set(parsed) - EXPECTED_CBURNETT_FILES)
    if missing_entries:
        rep.fail("cburnett/ATTRIBUTION.md", f"missing piece entries: {missing_entries}")
    if extra_entries:
        rep.fail("cburnett/ATTRIBUTION.md", f"unexpected piece entries: {extra_entries}")
    if not missing_entries and not extra_entries:
        rep.ok("cburnett/ATTRIBUTION.md", "12/12 Wikimedia Commons entries verified")

    if cb_dir.is_dir():
        on_disk_svgs = {p.name for p in cb_dir.glob("*.svg")}
        extra_svgs = sorted(on_disk_svgs - EXPECTED_CBURNETT_FILES)
        if extra_svgs:
            rep.fail("cburnett/*.svg", f"unexpected extra SVG files on disk: {extra_svgs}")

    for filename in sorted(parsed):
        _piece, _url, expected_bytes, expected_sha = parsed[filename]
        verify_file_digest(rep, f"cburnett/{filename}", cb_dir / filename, expected_sha, expected_bytes)


def verify_license_mirrors(rep: Reporter, repo_root: Path) -> None:
    lic_dir = repo_root / "src-tauri" / "resources" / "licenses"
    mirrors = [
        (
            "licenses/cburnett-ATTRIBUTION.md",
            lic_dir / "cburnett-ATTRIBUTION.md",
            repo_root / "src" / "assets" / "cburnett" / "ATTRIBUTION.md",
        ),
        (
            "licenses/chess-openings-CC0.txt",
            lic_dir / "chess-openings-CC0.txt",
            repo_root / "src-tauri" / "resources" / "openings" / "COPYING.txt",
        ),
        (
            "licenses/tesseract-Apache-2.0.txt",
            lic_dir / "tesseract-Apache-2.0.txt",
            repo_root / "src-tauri" / "resources" / "ocr" / "LICENSE",
        ),
        (
            "licenses/stockfish-Copying.txt",
            lic_dir / "stockfish-Copying.txt",
            lic_dir / "GPL-3.0.txt",
        ),
    ]
    for label, mirror_path, source_path in mirrors:
        if not mirror_path.is_file():
            rep.fail(label, f"missing licence file: {mirror_path}")
            continue
        if not source_path.is_file():
            rep.skip(label, f"reference file absent: {source_path}")
            continue
        expected_sha = sha256_file(source_path)
        verify_file_digest(rep, label, mirror_path, expected_sha, source_path.stat().st_size)

    for required in ("GPL-3.0.txt", "roboto-OFL-1.1.txt", "stockfish-AUTHORS"):
        path = lic_dir / required
        if path.is_file() and path.stat().st_size > 0:
            rep.ok(f"licenses/{required}", f"{path.stat().st_size} B, sha256={sha256_file(path)[:12]}...")
        else:
            rep.fail(f"licenses/{required}", f"missing or empty licence file: {path}")


def parse_args() -> argparse.Namespace:
    default_root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description="Verify CHESSLAB offline asset SHA-256 hashes.")
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=default_root,
        help="Path to CHESSLAB repository root (default: parent of tools/).",
    )
    parser.add_argument(
        "--allow-missing-gitignored",
        action="store_true",
        help="Skip (do not fail) missing files marked gitignored=true in manifests.",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    repo_root = args.repo_root.resolve()
    rep = Reporter()

    verify_engine_manifest(rep, repo_root, args.allow_missing_gitignored)
    verify_generic_manifest(rep, repo_root, "src-tauri/resources/openings", args.allow_missing_gitignored)
    verify_generic_manifest(rep, repo_root, "src-tauri/resources/ocr", args.allow_missing_gitignored)
    verify_cburnett(rep, repo_root)
    verify_license_mirrors(rep, repo_root)

    print(f"\nSummary: {rep.passed} passed, {rep.skipped} skipped, {rep.failed} failed")
    return 1 if rep.failed else 0


if __name__ == "__main__":
    sys.exit(main())
