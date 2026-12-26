#!/usr/bin/env python3
"""Generate synthetic 2D chess board PNG fixtures + ground-truth FEN JSON labels.

Designed for CHESSLAB Phase 7 screenshot recognition accuracy testing and CNN
training (SPEC Part 8.2 / 8.4). Uses only freely licensed bundled assets
(src/assets/cburnett/ SVGs from Wikimedia Commons) when an SVG rasterizer is
available:
  1. cairosvg (Python package)
  2. rsvg-convert (librsvg CLI)
  3. google-chrome / chromium headless (renders a single 6x2 transparent sprite sheet)
  4. pil-geometric-fallback (explicitly labeled in JSON output if no SVG engine exists)
"""

from __future__ import annotations

import argparse
import io
import json
import math
import random
import re
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

PIECE_ORDER = ("wK", "wQ", "wR", "wB", "wN", "wP", "bK", "bQ", "bR", "bB", "bN", "bP")
FEN_TO_CODE = {
    "K": "wK",
    "Q": "wQ",
    "R": "wR",
    "B": "wB",
    "N": "wN",
    "P": "wP",
    "k": "bK",
    "q": "bQ",
    "r": "bR",
    "b": "bB",
    "n": "bN",
    "p": "bP",
}
FILES = "abcdefgh"
RANKS = "87654321"

THEMES: dict[str, dict[str, tuple[int, int, int]]] = {
    "classic-green": {
        "light": (238, 238, 210),
        "dark": (118, 150, 86),
        "bg": (38, 36, 33),
        "border": (60, 58, 54),
        "highlight": (246, 246, 105),
        "selected": (186, 202, 68),
        "arrow": (21, 120, 27),
        "coord_light": (118, 150, 86),
        "coord_dark": (238, 238, 210),
    },
    "slate-blue": {
        "light": (222, 227, 230),
        "dark": (140, 162, 173),
        "bg": (28, 32, 38),
        "border": (64, 76, 88),
        "highlight": (155, 199, 0),
        "selected": (78, 154, 204),
        "arrow": (224, 120, 24),
        "coord_light": (92, 114, 125),
        "coord_dark": (234, 238, 241),
    },
    "warm-wood": {
        "light": (240, 217, 181),
        "dark": (181, 136, 99),
        "bg": (45, 34, 26),
        "border": (94, 66, 44),
        "highlight": (205, 210, 106),
        "selected": (170, 162, 58),
        "arrow": (0, 128, 128),
        "coord_light": (145, 103, 70),
        "coord_dark": (245, 226, 196),
    },
    "chesslab-dark": {
        "light": (184, 192, 204),
        "dark": (78, 91, 110),
        "bg": (18, 22, 28),
        "border": (44, 52, 66),
        "highlight": (217, 185, 62),
        "selected": (96, 165, 250),
        "arrow": (56, 189, 248),
        "coord_light": (62, 74, 92),
        "coord_dark": (210, 218, 228),
    },
    "muted-gray": {
        "light": (232, 232, 232),
        "dark": (158, 158, 158),
        "bg": (40, 40, 40),
        "border": (96, 96, 96),
        "highlight": (210, 210, 120),
        "selected": (140, 175, 210),
        "arrow": (190, 50, 50),
        "coord_light": (105, 105, 105),
        "coord_dark": (242, 242, 242),
    },
}

DEFAULT_FENS: list[tuple[str, str]] = [
    ("startpos", "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"),
    ("sicilian_najdorf", "rnbqkb1r/1p2pppp/p2p1n2/8/3NP3/2N5/PPP2PPP/R1BQKB1R w KQkq - 0 6"),
    ("ruy_lopez", "r1bqkbnr/1ppp1ppp/p1n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4"),
    ("queens_gambit_declined", "rnbqkb1r/ppp2ppp/4pn2/3p4/2PP4/2N5/PP2PPPP/R1BQKBNR w KQkq - 0 4"),
    ("french_winawer", "rnbqk1nr/pp3ppp/4p3/2pp4/1bPP4/2N5/PP3PPP/R1BQKBNR w KQkq - 2 5"),
    ("lucena_endgame", "1K1k4/1P6/8/8/8/8/r7/2R5 w - - 0 1"),
    ("back_rank_mate", "6k1/5ppp/8/8/8/8/5PPP/3R2K1 b - - 0 1"),
    ("middlegame_tactics", "r2q1rk1/pp2ppbp/2np1np1/2p5/2PP4/2N1PN2/PP2BPPP/R1BQ1RK1 w - - 0 8"),
]

