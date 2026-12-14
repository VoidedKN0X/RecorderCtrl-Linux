# The app icon from the Android launcher icon: the coral tile (ic_launcher_tile.xml) with the drawn
# microphone (ic_launcher_object), cropped to the visible 72 of the 108 adaptive layers, rounded.
#   python3 -I scripts/make-icon.py <android>/app/src/main/res/ data/icons/com.vknxworks.RecorderCtrl.png night
import sys
from PIL import Image, ImageDraw
res, out, night = sys.argv[1], sys.argv[2], sys.argv[3] == 'night'
S = 4 * 256
# Tile: a vertical gradient from y=18 to y=90 of 108, #FF8A80 to #F43F5E (the same in light and dark mode).
top, bot = (0xFF, 0x8A, 0x80), (0xF4, 0x3F, 0x5E)
full = 108
vis0, vis = 18, 72  # the visible 72dp of the 108dp layers
tile = Image.new('RGBA', (S, S))
d = ImageDraw.Draw(tile)
for y in range(S):
    yy = vis0 + vis * (y + 0.5) / S
    f = min(1, max(0, (yy - 18) / 72))
    c = tuple(round(top[i] + (bot[i] - top[i]) * f) for i in range(3)) + (255,)
    d.line([(0, y), (S, y)], fill=c)
obj = Image.open(res + ('mipmap-night-xxxhdpi' if night else 'mipmap-xxxhdpi') + '/ic_launcher_object.webp').convert('RGBA')
k = obj.width / full
obj = obj.crop((round(vis0 * k), round(vis0 * k), round((vis0 + vis) * k), round((vis0 + vis) * k))).resize((S, S), Image.LANCZOS)
tile.alpha_composite(obj)
mask = Image.new('L', (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle([0, 0, S - 1, S - 1], radius=58 * 4, fill=255)
tile.putalpha(mask)
tile.resize((256, 256), Image.LANCZOS).save(out)
