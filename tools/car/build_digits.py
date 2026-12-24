"""Vyrobí číslice na dveře auta z písma Barlow Condensed: vzdálenost od obrysu, 10 polí 48 x 64 pod sebou.

    pip install numpy pillow scipy
    python tools/car/build_digits.py
"""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont
from scipy.ndimage import distance_transform_edt

ASSETS = Path(__file__).parents[2] / "crates/app/assets"
WIDTH, HEIGHT, DETAIL, REACH = 48, 64, 8, 8

font = ImageFont.truetype(str(ASSETS / "fonts/BarlowCondensed-Bold.ttf"), 76 * DETAIL)
rows = []
for digit in "0123456789":
    image = Image.new("L", (WIDTH * DETAIL, HEIGHT * DETAIL))
    ImageDraw.Draw(image).text((WIDTH * DETAIL / 2, HEIGHT * DETAIL / 2), digit, fill=255, font=font, anchor="mm")
    box = image.getbbox()
    shifted = Image.new("L", image.size)
    shifted.paste(image.crop(box), ((image.width - box[2] + box[0]) // 2, (image.height - box[3] + box[1]) // 2))
    inside = np.asarray(shifted) > 127
    distance = (distance_transform_edt(inside) - distance_transform_edt(~inside)) / DETAIL
    small = distance.reshape(HEIGHT, DETAIL, WIDTH, DETAIL).mean((1, 3))
    rows.append(np.clip(small / REACH * 127 + 128, 0, 255).astype(np.uint8))
(ASSETS / "digits.bin").write_bytes(np.concatenate(rows).tobytes())