SYSTEM_FONT_CANDIDATES = (
    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
)


@dataclass
class BoardGrid:
    fen: str
    placement: str
    squares: list[list[str | None]]  # [rank_idx 0=8..7=1][file_idx 0=a..7=h]


def parse_fen(fen: str) -> BoardGrid:
    parts = fen.strip().split()
    if not parts:
        raise ValueError("Empty FEN string")
    placement = parts[0]
    rank_strs = placement.split("/")
    if len(rank_strs) != 8:
        raise ValueError(f"FEN placement must have 8 ranks, got {len(rank_strs)}: {fen!r}")

    squares: list[list[str | None]] = []
    for r_idx, rank_str in enumerate(rank_strs):
        row: list[str | None] = []
        for ch in rank_str:
            if ch.isdigit():
                count = int(ch)
                if not (1 <= count <= 8):
                    raise ValueError(f"Invalid empty-square digit {ch!r} in rank {8 - r_idx}")
                row.extend([None] * count)
            elif ch in FEN_TO_CODE:
                row.append(FEN_TO_CODE[ch])
            else:
                raise ValueError(f"Invalid FEN piece character {ch!r} in {fen!r}")
        if len(row) != 8:
            raise ValueError(f"FEN rank {8 - r_idx} has {len(row)} squares (expected 8): {rank_str!r}")
        squares.append(row)

    return BoardGrid(fen=fen.strip(), placement=placement, squares=squares)


def ensure_svg_viewbox(svg_text: str) -> str:
    # Wikimedia Commons cburnett SVGs specify width="45" height="45" without viewBox.
    if re.search(r"\bviewBox\s*=", svg_text, flags=re.IGNORECASE):
        return svg_text
    return re.sub(r"<svg\b", '<svg viewBox="0 0 45 45"', svg_text, count=1)


def find_chrome_binary() -> str | None:
    for name in ("google-chrome", "chromium", "chromium-browser"):
        found = shutil.which(name)
        if found:
            return found
    return None


