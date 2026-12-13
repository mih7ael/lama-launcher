"""Make LAMA LAUNCHER's bundled icons (src-tauri/icons) from the llama artwork.

    python tools/make_icons.py <llama.png> src-tauri/icons

Needs Pillow and numpy. Large sizes keep the llama's white sticker outline.
Small sizes (48 px and below: taskbar, tray, Explorer lists) drop that
outline, which shrinks into a grey halo, and get firmer edges, a little more
colour and a 1 px dark rim, so the llama stays clear on light and dark
taskbars.
"""
import io
import struct
import sys
from collections import deque

import numpy as np
from PIL import Image, ImageEnhance, ImageFilter

ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
PNGS = [("32x32.png", 32), ("128x128.png", 128), ("128x128@2x.png", 256), ("icon.png", 512)]


def trim(im):
    return im.crop(im.getchannel("A").point(lambda a: 255 if a > 8 else 0).getbbox())


def strip_outline(im):
    """Make whitish pixels connected to the outside transparent (the eye stays)."""
    w, h = im.size
    px = im.load()
    seen = bytearray(w * h)
    q = deque([(x, 0) for x in range(w)] + [(x, h - 1) for x in range(w)] + [(0, y) for y in range(h)] + [(w - 1, y) for y in range(h)])
    while q:
        x, y = q.popleft()
        i = y * w + x
        if seen[i]:
            continue
        r, g, b, a = px[x, y]
        if not (a < 40 or (min(r, g, b) > 170 and max(r, g, b) - min(r, g, b) < 60)):
            continue
        seen[i] = 1
        px[x, y] = (0, 0, 0, 0)
        q.extend(p for p in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)) if 0 <= p[0] < w and 0 <= p[1] < h)
    return trim(im)


def fit(im, size, margin):
    """Centre on a square, resized with premultiplied Lanczos."""
    inner = size * (1 - 2 * margin)
    scale = inner / max(im.size)
    w, h = max(1, round(im.width * scale)), max(1, round(im.height * scale))
    a = np.asarray(im).astype(np.float32)
    al = a[..., 3:4] / 255
    pm = np.concatenate([a[..., :3] * al, a[..., 3:4]], axis=2)
    chans = [Image.fromarray(pm[..., c]).resize((w, h), Image.LANCZOS) for c in range(4)]
    s = np.stack([np.asarray(c) for c in chans], axis=2)
    al = np.clip(s[..., 3:4], 0, 255) / 255
    rgb = np.where(al > 0.004, s[..., :3] / np.maximum(al, 0.004), 0)
    small = Image.fromarray(np.concatenate([np.clip(rgb, 0, 255), al * 255], axis=2).astype(np.uint8), "RGBA")
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    canvas.alpha_composite(small, ((size - w) // 2, (size - h) // 2))
    return canvas


def tune_small(im):
    rgb = im.convert("RGB")
    rgb = ImageEnhance.Color(rgb).enhance(1.25)
    rgb = ImageEnhance.Contrast(rgb).enhance(1.12)
    rgb = rgb.filter(ImageFilter.UnsharpMask(radius=0.8, percent=90, threshold=0))
    a = np.asarray(im.getchannel("A")).astype(np.float32) / 255
    a = (np.clip((a - 0.5) * 1.7 + 0.5, 0, 1) * 255).astype(np.uint8)
    body = Image.merge("RGBA", (*rgb.split(), Image.fromarray(a)))
    rim = Image.new("RGBA", im.size, (34, 12, 74, 0))
    rim.putalpha(Image.fromarray(a).filter(ImageFilter.MaxFilter(3)))
    rim.alpha_composite(body)
    return rim


def make(llama, size):
    if size <= 48:
        return tune_small(fit(strip_outline(llama.copy()), size, 1 / size))
    return fit(llama, size, 0.03)


def png_bytes(im):
    b = io.BytesIO()
    im.save(b, "PNG", optimize=True)
    return b.getvalue()


def main(src, out):
    llama = trim(Image.open(src).convert("RGBA"))
    for name, size in PNGS:
        make(llama, size).save(f"{out}/{name}")
    data = [png_bytes(make(llama, s)) for s in ICO_SIZES]
    ico = bytearray(struct.pack("<HHH", 0, 1, len(data)))
    offset = 6 + 16 * len(data)
    for s, d in zip(ICO_SIZES, data):
        ico += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), offset)
        offset += len(d)
    for d in data:
        ico += d
    with open(f"{out}/icon.ico", "wb") as f:
        f.write(bytes(ico))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
