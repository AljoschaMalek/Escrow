#!/usr/bin/env python3
"""
Generates crisp multi-resolution Windows `.ico` icons for Escrow:
  - assets/icons/escrow_exe.ico   (for `escrow.exe` and every compiled native `.exe`)
  - assets/icons/escrow_file.ico  (for `.esc` source files in Windows File Explorer)

Uses 1024x1024 4x-supersampled RGBA rendering downsampled via LANCZOS to
[256, 128, 64, 48, 32, 16] for razor-sharp edges at every Windows DPI/zoom level.
"""

import math
import os
from PIL import Image, ImageDraw, ImageFont

OUT_DIR = os.path.dirname(os.path.abspath(__file__))
SIZES = [(256, 256), (128, 128), (64, 64), (48, 48), (32, 32), (16, 16)]

# Escrow palette (matches docs/Escrow_User_Guide.pdf)
SLATE_DARK = (15, 23, 42, 255)      # #0f172a
SLATE_MID = (30, 41, 59, 255)       # #1e293b
SLATE_LIGHT = (51, 65, 85, 255)     # #334155
BORDER_SLATE = (71, 85, 105, 255)   # #475569
AMBER_DEEP = (194, 65, 12, 255)     # #c2410c
AMBER_MAIN = (234, 88, 12, 255)     # #ea580c
AMBER_BRIGHT = (249, 115, 22, 255)  # #f97316
GOLD_ACCENT = (251, 191, 36, 255)   # #fbbf24
WHITE = (248, 250, 252, 255)        # #f8fafc
PAPER_BG = (248, 250, 252, 255)     # #f8fafc
PAPER_FOLD = (203, 213, 225, 255)   # #cbd5e1


def lerp_color(c1, c2, t):
    return tuple(int(c1[i] + (c2[i] - c1[i]) * t) for i in range(4))


def draw_vertical_gradient_rounded_rect(size, box, radius, top_col, bot_col):
    w, h = size
    grad = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    px = grad.load()
    x0, y0, x1, y1 = box
    span = max(1, y1 - y0)
    for y in range(y0, y1 + 1):
        t = (y - y0) / span
        c = lerp_color(top_col, bot_col, t)
        for x in range(x0, x1 + 1):
            px[x, y] = c

    mask = Image.new("L", (w, h), 0)
    mdraw = ImageDraw.Draw(mask)
    mdraw.rounded_rectangle(box, radius=radius, fill=255)

    out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    out.paste(grad, (0, 0), mask)
    return out


def hex_points(cx, cy, r, rotation_deg=-90):
    pts = []
    for k in range(6):
        ang = math.radians(rotation_deg + k * 60)
        pts.append((cx + r * math.cos(ang), cy + r * math.sin(ang)))
    return pts


def draw_escrow_monogram(draw, cx, cy, scale, stroke_color, bar_color, dot_color):
    """Draw a bold, unmistakable geometric 'E' inside a hexagonal vault emblem."""
    # Outer hexagon ring
    outer = hex_points(cx, cy, 310 * scale, -90)
    inner = hex_points(cx, cy, 242 * scale, -90)
    draw.polygon(outer, fill=stroke_color)
    draw.polygon(inner, fill=SLATE_DARK)

    # Subtle inner metallic ring accent
    inner2 = hex_points(cx, cy, 228 * scale, -90)
    draw.polygon(inner2, outline=SLATE_LIGHT, width=max(4, int(10 * scale)))

    # Bold geometric 'E' with an ownership-key middle bar
    left = int(cx - 122 * scale)
    right = int(cx + 128 * scale)
    top = int(cy - 144 * scale)
    bot = int(cy + 144 * scale)
    thick = int(52 * scale)
    rad = int(16 * scale)

    # Vertical spine of E
    draw.rounded_rectangle([left, top, left + thick, bot], radius=rad, fill=bar_color)
    # Top bar
    draw.rounded_rectangle([left, top, right, top + thick], radius=rad, fill=bar_color)
    # Bottom bar
    draw.rounded_rectangle([left, bot - thick, right, bot], radius=rad, fill=bar_color)
    # Middle bar (amber/gold accent — like a key/lock bolt representing ownership!)
    mid_y = cy - thick // 2
    draw.rounded_rectangle(
        [left, mid_y, int(cx + 96 * scale), mid_y + thick],
        radius=rad,
        fill=dot_color,
    )


