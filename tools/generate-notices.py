#!/usr/bin/env python3
"""Generate a reproducible third-party notices report from lockfiles and manifests.

Reads (offline only — zero network requests):
  - src-tauri/Cargo.toml & src-tauri/Cargo.lock (enriched with SPDX license from local CARGO_HOME cache when present)
  - package-lock.json (npm lockfile v2/v3)
  - src-tauri/resources/{engine,openings,ocr}/manifest.json
  - public/ocr/ (staged tesseract.js / tesseract.js-core offline worker & WASM core files)
  - src/assets/cburnett/ATTRIBUTION.md
  - src-tauri/resources/licenses/

Does not modify THIRD_PARTY_NOTICES.md unless explicitly passed via --output.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
import tomllib
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

FLAG_KEYWORDS = (
    "AGPL",
    "SSPL",
    "BUSL",
    "BSL-1.1",
    "GPL-2.0-ONLY",
    "GPL-3.0-ONLY",
    "CC-BY-NC",
    "UNLICENSED",
    "PROPRIETARY",
)

# Dual-license expressions like "MIT OR GPL-2.0-only" are usually compatible via the permissive arm,
# so only flag strong-review items when UNKNOWN or matching a copyleft/restricted token.


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def find_cargo_registry_dirs() -> list[Path]:
    candidates: list[Path] = []
    cargo_home = os.environ.get("CARGO_HOME")
    if cargo_home:
        candidates.append(Path(cargo_home) / "registry" / "src")
    candidates.append(Path("/opt/cargo/registry/src"))
    candidates.append(Path.home() / ".cargo" / "registry" / "src")

    dirs: list[Path] = []
    seen: set[Path] = set()
    for base in candidates:
        if not base.is_dir():
            continue
        for child in sorted(base.iterdir()):
            if child.is_dir() and child not in seen:
                seen.add(child)
                dirs.append(child)
    return dirs


def lookup_crate_metadata(
    name: str,
    version: str,
    registry_dirs: list[Path],
) -> tuple[str, str]:
    folder_name = f"{name}-{version}"
    for reg_dir in registry_dirs:
        cargo_toml = reg_dir / folder_name / "Cargo.toml"
        if not cargo_toml.is_file():
            continue
        try:
            data = tomllib.loads(cargo_toml.read_text(encoding="utf-8"))
        except Exception as exc:  # noqa: BLE001
            return (f"PARSE_ERROR ({exc})", str(cargo_toml))
        pkg = data.get("package", {})
        if isinstance(pkg, dict):
            lic = pkg.get("license")
            lic_file = pkg.get("license-file")
            repo = pkg.get("repository") or pkg.get("homepage") or ""
            if isinstance(lic, str) and lic.strip():
                return (lic.strip(), str(repo))
            if isinstance(lic, dict) and lic.get("workspace") is True:
                return ("UNKNOWN (workspace-inherited license)", str(repo))
            if isinstance(lic_file, str) and lic_file.strip():
                return (f"FILE:{lic_file.strip()}", str(repo))
            if isinstance(lic_file, dict) and lic_file.get("workspace") is True:
                return ("UNKNOWN (workspace-inherited license-file)", str(repo))
            return ("UNSPECIFIED", str(repo))
    return ("UNKNOWN (not in local cargo cache)", "")


def _record_direct_deps(sec: object, direct_specs: dict[str, set[str]]) -> None:
    if not isinstance(sec, dict):
        return
    for dep_key, dep_val in sec.items():
        pkg_name = dep_key
        version_req = ""
        if isinstance(dep_val, str):
            version_req = dep_val.strip()
        elif isinstance(dep_val, dict):
            renamed = dep_val.get("package")
            if isinstance(renamed, str) and renamed.strip():
                pkg_name = renamed.strip()
            raw_ver = dep_val.get("version")
            if isinstance(raw_ver, str):
                version_req = raw_ver.strip()
        pinned = version_req[1:].strip() if version_req.startswith("=") else ""
        # Empty string means match any version of pkg_name.
        direct_specs.setdefault(pkg_name, set()).add(pinned)


def _is_direct_crate(name: str, version: str, direct_specs: dict[str, set[str]]) -> bool:
    specs = direct_specs.get(name)
    if not specs:
        return False
    return "" in specs or version in specs


def load_rust_crates(repo_root: Path) -> tuple[list[dict[str, str]], list[str]]:
    lock_path = repo_root / "src-tauri" / "Cargo.lock"
    if not lock_path.is_file():
        raise FileNotFoundError(f"Missing Cargo.lock: {lock_path}")

    data = tomllib.loads(lock_path.read_text(encoding="utf-8"))
    registry_dirs = find_cargo_registry_dirs()
    cargo_toml_path = repo_root / "src-tauri" / "Cargo.toml"
    direct_specs: dict[str, set[str]] = {}
    if cargo_toml_path.is_file():
        root_manifest = tomllib.loads(cargo_toml_path.read_text(encoding="utf-8"))
        for section in ("dependencies", "dev-dependencies", "build-dependencies"):
            _record_direct_deps(root_manifest.get(section), direct_specs)
        targets = root_manifest.get("target", {})
        if isinstance(targets, dict):
            for target_cfg in targets.values():
                if not isinstance(target_cfg, dict):
                    continue
                for section in ("dependencies", "dev-dependencies", "build-dependencies"):
                    _record_direct_deps(target_cfg.get(section), direct_specs)

    crates: list[dict[str, str]] = []
    for pkg in data.get("package", []):
        if not isinstance(pkg, dict):
            continue
        name = str(pkg.get("name", ""))
        version = str(pkg.get("version", ""))
        source = str(pkg.get("source", ""))
        if not source:
            # Local workspace crate (e.g. chesslab itself)
            continue
        lic, repo = lookup_crate_metadata(name, version, registry_dirs)
        crates.append(
            {
                "name": name,
                "version": version,
                "license": lic,
                "scope": "direct" if _is_direct_crate(name, version, direct_specs) else "transitive",
                "repository": repo,
            }
        )

    crates.sort(key=lambda item: (item["name"].lower(), item["version"]))
    return crates, [str(p) for p in registry_dirs]


def normalize_npm_license(pkg_entry: dict[str, object]) -> str:
    lic = pkg_entry.get("license")
    if isinstance(lic, str) and lic.strip():
        return lic.strip()
    licenses = pkg_entry.get("licenses")
    if isinstance(licenses, list):
        names = [str(item.get("type", "")).strip() for item in licenses if isinstance(item, dict)]
        names = [n for n in names if n]
        if names:
            return " OR ".join(names)
    return "UNKNOWN"


def load_npm_packages(repo_root: Path) -> list[dict[str, str]]:
    lock_path = repo_root / "package-lock.json"
    if not lock_path.is_file():
        raise FileNotFoundError(f"Missing package-lock.json: {lock_path}")

    data = json.loads(lock_path.read_text(encoding="utf-8"))
    packages = data.get("packages")
    if not isinstance(packages, dict):
        raise ValueError("Unsupported package-lock.json format: missing 'packages' map (requires lockfile v2/v3)")

    root_entry = packages.get("", {})
    direct_deps: set[str] = set()
    direct_dev: set[str] = set()
    if isinstance(root_entry, dict):
        deps = root_entry.get("dependencies", {})
        dev_deps = root_entry.get("devDependencies", {})
        if isinstance(deps, dict):
            direct_deps.update(deps.keys())
        if isinstance(dev_deps, dict):
            direct_dev.update(dev_deps.keys())

    entries: list[dict[str, str]] = []
    for rel_path, pkg in packages.items():
        if rel_path == "" or not isinstance(pkg, dict):
            continue
        if pkg.get("link") is True:
            continue
        # Strip nested node_modules prefixes cleanly while preserving disambiguating path if nested.
        parts = rel_path.split("node_modules/")
        pkg_name = str(pkg.get("name") or parts[-1])
        version = str(pkg.get("version", "UNKNOWN"))
        lic = normalize_npm_license(pkg)
        is_dev = bool(pkg.get("dev", False))
        is_direct = (rel_path == f"node_modules/{pkg_name}") and (
            pkg_name in direct_deps or pkg_name in direct_dev
        )
        scope = "direct-prod" if pkg_name in direct_deps and is_direct else (
            "direct-dev" if pkg_name in direct_dev and is_direct else (
                "transitive-dev" if is_dev else "transitive-prod"
            )
        )
        entries.append(
            {
                "name": pkg_name,
                "path": rel_path,
                "version": version,
                "license": lic,
                "scope": scope,
            }
        )

    entries.sort(key=lambda item: (item["name"].lower(), item["version"], item["path"]))
    return entries


def needs_review(license_expr: str) -> bool:
    upper = license_expr.upper()
    if upper.startswith(("UNKNOWN", "UNSPECIFIED", "PARSE_ERROR", "FILE:")):
        return True
    if any(tok in upper for tok in FLAG_KEYWORDS):
        return True
    # Check standalone GPL-2.0 (without -or-later)
    if re.search(r"GPL-2\.0(?![-+]|-OR-LATER)", upper):
        return True
    return False


def _extract_worker_license_summaries(path: Path) -> list[str]:
    """Extract compact one-line notices from webpack/terser *.LICENSE.txt comment blocks."""
    raw = path.read_text(encoding="utf-8", errors="replace")
    blocks = re.findall(r"/\*+\*?!?(.*?)\*/", raw, flags=re.DOTALL)
    summaries: list[str] = []
    for block in blocks:
        cleaned = " ".join(
            re.sub(r"^\s*\*\s?", "", line).strip()
            for line in block.splitlines()
            if re.sub(r"^\s*\*\s?", "", line).strip()
        )
        if cleaned:
            summaries.append(cleaned)
    return summaries


def format_public_ocr_section(
    repo_root: Path,
    npm_pkgs: list[dict[str, str]],
) -> tuple[list[str], int]:
    ocr_dir = repo_root / "public" / "ocr"
    if not ocr_dir.is_dir():
        return [], 0

    staged = sorted(
        p for p in ocr_dir.iterdir() if p.is_file() and p.name != ".gitkeep"
    )
    if not staged:
        return [], 0

    npm_by_name: dict[str, list[dict[str, str]]] = {}
    for pkg in npm_pkgs:
        npm_by_name.setdefault(pkg["name"], []).append(pkg)

    pkg_notes: list[str] = []
    for pkg_name in ("tesseract.js", "tesseract.js-core"):
        matches = npm_by_name.get(pkg_name, [])
        if matches:
            desc = ", ".join(f"`{m['name']}@{m['version']}` (`{m['license']}`)" for m in matches)
            pkg_notes.append(desc)
        else:
            pkg_notes.append(f"`{pkg_name}` (`UNKNOWN — not found in package-lock.json`)")

    lines: list[str] = [
        f"- **Offline Tesseract OCR Runtime (`public/ocr/`, {len(staged)} files)** — "
        + "; ".join(pkg_notes)
    ]

    lic_dir = repo_root / "src-tauri" / "resources" / "licenses"
    apache_copy = lic_dir / "tesseract-Apache-2.0.txt"
    if apache_copy.is_file():
        lines.append(
            f"  - Full Apache-2.0 text: `src-tauri/resources/licenses/tesseract-Apache-2.0.txt` "
            f"(SHA-256 `{sha256_file(apache_copy)}`)"
        )

    worker_lic = ocr_dir / "worker.min.js.LICENSE.txt"
    if worker_lic.is_file():
        worker_sha = sha256_file(worker_lic)
        mirror = lic_dir / "tesseract-worker.min.js.LICENSE.txt"
        if mirror.is_file():
            mirror_sha = sha256_file(mirror)
            status = "matches" if mirror_sha == worker_sha else f"MISMATCH (`{mirror_sha}`)"
            lines.append(
                f"  - Worker embedded notices: `public/ocr/worker.min.js.LICENSE.txt` "
                f"(SHA-256 `{worker_sha}`; `src-tauri/resources/licenses/tesseract-worker.min.js.LICENSE.txt` {status})"
            )
        else:
            lines.append(
                f"  - Worker embedded notices: `public/ocr/worker.min.js.LICENSE.txt` "
                f"(SHA-256 `{worker_sha}`; MISSING copy in `src-tauri/resources/licenses/`)"
            )
        for notice in _extract_worker_license_summaries(worker_lic):
            lines.append(f"    - {notice}")

    for path in staged:
        lines.append(
            f"  - `{path.name}` (`{path.stat().st_size}` B, SHA-256 `{sha256_file(path)}`)"
        )

    return lines, len(staged)


def format_asset_section(
    repo_root: Path,
    npm_pkgs: list[dict[str, str]],
) -> tuple[list[str], int]:
    lines: list[str] = ["## 1. Bundled Resources & Non-Package Assets", ""]
    resources = repo_root / "src-tauri" / "resources"

    engine_manifest = resources / "engine" / "manifest.json"
    if engine_manifest.is_file():
        eng = json.loads(engine_manifest.read_text(encoding="utf-8"))
        lines.append(
            f"- **{eng.get('engine', 'Engine')} {eng.get('version', '')}** "
            f"(`{eng.get('id_name', '')}`) — `{eng.get('license', 'UNKNOWN')}`"
        )
        src = eng.get("source_archive") or {}
        if isinstance(src, dict) and src.get("url"):
            lines.append(
                f"  - Source archive: `{src['url']}` "
                f"(`{src.get('bytes')}` B, SHA-256 `{src.get('sha256')}`, "
                f"`includes_nnue={src.get('includes_nnue')}`)"
            )
        nnue = eng.get("embedded_nnue") or {}
        if isinstance(nnue, dict) and nnue.get("filename"):
            lines.append(
                f"  - Embedded NNUE: `{nnue['filename']}` "
                f"(URL: `{nnue.get('standalone_url')}`, SHA-256: `{nnue.get('sha256')}`)"
            )
        for target_name, meta in sorted((eng.get("binaries") or {}).items()):
            archive_detail = ""
            if meta.get("archive_sha256"):
                archive_detail = f", archive SHA-256 `{meta.get('archive_sha256')}`"
            lines.append(
                f"  - Binary `{target_name}` (`{meta.get('binary_filename')}`): "
                f"binary SHA-256 `{meta.get('binary_sha256')}`{archive_detail}"
            )

    openings_manifest = resources / "openings" / "manifest.json"
    if openings_manifest.is_file():
        op = json.loads(openings_manifest.read_text(encoding="utf-8"))
        lines.append(
            f"- **`{op.get('dataset', 'openings')}`** — `{op.get('license', 'UNKNOWN')}` "
            f"(commit `{op.get('commit')}`, `{op.get('total_entries')}` entries / "
            f"`{op.get('total_tsv_lines')}` lines)"
        )
        lines.append(f"  - Source: {op.get('source_url')}")

    ocr_manifest = resources / "ocr" / "manifest.json"
    if ocr_manifest.is_file():
        ocr = json.loads(ocr_manifest.read_text(encoding="utf-8"))
        lines.append(
            f"- **`{ocr.get('dataset', 'ocr')}`** — `{ocr.get('license', 'UNKNOWN')}` "
            f"(commit `{ocr.get('commit')}`)"
        )
        for fname, meta in sorted((ocr.get("files") or {}).items()):
            lines.append(
                f"  - `{fname}` (`{meta.get('bytes')}` B, SHA-256 `{meta.get('sha256')}`, "
                f"`gitignored={meta.get('gitignored', False)}`)"
            )

    public_ocr_lines, public_ocr_count = format_public_ocr_section(repo_root, npm_pkgs)
    lines.extend(public_ocr_lines)

    attr_path = repo_root / "src" / "assets" / "cburnett" / "ATTRIBUTION.md"
    if attr_path.is_file():
        lines.append(
            "- **`cburnett` Chess Piece SVGs (12/12)** — Colin M.L. Burnett (`Cburnett`), "
            "Wikimedia Commons (`{{self|GFDL|migration=relicense|BSD|GPL}}`; API `CC BY-SA 3.0`). "
            "CHESSLAB elects GPL/BSD with attribution."
        )
        lines.append(
            f"  - Attribution file: `src/assets/cburnett/ATTRIBUTION.md` "
            f"(SHA-256 `{sha256_file(attr_path)}`)"
        )

    lic_dir = resources / "licenses"
    if lic_dir.is_dir():
        lines.append("")
        lines.append("### Bundled Licence Files (`src-tauri/resources/licenses/`)")
        lines.append("")
        lines.append("| File | Bytes | SHA-256 |")
        lines.append("|---|---:|---|")
        for path in sorted(p for p in lic_dir.iterdir() if p.is_file() and p.name != ".gitkeep"):
            lines.append(f"| `{path.name}` | {path.stat().st_size} | `{sha256_file(path)}` |")

    lines.append("")
    return lines, public_ocr_count


def _build_report(repo_root: Path, include_date: bool) -> tuple[str, dict[str, int]]:
    crates, registry_dirs = load_rust_crates(repo_root)
    npm_pkgs = load_npm_packages(repo_root)

    rust_counts = Counter(c["license"] for c in crates)
    npm_counts = Counter(p["license"] for p in npm_pkgs)

    flagged_rust = [c for c in crates if needs_review(c["license"])]
    flagged_npm = [p for p in npm_pkgs if needs_review(p["license"])]
    unknown_rust = [c for c in crates if c["license"].upper().startswith("UNKNOWN")]
    unknown_npm = [p for p in npm_pkgs if p["license"].upper().startswith("UNKNOWN")]
    direct_rust = sum(1 for c in crates if c["scope"] == "direct")
    npm_scopes = Counter(p["scope"] for p in npm_pkgs)

    lines: list[str] = [
        "# Third-Party Notices (Generated Report)",
        "",
        "CHESSLAB is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**.",
        "",
    ]
    if include_date:
        ts = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        lines.append(f"Generated: `{ts}`")
    lines.extend(
        [
            "Generator: `tools/generate-notices.py` (offline lockfile + manifest scan; "
            "review manually before any release build).",
            f"Cargo cache directories inspected: `{len(registry_dirs)}`",
            "",
        ]
    )

    asset_lines, public_ocr_count = format_asset_section(repo_root, npm_pkgs)
    lines.extend(asset_lines)

    lines.extend(
        [
            "## 2. Inventory Summary & Licence Review Flags",
            "",
            "| Category | Total | Scope Breakdown | `UNKNOWN` | Flagged |",
            "|---|---:|---|---:|---:|",
            f"| Rust crates (`src-tauri/Cargo.lock`) | {len(crates)} | "
            f"{direct_rust} direct, {len(crates) - direct_rust} transitive | "
            f"{len(unknown_rust)} | {len(flagged_rust)} |",
            f"| npm packages (`package-lock.json`) | {len(npm_pkgs)} | "
            f"{npm_scopes['direct-prod']} direct-prod, {npm_scopes['direct-dev']} direct-dev, "
            f"{npm_scopes['transitive-prod']} transitive-prod, {npm_scopes['transitive-dev']} transitive-dev | "
            f"{len(unknown_npm)} | {len(flagged_npm)} |",
            f"| Staged OCR runtime (`public/ocr/`) | {public_ocr_count} | "
            f"files excl. `.gitkeep` (`tesseract.js` / `tesseract.js-core`) | 0 | 0 |",
            "",
        ]
    )
    if not flagged_rust and not flagged_npm:
        lines.append("No `UNKNOWN`, `UNLICENSED`, `AGPL`, `GPL-2.0-only`, `GPL-3.0-only`, or restricted licence tokens flagged.")
    else:
        lines.append(
            f"Flagged entries for manual review: **{len(flagged_rust)}** Rust crate(s), "
            f"**{len(flagged_npm)}** npm package(s)."
        )
        lines.append("")
        for item in flagged_rust:
            lines.append(f"- [Rust] `{item['name']} {item['version']}` ({item['scope']}): `{item['license']}`")
        for item in flagged_npm:
            lines.append(f"- [npm] `{item['name']} {item['version']}` ({item['scope']}): `{item['license']}`")
    lines.append("")

    lines.extend(
        [
            f"## 3. Rust Crates (`src-tauri/Cargo.lock`, {len(crates)} crates)",
            "",
            "### Licence Summary (Rust)",
            "",
            "| Licence Expression | Count |",
            "|---|---:|",
        ]
    )
    for lic, count in sorted(rust_counts.items(), key=lambda kv: (-kv[1], kv[0])):
        lines.append(f"| `{lic}` | {count} |")

    lines.extend(
        [
            "",
            "### Full Rust Crate Inventory",
            "",
            "| Crate | Version | Scope | Licence |",
            "|---|---|---|---|",
        ]
    )
    for c in crates:
        lines.append(f"| `{c['name']}` | `{c['version']}` | {c['scope']} | `{c['license']}` |")

    lines.extend(
        [
            "",
            f"## 4. npm Packages (`package-lock.json`, {len(npm_pkgs)} packages)",
            "",
            "### Licence Summary (npm)",
            "",
            "| Licence Expression | Count |",
            "|---|---:|",
        ]
    )
    for lic, count in sorted(npm_counts.items(), key=lambda kv: (-kv[1], kv[0])):
        lines.append(f"| `{lic}` | {count} |")

    lines.extend(
        [
            "",
            "### Full npm Package Inventory",
            "",
            "| Package | Version | Scope | Licence |",
            "|---|---|---|---|",
        ]
    )
    for p in npm_pkgs:
        lines.append(f"| `{p['name']}` | `{p['version']}` | {p['scope']} | `{p['license']}` |")

    lines.append("")
    stats = {
        "rust_total": len(crates),
        "rust_direct": direct_rust,
        "rust_unknown": len(unknown_rust),
        "rust_flagged": len(flagged_rust),
        "npm_total": len(npm_pkgs),
        "npm_unknown": len(unknown_npm),
        "npm_flagged": len(flagged_npm),
        "public_ocr_files": public_ocr_count,
    }
    return "\n".join(lines), stats


def generate_markdown(repo_root: Path, include_date: bool) -> str:
    report, _stats = _build_report(repo_root, include_date=include_date)
    return report


def parse_args() -> argparse.Namespace:
    default_root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(
        description="Generate a reproducible third-party notices markdown report."
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=default_root,
        help="Path to CHESSLAB repository root (default: parent of tools/).",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=None,
        help="Output markdown file path (omit to write to stdout).",
    )
    parser.add_argument(
        "--include-date",
        action="store_true",
        help="Include UTC generation timestamp (omitted by default for reproducible diffs).",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    repo_root = args.repo_root.resolve()
    try:
        report, stats = _build_report(repo_root, include_date=args.include_date)
    except Exception as exc:  # noqa: BLE001
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1

    if args.output is not None:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(report, encoding="utf-8")
        print(
            f"Wrote {len(report)} bytes to {args.output} "
            f"(rust={stats['rust_total']} [direct={stats['rust_direct']}, unknown={stats['rust_unknown']}, flagged={stats['rust_flagged']}], "
            f"npm={stats['npm_total']} [unknown={stats['npm_unknown']}, flagged={stats['npm_flagged']}], "
            f"public_ocr_files={stats['public_ocr_files']})"
        )
    else:
        sys.stdout.write(report)
    return 0


if __name__ == "__main__":
    sys.exit(main())
