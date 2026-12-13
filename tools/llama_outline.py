"""Give the llama in the wordmark the same white outline (plus faint purple
glow) as the AMA letters.

    py tools/llama_outline.py <wordmark.png> <out.png>

Expects the wordmark with the 14 px gap above LAUNCHER. Used once for
src/assets/brand/wordmark.png; afterwards the faint AMA glow left in the top
rows of LAUNCHER (outside the letters) was cleared.
"""
import sys
from collections import deque
import numpy as np
from PIL import Image
src, dst = sys.argv[1], sys.argv[2]
im = np.array(Image.open(src).convert("RGBA")).astype(np.float32)
PAD = 10
h, w = im.shape[:2]
canvas = np.zeros((h + PAD, w + PAD, 4), np.float32)
canvas[PAD:, PAD:] = im          # pad left and top
im = canvas; h, w = im.shape[:2]
a = im[:, :, 3]
LETTERS_TOP = 229 + 14 + PAD     # LAUNCHER starts here (after the gap)
solid = a > 40
# Llama = connected shape grown from a point inside it, left of the "A".
seed = None
for y in range(PAD + 100, PAD + 160):
    for x in range(PAD + 20, PAD + 60):
        if solid[y, x]:
            seed = (y, x); break
    if seed: break
assert seed, "llama not found"
llama = np.zeros_like(solid)
q = deque([seed]); llama[seed] = True
while q:
    y, x = q.popleft()
    for dy, dx in ((1,0),(-1,0),(0,1),(0,-1)):
        ny, nx = y+dy, x+dx
        if 0 <= ny < LETTERS_TOP and 0 <= nx < PAD + 152 and not llama[ny, nx] and solid[ny, nx]:
            llama[ny, nx] = True; q.append((ny, nx))
print("llama pixels", int(llama.sum()), "bbox x", np.where(llama.any(0))[0][[0,-1]], "y", np.where(llama.any(1))[0][[0,-1]])
# Distance (in px) from the llama, up to R.
R = 12
dist = np.full((h, w), 99.0, np.float32)
ys, xs = np.nonzero(llama)
for dy in range(-R, R+1):
    for dx in range(-R, R+1):
        d = (dy*dy + dx*dx) ** 0.5
        if d > R: continue
        sh = np.zeros_like(llama)
        y0, y1 = max(0, dy), min(h, h+dy); x0, x1 = max(0, dx), min(w, w+dx)
        sh[y0:y1, x0:x1] = llama[y0-dy:y1-dy, x0-dx:x1-dx]
        dist = np.where(sh & (d < dist), d, dist)
WHITE = 5.0
white_a = np.clip(WHITE + 0.5 - dist, 0, 1)
glow_a = np.where(dist > WHITE, np.clip(1 - (dist - WHITE) / (R - WHITE), 0, 1) * 0.25, 0)
layer = np.zeros_like(im)
# glow: purple like the letters' glow
layer[:, :, 0], layer[:, :, 1], layer[:, :, 2] = 180, 108, 255
layer[:, :, 3] = glow_a * 255
# white ring over the glow
wa = white_a
for c in range(3):
    layer[:, :, c] = layer[:, :, c] * (1 - wa) + 255 * wa
layer[:, :, 3] = np.maximum(layer[:, :, 3], wa * 255)
# original over the outline layer
fa = im[:, :, 3:4] / 255; ba = layer[:, :, 3:4] / 255
out_a = fa + ba * (1 - fa)
rgb = (im[:, :, :3] * fa + layer[:, :, :3] * ba * (1 - fa)) / np.maximum(out_a, 1e-6)
out = np.concatenate([rgb, out_a * 255], axis=2)
# trim fully transparent rows/cols at the edges, keep a 1px margin
alpha = out[:, :, 3] > 1
ys, xs = np.nonzero(alpha)
out = out[max(0, ys.min()-1):ys.max()+2, max(0, xs.min()-1):xs.max()+2]
Image.fromarray(np.clip(out, 0, 255).astype(np.uint8)).save(dst, optimize=True)
print("size", out.shape[1], out.shape[0])
