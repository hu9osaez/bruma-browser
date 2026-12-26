"""sheet.py <folder of web.mjs shots> <out.jpg> <host>...: the same sites side by side, one engine per column."""
import pathlib
import sys

from PIL import Image, ImageDraw

ENGINES = ['chromium', 'ardia', 'servo', 'ladybird', 'hemoglobin']
WIDTH, HEIGHT = 480, 290

folder, out, hosts = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3:]
sheet = Image.new('RGB', (WIDTH * len(ENGINES), 22 + HEIGHT * len(hosts)), 'white')
draw = ImageDraw.Draw(sheet)
for column, engine in enumerate(ENGINES):
    draw.text((column * WIDTH + 8, 5), engine, fill='black')
    for row, host in enumerate(hosts):
        path = folder / f'{engine}-{host}.png'
        if path.exists():
            shot = Image.open(path).convert('RGB')
            shot = shot.resize((WIDTH - 6, round(shot.height * (WIDTH - 6) / shot.width)))
            sheet.paste(shot.crop((0, 0, WIDTH - 6, HEIGHT - 6)), (column * WIDTH, 22 + row * HEIGHT))
sheet.save(out, quality=80)