def load_coord_font(pixel_size: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    for candidate in SYSTEM_FONT_CANDIDATES:
        if Path(candidate).is_file():
            return ImageFont.truetype(candidate, size=pixel_size)
    return ImageFont.load_default()


def render_sprites_cairosvg(svg_dir: Path, sprite_size: int) -> dict[str, Image.Image]:
    import cairosvg  # type: ignore[import-not-found]

    sprites: dict[str, Image.Image] = {}
    for code in PIECE_ORDER:
        svg_text = ensure_svg_viewbox((svg_dir / f"{code}.svg").read_text(encoding="utf-8"))
        png_bytes = cairosvg.svg2png(
            bytestring=svg_text.encode("utf-8"),
            output_width=sprite_size,
            output_height=sprite_size,
        )
        sprites[code] = Image.open(io.BytesIO(png_bytes)).convert("RGBA")
    return sprites


def render_sprites_rsvg(rsvg_bin: str, svg_dir: Path, sprite_size: int) -> dict[str, Image.Image]:
    sprites: dict[str, Image.Image] = {}
    with tempfile.TemporaryDirectory() as tmp:
        tmp_dir = Path(tmp)
        for code in PIECE_ORDER:
            svg_in = tmp_dir / f"{code}.svg"
            png_out = tmp_dir / f"{code}.png"
            svg_in.write_text(
                ensure_svg_viewbox((svg_dir / f"{code}.svg").read_text(encoding="utf-8")),
                encoding="utf-8",
            )
            subprocess.run(
                [rsvg_bin, "-w", str(sprite_size), "-h", str(sprite_size), str(svg_in), "-o", str(png_out)],
                check=True,
                capture_output=True,
                timeout=30,
            )
            sprites[code] = Image.open(png_out).convert("RGBA")
    return sprites


def render_sprites_chrome(chrome_bin: str, svg_dir: Path, sprite_size: int) -> dict[str, Image.Image]:
    cols, rows = 6, 2
    width = cols * sprite_size
    height = rows * sprite_size
    cells: list[str] = []
    for code in PIECE_ORDER:
        svg_text = ensure_svg_viewbox((svg_dir / f"{code}.svg").read_text(encoding="utf-8"))
        # Strip XML declaration / DOCTYPE before inline HTML5 embedding.
        svg_text = re.sub(r"<\?xml[^>]*\?>", "", svg_text)
        svg_text = re.sub(r"<!DOCTYPE[^>]*>", "", svg_text)
        cells.append(f'<div class="cell">{svg_text}</div>')

    html = (
        "<!doctype html><html><head><meta charset='utf-8'><style>"
        f"html,body{{margin:0;padding:0;background:transparent;overflow:hidden;width:{width}px;height:{height}px;}}"
        f".grid{{display:grid;grid-template-columns:repeat({cols},{sprite_size}px);"
        f"grid-template-rows:repeat({rows},{sprite_size}px);width:{width}px;height:{height}px;}}"
        f".cell{{width:{sprite_size}px;height:{sprite_size}px;overflow:hidden;}}"
        f".cell svg{{width:{sprite_size}px;height:{sprite_size}px;display:block;}}"
        f"</style></head><body><div class='grid'>{''.join(cells)}</div></body></html>"
    )

    with tempfile.TemporaryDirectory() as tmp:
        html_path = Path(tmp) / "sprites.html"
        sheet_path = Path(tmp) / "sprites.png"
        html_path.write_text(html, encoding="utf-8")
        subprocess.run(
            [
                chrome_bin,
                "--headless=new",
                "--no-sandbox",
                "--disable-gpu",
                "--disable-dev-shm-usage",
                "--hide-scrollbars",
                "--default-background-color=00000000",
                f"--window-size={width},{height}",
                "--force-device-scale-factor=1",
                f"--screenshot={sheet_path}",
                html_path.as_uri(),
            ],
            check=True,
            capture_output=True,
            timeout=60,
        )
        sheet = Image.open(sheet_path).convert("RGBA")

    sprites: dict[str, Image.Image] = {}
    for idx, code in enumerate(PIECE_ORDER):
        col = idx % cols
        row = idx // cols
        box = (col * sprite_size, row * sprite_size, (col + 1) * sprite_size, (row + 1) * sprite_size)
        crop = sheet.crop(box)
        if crop.getbbox() is None:
            raise RuntimeError(f"Chrome rendered an empty sprite for piece {code}")
        sprites[code] = crop
    return sprites


def render_sprites_pil_fallback(sprite_size: int) -> dict[str, Image.Image]:
    """Explicit geometric/letter fallback when no SVG rasterizer is installed."""
    font = load_coord_font(int(sprite_size * 0.50))
    sprites: dict[str, Image.Image] = {}
    for code in PIECE_ORDER:
        is_white = code[0] == "w"
        letter = code[1]
        img = Image.new("RGBA", (sprite_size, sprite_size), (0, 0, 0, 0))
        draw = ImageDraw.Draw(img)
        pad = int(sprite_size * 0.12)
        fill = (248, 248, 244, 255) if is_white else (34, 34, 38, 255)
        outline = (24, 24, 24, 255) if is_white else (232, 232, 228, 255)
        text_color = (24, 24, 24, 255) if is_white else (245, 245, 240, 255)
        draw.ellipse(
            [pad, pad, sprite_size - pad, sprite_size - pad],
            fill=fill,
            outline=outline,
            width=max(2, sprite_size // 28),
        )
        bbox = draw.textbbox((0, 0), letter, font=font)
        tw, th = bbox[2] - bbox[0], bbox[3] - bbox[1]
        tx = (sprite_size - tw) / 2 - bbox[0]
        ty = (sprite_size - th) / 2 - bbox[1]
        draw.text((tx, ty), letter, fill=text_color, font=font)
        sprites[code] = img
    return sprites


def load_sprites(
    svg_dir: Path,
    sprite_size: int,
    requested_renderer: str,
) -> tuple[dict[str, Image.Image], str, str]:
    has_svgs = svg_dir.is_dir() and all((svg_dir / f"{c}.svg").is_file() for c in PIECE_ORDER)

    if requested_renderer in ("auto", "cairosvg") and has_svgs:
        try:
            return render_sprites_cairosvg(svg_dir, sprite_size), "cairosvg+pil", "cburnett"
        except ImportError:
            if requested_renderer == "cairosvg":
                raise RuntimeError("Requested renderer 'cairosvg' is not installed")

    if requested_renderer in ("auto", "rsvg") and has_svgs:
        rsvg_bin = shutil.which("rsvg-convert")
        if rsvg_bin:
            return render_sprites_rsvg(rsvg_bin, svg_dir, sprite_size), "rsvg-convert+pil", "cburnett"
        if requested_renderer == "rsvg":
            raise RuntimeError("Requested renderer 'rsvg' (rsvg-convert) is not installed")

    if requested_renderer in ("auto", "chrome") and has_svgs:
        chrome_bin = find_chrome_binary()
        if chrome_bin:
            return render_sprites_chrome(chrome_bin, svg_dir, sprite_size), "chrome-svg+pil", "cburnett"
        if requested_renderer == "chrome":
            raise RuntimeError("Requested renderer 'chrome' (google-chrome/chromium) is not installed")

    if requested_renderer in ("auto", "pil"):
        return render_sprites_pil_fallback(sprite_size), "pil-geometric-fallback", "geometric-fallback"

    raise RuntimeError(f"Unsupported renderer or missing SVGs: renderer={requested_renderer}, has_svgs={has_svgs}")


def square_to_display(sq: str, orientation: str) -> tuple[int, int]:
    file_idx = FILES.index(sq[0])
    rank_idx = RANKS.index(sq[1])
    if orientation == "white":
        return file_idx, rank_idx
    return 7 - file_idx, 7 - rank_idx


def display_to_square(col: int, row: int, orientation: str) -> str:
    if orientation == "white":
        return f"{FILES[col]}{RANKS[row]}"
    return f"{FILES[7 - col]}{RANKS[7 - row]}"


def blend_rgb(base: tuple[int, int, int], overlay: tuple[int, int, int], alpha: float) -> tuple[int, int, int]:
    return (
        round(base[0] * (1.0 - alpha) + overlay[0] * alpha),
        round(base[1] * (1.0 - alpha) + overlay[1] * alpha),
        round(base[2] * (1.0 - alpha) + overlay[2] * alpha),
    )


def draw_arrow(
    overlay: Image.Image,
    origin_x: int,
    origin_y: int,
    square_size: int,
    from_sq: str,
    to_sq: str,
    orientation: str,
    color_rgb: tuple[int, int, int],
) -> None:
    fc, fr = square_to_display(from_sq, orientation)
    tc, tr = square_to_display(to_sq, orientation)
    x0 = origin_x + (fc + 0.5) * square_size
    y0 = origin_y + (fr + 0.5) * square_size
    x1 = origin_x + (tc + 0.5) * square_size
    y1 = origin_y + (tr + 0.5) * square_size
    dx, dy = x1 - x0, y1 - y0
    dist = math.hypot(dx, dy)
    if dist < 1e-3:
        return
    ux, uy = dx / dist, dy / dist
    px, py = -uy, ux

    shaft_w = max(2.0, square_size * 0.14)
    head_len = square_size * 0.36
    head_w = square_size * 0.32
    start_inset = square_size * 0.16
    end_inset = square_size * 0.06

    sx, sy = x0 + ux * start_inset, y0 + uy * start_inset
    ex, ey = x1 - ux * end_inset, y1 - uy * end_inset
    bx, by = ex - ux * head_len, ey - uy * head_len

    rgba = (*color_rgb, 185)
    draw = ImageDraw.Draw(overlay, "RGBA")
    shaft_pts = [
        (sx + px * shaft_w / 2, sy + py * shaft_w / 2),
        (bx + px * shaft_w / 2, by + py * shaft_w / 2),
        (bx - px * shaft_w / 2, by - py * shaft_w / 2),
        (sx - px * shaft_w / 2, sy - py * shaft_w / 2),
    ]
    head_pts = [
        (ex, ey),
        (bx + px * head_w / 2, by + py * head_w / 2),
        (bx - px * head_w / 2, by - py * head_w / 2),
    ]
    draw.polygon(shaft_pts, fill=rgba)
    draw.polygon(head_pts, fill=rgba)


def render_board_image(
    board: BoardGrid,
    sprites: dict[str, Image.Image],
    theme_name: str,
    orientation: str,
    square_size: int,
    margin: int,
    highlights: list[str],
    selected: str | None,
    arrows: list[tuple[str, str]],
    coordinates: bool,
    jpeg_quality: int | None,
) -> tuple[Image.Image, list[int]]:
    palette = THEMES[theme_name]
    board_px = square_size * 8
    total_px = board_px + margin * 2
    img = Image.new("RGBA", (total_px, total_px), (*palette["bg"], 255))
    draw = ImageDraw.Draw(img)

    if margin > 0:
        border_w = max(1, min(3, margin // 4))
        draw.rectangle(
            [margin - border_w, margin - border_w, margin + board_px + border_w - 1, margin + board_px + border_w - 1],
            outline=(*palette["border"], 255),
            width=border_w,
        )

    highlight_set = set(highlights)
    piece_sprites = {
        code: sprite.resize((square_size, square_size), Image.Resampling.LANCZOS)
        for code, sprite in sprites.items()
    }
    font = load_coord_font(max(9, int(square_size * 0.19))) if coordinates else None

    for row in range(8):
        for col in range(8):
            sq = display_to_square(col, row, orientation)
            is_light = (FILES.index(sq[0]) + RANKS.index(sq[1])) % 2 == 0
            color = palette["light"] if is_light else palette["dark"]
            if sq in highlight_set:
                color = blend_rgb(color, palette["highlight"], 0.45)
            if selected == sq:
                color = blend_rgb(color, palette["selected"], 0.45)

            x0 = margin + col * square_size
            y0 = margin + row * square_size
            draw.rectangle([x0, y0, x0 + square_size - 1, y0 + square_size - 1], fill=(*color, 255))

            if coordinates and font is not None:
                coord_color = palette["coord_light"] if is_light else palette["coord_dark"]
                if col == 0:
                    draw.text((x0 + 3, y0 + 2), sq[1], fill=(*coord_color, 255), font=font)
                if row == 7:
                    bbox = draw.textbbox((0, 0), sq[0], font=font)
                    tw, th = bbox[2] - bbox[0], bbox[3] - bbox[1]
                    draw.text((x0 + square_size - tw - 4, y0 + square_size - th - 4), sq[0], fill=(*coord_color, 255), font=font)

            r_idx = RANKS.index(sq[1])
            f_idx = FILES.index(sq[0])
            piece = board.squares[r_idx][f_idx]
            if piece is not None:
                img.alpha_composite(piece_sprites[piece], dest=(x0, y0))

    if arrows:
        arrow_layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
        for from_sq, to_sq in arrows:
            draw_arrow(arrow_layer, margin, margin, square_size, from_sq, to_sq, orientation, palette["arrow"])
        img = Image.alpha_composite(img, arrow_layer)

    rgb = img.convert("RGB")
    if jpeg_quality is not None:
        buf = io.BytesIO()
        rgb.save(buf, format="JPEG", quality=jpeg_quality)
        buf.seek(0)
        rgb = Image.open(buf).convert("RGB")

    return rgb, [margin, margin, board_px, board_px]


def pick_annotations(
    board: BoardGrid,
    rng: random.Random,
    enable_highlights: bool,
    enable_arrows: bool,
) -> tuple[list[str], str | None, list[tuple[str, str]]]:
    occupied: list[str] = []
    for r_idx in range(8):
        for f_idx in range(8):
            if board.squares[r_idx][f_idx] is not None:
                occupied.append(f"{FILES[f_idx]}{RANKS[r_idx]}")

    highlights: list[str] = []
    selected: str | None = None
    if enable_highlights:
        all_sqs = [f"{f}{r}" for f in FILES for r in RANKS]
        highlights = sorted(rng.sample(all_sqs, k=2))
        if rng.random() < 0.35 and occupied:
            selected = rng.choice(occupied)

    arrows: list[tuple[str, str]] = []
    if enable_arrows and occupied:
        count = rng.randint(1, 2)
        all_sqs = [f"{f}{r}" for f in FILES for r in RANKS]
        for _ in range(count):
            src = rng.choice(occupied)
            dst = rng.choice([s for s in all_sqs if s != src])
            arrows.append((src, dst))

    return highlights, selected, arrows


def parse_args() -> argparse.Namespace:
    default_root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(
        description="Generate synthetic 2D chess board PNG fixtures with ground-truth FEN labels."
    )
    parser.add_argument(
        "--output-dir",
        type=Path,
        required=True,
        help="Directory where PNG fixtures, per-board JSON labels, and index.json are written.",
    )
    parser.add_argument(
        "--svg-dir",
        type=Path,
        default=default_root / "src" / "assets" / "cburnett",
        help="Directory containing verified cburnett {w,b}{K,Q,R,B,N,P}.svg files.",
    )
    parser.add_argument(
        "--count",
        type=int,
        default=8,
        help="Number of synthetic boards to generate (default: 8).",
    )
    parser.add_argument(
        "--square-size",
        type=int,
        default=64,
        help="Square size in pixels (board is 8x square_size, default: 64 -> 512px).",
    )
    parser.add_argument(
        "--margin",
        type=int,
        default=16,
        help="Outer screenshot margin in pixels around the board (default: 16).",
    )
    parser.add_argument(
        "--seed",
        type=int,
        default=42,
        help="Deterministic PRNG seed (default: 42).",
    )
    parser.add_argument(
        "--renderer",
        choices=("auto", "cairosvg", "rsvg", "chrome", "pil"),
        default="auto",
        help="SVG rasterizer backend (default: auto).",
    )
    parser.add_argument(
        "--fens-file",
        type=Path,
        default=None,
        help="Optional newline-delimited FEN file (overrides built-in curated positions).",
    )
    parser.add_argument(
        "--jpeg-roundtrip",
        action="store_true",
        help="Simulate social/chat JPEG compression artifacts (Q=65..90) before saving PNG.",
    )
    parser.add_argument(
        "--no-coordinates",
        action="store_true",
        help="Disable rank/file coordinate labels on board edges.",
    )
    return parser.parse_args()


def load_fen_pool(fens_file: Path | None) -> list[tuple[str, str]]:
    if fens_file is None:
        return DEFAULT_FENS
    pool: list[tuple[str, str]] = []
    for idx, line in enumerate(fens_file.read_text(encoding="utf-8").splitlines(), start=1):
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        parse_fen(stripped)
        pool.append((f"fen_{idx:04d}", stripped))
    if not pool:
        raise ValueError(f"No valid FENs found in {fens_file}")
    return pool


def main() -> int:
    args = parse_args()
    if args.count < 1:
        print("ERROR: --count must be >= 1", file=sys.stderr)
        return 1
    if args.square_size < 16:
        print("ERROR: --square-size must be >= 16", file=sys.stderr)
        return 1
    if args.margin < 0:
        print("ERROR: --margin must be >= 0", file=sys.stderr)
        return 1

    try:
        fen_pool = load_fen_pool(args.fens_file)
        sprite_px = max(128, args.square_size * 2)
        sprites, renderer_name, piece_set_name = load_sprites(
            args.svg_dir.resolve(),
            sprite_size=sprite_px,
            requested_renderer=args.renderer,
        )
    except Exception as exc:  # noqa: BLE001
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1

    rng = random.Random(args.seed)
    theme_names = list(THEMES.keys())
    args.output_dir.mkdir(parents=True, exist_ok=True)
    records: list[dict[str, object]] = []

    for i in range(args.count):
        pos_name, fen = fen_pool[i % len(fen_pool)]
        board = parse_fen(fen)
        theme_name = theme_names[i % len(theme_names)]
        orientation = "white" if i % 2 == 0 else "black"
        enable_highlights = (i % 3 != 0) or (args.count == 1)
        enable_arrows = (i % 2 == 1)
        coordinates = not args.no_coordinates and (i % 4 != 3)
        jpeg_quality = rng.randint(65, 90) if args.jpeg_roundtrip else None

        highlights, selected, arrows = pick_annotations(board, rng, enable_highlights, enable_arrows)
        img, board_bbox = render_board_image(
            board=board,
            sprites=sprites,
            theme_name=theme_name,
            orientation=orientation,
            square_size=args.square_size,
            margin=args.margin,
            highlights=highlights,
            selected=selected,
            arrows=arrows,
            coordinates=coordinates,
            jpeg_quality=jpeg_quality,
        )

        fixture_id = f"{i:03d}_{pos_name}_{theme_name}_{orientation}"
        img_name = f"{fixture_id}.png"
        label_name = f"{fixture_id}.json"
        img.save(args.output_dir / img_name, format="PNG")

        meta: dict[str, object] = {
            "id": fixture_id,
            "image": img_name,
            "fen": board.fen,
            "placement": board.placement,
            "orientation": orientation,
            "theme": theme_name,
            "image_size": [img.width, img.height],
            "board_bbox": board_bbox,
            "square_size": args.square_size,
            "highlights": highlights,
            "selected_square": selected,
            "arrows": [{"from": a, "to": b} for a, b in arrows],
            "coordinates": coordinates,
            "jpeg_roundtrip_quality": jpeg_quality,
            "renderer": renderer_name,
            "piece_set": piece_set_name,
            "seed": args.seed,
        }
        (args.output_dir / label_name).write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
        records.append(meta)

    index = {
        "schema_version": 1,
        "count": len(records),
        "renderer": renderer_name,
        "piece_set": piece_set_name,
        "seed": args.seed,
        "fixtures": records,
    }
    (args.output_dir / "index.json").write_text(json.dumps(index, indent=2) + "\n", encoding="utf-8")
    print(
        f"Generated {len(records)} synthetic board fixture(s) in {args.output_dir} "
        f"(renderer={renderer_name}, piece_set={piece_set_name})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
