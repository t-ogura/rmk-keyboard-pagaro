"""Bake the geometry of afterglow.slint at native resolution (Python + Pillow)."""
from pathlib import Path
from math import sin, cos, pi, radians
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent
ASSETS = ROOT / "assets"
S = 3
PALETTES = [
    ("ff39ac", "6543ff", "15efec"), ("ff535c", "ffbe36", "77ffe1"),
    ("3cf1ff", "4191ff", "dc8eff"), ("ff42ad", "ff42ad", "ff42ad"),
]

def point(n, phase, a):
    radius = 136 + 1.25*n + 15*sin(3*a + radians(phase + n*4.3))
    return (239 + 1.2*cos(a)*radius, 179 + .78*sin(a)*radius + 32*sin(2*a + radians(37 + phase*.42)))

def trace(draw, n, phase, start, stop, intensity, width):
    steps = max(2, int((stop-start)*90))
    pts = [point(n, phase, start+(stop-start)*i/steps) for i in range(steps+1)]
    draw.line([(round(x*S), round(y*S)) for x,y in pts], fill=intensity, width=round(width*S))

def mask():
    return Image.new("L", (480*S,360*S))

def reduce(im):
    return im.resize((480,360),Image.Resampling.LANCZOS)

def field(colors):
    a,b,c = [bytes.fromhex(col) for col in colors]
    row = Image.new("RGB",(480,1))
    for x in range(480):
        t=x/479*2
        lo,hi,k=(a,b,t) if t<1 else (b,c,t-1)
        row.putpixel((x,0),tuple(round(v+(w-v)*k) for v,w in zip(lo,hi)))
    return row.resize((480,360))

for frame in range(6):
    alpha=mask()
    for n in range(22):
        trace(ImageDraw.Draw(alpha), n, 32+frame*9, 0, 2*pi, round(255*(.44+n*.026)), 2.4 if n%7==0 else 1)
    for p,colors in enumerate(PALETTES):
        img=field(colors)
        img.putalpha(reduce(alpha))
        img.save(ASSETS/f"ribbon-{frame}-{p}.png")

# Each glint has its own tight native-pixel bounds so its siblings can stay clean.
arcs=[]
for i in range(12):
    alpha=mask()
    start=-pi/2+i*pi/6
    for n in (6,10,14,18,21):
        for j in range(16):
            t=j/16
            trace(ImageDraw.Draw(alpha),n,32,start+(t-.35)*pi/6,start+(t+1/16-.35)*pi/6,
                  round(240*(1-t)**.65), 1.7 if n==14 else 1)
    img=reduce(alpha)
    x,y,r,b=img.getbbox()
    sprite=Image.new("RGBA",img.size,"white")
    sprite.putalpha(img)
    sprite.crop((x,y,r,b)).save(ASSETS/f"glint-{i}.png")
    arcs.append(f'    if sector == {i}: Image {{ x:{x}px; y:{y}px; width:{r-x}px; height:{b-y}px; source:@image-url("assets/glint-{i}.png"); }}')
(ROOT/"ring-glints.slint").write_text("export component RingGlints inherits Rectangle {\n    in property <int> sector: -1;\n"+"\n".join(arcs)+"\n}\n")

def sources(frame):
    return "["+", ".join(f'@image-url("assets/ribbon-{frame}-{p}.png")' for p in range(4))+"][palette]"

(ROOT/"ring-frames.slint").write_text("export global RingFrames { public pure function sequence-image(frame:int, palette:int) -> image {\n    return "
    +"\n        : ".join(f"frame == {f} ? {sources(f)}" for f in range(1,6))+"\n        : "+sources(0)+";\n} }\n")

