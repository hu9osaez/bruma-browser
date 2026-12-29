"""Draws the icon of Bruma: tabs that fade into the mist. Only gradients and masks, no filters, so any renderer draws it the same.

python3 icon/draw.py   writes bruma.svg (64 px and up), bruma-small.svg (16 and 32 px) and the pictures of Icon.xcassets
"""
import json
import subprocess
from pathlib import Path

# From crates/bruma-core/src/theme.rs
PAPER, INK, DEEP, HOVER, SLATE, MIST = "#F7F8F8", "#1C1F22", "#374854", "#435665", "#4F6475", "#9FB2C1"


def mix(a, b, t):
    p = lambda c: [int(c[i:i + 2], 16) for i in (1, 3, 5)]
    return "#" + "".join(f"{round(x + (y - x) * t):02X}" for x, y in zip(p(a), p(b)))


FOG = mix(PAPER, MIST, .25)  # what every tab fades into


def tab(x1, x2, top, foot, run, base=1024):
    """The outline of a selected tab: flat top from x1 to x2, and feet that flare over `run` until `foot`. It ends at `base`."""
    h = foot - top
    at = lambda x, d, u, v: f"{x + d * run * u:.1f} {top + h * v:.1f}"
    side = lambda x, d: [at(x, d, *p) for p in ((0, 0), (.20, 0), (.29, .24), (.41, .5), (.57, .83), (.735, 1), (1, 1))]
    l, r = side(x1, -1)[::-1], side(x2, 1)
    return (f"M{x1 - run} {base}V{foot}C{l[1]} {l[2]} {l[3]}C{l[4]} {l[5]} {l[6]}"
            f"H{x2}C{r[1]} {r[2]} {r[3]}C{r[4]} {r[5]} {r[6]}H1024V{base}Z")


def stops(*s):
    return "".join(f'<stop offset="{o}" stop-color="{c}"' + (f' stop-opacity="{a}"' if a < 1 else "") + "/>" for o, c, a in s)


def down(i, y1, y2, *s):
    return f'<linearGradient id="{i}" gradientUnits="userSpaceOnUse" x1="0" y1="{y1}" x2="0" y2="{y2}">{stops(*s)}</linearGradient>'


def across(i, x1, x2, *s):
    return f'<linearGradient id="{i}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="0" x2="{x2}" y2="0">{stops(*s)}</linearGradient>'


def icon(edge, radius, tabs, front, right):
    """`tabs` go from the back to the front: flat top from x1 to x2, y of the top, y of the feet, run of the feet, tone.
    `right` is how much the mist that comes in from the right covers."""
    end = 1024 - edge
    side = end - edge
    base = front[3] + 4  # nothing light goes under the front tab, or it would show along the edge of the tile
    defs = [f'<clipPath id="tile"><rect x="{edge}" y="{edge}" width="{side}" height="{side}" rx="{radius}"/></clipPath>',
            f'<linearGradient id="sky" gradientUnits="userSpaceOnUse" x1="{edge}" y1="{edge}" x2="{edge + side * .45:.0f}" y2="{end}">{stops((0, PAPER, 1), (.42, FOG, 1), (1, FOG, 1))}</linearGradient>']
    body = [f'<rect x="{edge}" y="{edge}" width="{side}" height="{base - edge}" fill="url(#sky)"/>']
    for n, (x1, x2, top, foot, run, tone) in enumerate(tabs):
        h, light = foot - top, mix(PAPER, MIST, .14)
        d = tab(x1, x2, top, foot, run, base)
        defs += [down(f"t{n}", top, foot + h * 1.5, (0, tone, 1), (.30, mix(tone, MIST, .22), 1), (.62, mix(tone, MIST, .72), 1), (1, mix(MIST, light, .7), 1)),
                 # the tab itself turns clear toward both ends, so no light line stays along its edge
                 across(f"a{n}", x1 - run, end, *((round((x - x1 + run) / (end - x1 + run), 3), "#FFFFFF", o) for x, o in (
                     (x1 - run, 0), (x1 - run * .5, .5), (x1, .86), (x1 + run * .5, 1), (x2 + run * .6, 1),
                     ((x2 + run * .6 + end) / 2, 1 - right * .42), (end, 1 - right)))),
                 f'<mask id="m{n}" maskUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024"><rect width="1024" height="1024" fill="url(#a{n})"/></mask>']
        body.append(f'<path d="{d}" fill="url(#t{n})" mask="url(#m{n})"/>')
    x1, x2, top, foot, run = front
    defs += [down("ink", top, end, (0, DEEP, 1), (1, mix(INK, DEEP, .7), 1)),
             f'<radialGradient id="glow" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate({end} {foot}) scale({end - x2 - run} {(end - foot) * .75:.0f})">'
             f'{stops((0, SLATE, right * .95), (.45, SLATE, right * .38), (1, SLATE, 0))}</radialGradient>']
    body.append(f'<path d="{tab(x1, x2, top, foot, run)}" fill="url(#ink)"/>'
                f'<rect x="{x2 + run}" y="{foot}" width="{1024 - x2 - run}" height="{1024 - foot}" fill="url(#glow)"/>')
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><defs>{"".join(defs)}</defs>'
            f'<g clip-path="url(#tile)">{"".join(body)}</g></svg>\n')


# On the tile of the macOS icon grid.
LARGE = icon(100, 185, [
    (640, 782, 308, 390, 96, mix(MIST, FOG, .5)),
    (465, 611, 392, 470, 104, mix(SLATE, MIST, .45)),
    (296, 469, 481, 581, 122, mix(HOVER, SLATE, .2)),
], (194, 382, 586, 722, 140), .8)

# Three tabs and less mist. Every edge falls on a multiple of 64, which is one pixel at 16 px.
SMALL = icon(64, 200, [
    (576, 768, 192, 384, 128, mix(MIST, FOG, .12)),
    (384, 576, 384, 576, 128, SLATE),
], (192, 384, 576, 768, 128), .35)

if __name__ == "__main__":
    here = Path(__file__).parent
    catalog = here / "Icon.xcassets"
    pictures = catalog / "AppIcon.appiconset"
    pictures.mkdir(parents=True, exist_ok=True)
    (here / "bruma.svg").write_text(LARGE)
    (here / "bruma-small.svg").write_text(SMALL)
    render = ["swift", here / "render.swift"]
    for px in 16, 32, 64, 128, 256, 512, 1024:
        render += [here / ("bruma-small.svg" if px <= 32 else "bruma.svg"), pictures / f"{px}.png", str(px)]
    subprocess.run(render, check=True)
    info = {"author": "xcode", "version": 1}
    images = [{"filename": f"{points * scale}.png", "idiom": "mac", "scale": f"{scale}x", "size": f"{points}x{points}"}
              for points in (16, 32, 128, 256, 512) for scale in (1, 2)]
    (catalog / "Contents.json").write_text(json.dumps({"info": info}, indent=2) + "\n")
    (pictures / "Contents.json").write_text(json.dumps({"images": images, "info": info}, indent=2) + "\n")