def make_exe_icon():
    S = 1024
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))

    # Rich dark-slate rounded tile with subtle warm bottom undertone
    tile = draw_vertical_gradient_rounded_rect(
        (S, S), (56, 56, S - 56, S - 56), radius=196,
        top_col=(30, 41, 59, 255), bot_col=(15, 23, 42, 255)
    )
    img.alpha_composite(tile)

    draw = ImageDraw.Draw(img)
    # Crisp outer amber-tinted rim
    draw.rounded_rectangle(
        [56, 56, S - 56, S - 56], radius=196, outline=AMBER_MAIN, width=22
    )
    # Subtle inner highlight border
    draw.rounded_rectangle(
        [82, 82, S - 82, S - 82], radius=174, outline=(51, 65, 85, 190), width=8
    )

    # Center Escrow hexagonal vault + bold 'E' monogram
    draw_escrow_monogram(
        draw, S // 2, S // 2, scale=1.08,
        stroke_color=AMBER_BRIGHT, bar_color=WHITE, dot_color=GOLD_ACCENT
    )

    ico_path = os.path.join(OUT_DIR, "escrow_exe.ico")
    png_path = os.path.join(OUT_DIR, "escrow_exe_preview.png")
    img.resize((256, 256), Image.Resampling.LANCZOS).save(png_path)
    img.save(ico_path, format="ICO", sizes=SIZES)
    print(f"Wrote {ico_path}")


def load_bold_font(size):
    candidates = [
        "C:/Windows/Fonts/segoeuib.ttf",
        "C:/Windows/Fonts/consolab.ttf",
        "C:/Windows/Fonts/arialbd.ttf",
    ]
    for path in candidates:
        if os.path.exists(path):
            return ImageFont.truetype(path, size)
    return ImageFont.load_default()


def make_file_icon():
    S = 1024
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    # Document sheet with folded top-right corner
    left, top, right, bot = 124, 56, 900, 968
    fold = 216

    doc_poly = [
        (left + 56, top),
        (right - fold, top),
        (right, top + fold),
        (right, bot - 56),
        (left + 56, bot),
    ]
    # Crisp rounded document base (dark slate theme so it pops on BOTH light & dark Explorer!)
    # Use a mask with cut corner + rounded edges
    mask = Image.new("L", (S, S), 0)
    md = ImageDraw.Draw(mask)
    md.rounded_rectangle([left, top, right, bot], radius=64, fill=255)
    # Cut out the top-right triangle
    md.polygon([(right - fold, top - 10), (right + 10, top - 10), (right + 10, top + fold)], fill=0)

    grad = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    px = grad.load()
    for y in range(top, bot + 1):
        t = (y - top) / (bot - top)
        c = lerp_color((30, 41, 59, 255), (15, 23, 42, 255), t)
        for x in range(left, right + 1):
            px[x, y] = c
    img.paste(grad, (0, 0), mask)

    # Outline around the document body
    draw = ImageDraw.Draw(img)
    border_pts = [
        (left + 32, top),
        (right - fold, top),
        (right, top + fold),
        (right, bot - 32),
        (right - 32, bot),
        (left + 32, bot),
        (left, bot - 32),
        (left, top + 32),
        (left + 32, top),
    ]
    draw.line(border_pts, fill=(100, 116, 139, 255), width=18, joint="curve")

    # Folded dog-ear flap in top-right
    flap = [
        (right - fold, top),
        (right - fold, top + fold),
        (right, top + fold),
    ]
    draw.polygon(flap, fill=(51, 65, 85, 255))
    draw.line(
        [(right - fold, top), (right - fold, top + fold), (right, top + fold)],
        fill=(148, 163, 184, 255),
        width=12,
    )

    # Escrow hexagonal emblem in upper-center of the page
    draw_escrow_monogram(
        draw, S // 2 - 16, 408, scale=0.72,
        stroke_color=AMBER_BRIGHT, bar_color=WHITE, dot_color=GOLD_ACCENT
    )

    # Prominent rust-amber bottom ribbon badge reading "ESC" (super readable even at 32px!)
    bar_box = [left - 28, 690, right + 28, 882]
    draw.rounded_rectangle(bar_box, radius=42, fill=AMBER_MAIN)
    draw.rounded_rectangle(bar_box, radius=42, outline=GOLD_ACCENT, width=10)

    font = load_bold_font(148)
    label = "ESC"
    bbox = draw.textbbox((0, 0), label, font=font)
    tw = bbox[2] - bbox[0]
    th = bbox[3] - bbox[1]
    tx = (bar_box[0] + bar_box[2] - tw) // 2 - bbox[0]
    ty = (bar_box[1] + bar_box[3] - th) // 2 - bbox[1]
    draw.text((tx, ty), label, font=font, fill=WHITE)

    ico_path = os.path.join(OUT_DIR, "escrow_file.ico")
    png_path = os.path.join(OUT_DIR, "escrow_file_preview.png")
    img.resize((256, 256), Image.Resampling.LANCZOS).save(png_path)
    img.save(ico_path, format="ICO", sizes=SIZES)
    print(f"Wrote {ico_path}")


if __name__ == "__main__":
    make_exe_icon()
    make_file_icon()
