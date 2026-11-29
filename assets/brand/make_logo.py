#!/usr/bin/env python3
"""Generates the Snugbolt mascot icon (detailed + small variants) as SVG.
Run: python3 assets/brand/make_logo.py   -> writes snugbolt-icon.svg and snugbolt-icon-small.svg
Deterministic (seeded), so the fur strokes are the same every run."""
import math
import random
from pathlib import Path

OUT = Path(__file__).parent

DEFS = """
<linearGradient id="bg" x1="0.15" y1="0" x2="0.85" y2="1"><stop offset="0" stop-color="#6aa8ff"/><stop offset="0.55" stop-color="#2f62ee"/><stop offset="1" stop-color="#14297a"/></linearGradient>
<radialGradient id="bgglow" cx="0.3" cy="0.08" r="0.9"><stop offset="0" stop-color="#ffffff" stop-opacity="0.42"/><stop offset="0.55" stop-color="#ffffff" stop-opacity="0"/></radialGradient>
<radialGradient id="aura" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="#ffd27a" stop-opacity="0.55"/><stop offset="1" stop-color="#ffd27a" stop-opacity="0"/></radialGradient>
<radialGradient id="fur" cx="0.5" cy="0.34" r="0.78"><stop offset="0" stop-color="#ffffff"/><stop offset="0.55" stop-color="#f1f6ff"/><stop offset="0.85" stop-color="#d3e1f8"/><stop offset="1" stop-color="#b3c9ee"/></radialGradient>
<radialGradient id="muzzle" cx="0.5" cy="0.35" r="0.75"><stop offset="0" stop-color="#ffffff"/><stop offset="0.7" stop-color="#f4f8ff"/><stop offset="1" stop-color="#dde8fa"/></radialGradient>
<linearGradient id="earin" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#8fb0ee"/><stop offset="1" stop-color="#c9daf8"/></linearGradient>
<radialGradient id="iris" cx="0.42" cy="0.36" r="0.75"><stop offset="0" stop-color="#34508f"/><stop offset="0.55" stop-color="#16265e"/><stop offset="1" stop-color="#0a1230"/></radialGradient>
<linearGradient id="bolt" x1="0.2" y1="0" x2="0.8" y2="1"><stop offset="0" stop-color="#fff0b0"/><stop offset="0.35" stop-color="#ffc84a"/><stop offset="1" stop-color="#ff8e1c"/></linearGradient>
<linearGradient id="scarf" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffcf6a"/><stop offset="1" stop-color="#f08a1c"/></linearGradient>
<linearGradient id="rim" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffffff" stop-opacity="0.95"/><stop offset="0.5" stop-color="#ffffff" stop-opacity="0"/></linearGradient>
<filter id="fuzz" x="-8%" y="-8%" width="116%" height="116%"><feTurbulence type="fractalNoise" baseFrequency="0.85" numOctaves="2" seed="7" result="n"/><feDisplacementMap in="SourceGraphic" in2="n" scale="3.4" xChannelSelector="R" yChannelSelector="G"/></filter>
<filter id="soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="3.2"/></filter>
<filter id="soft2" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="1.6"/></filter>
<filter id="glow" x="-60%" y="-60%" width="220%" height="220%"><feGaussianBlur stdDeviation="4.5"/></filter>
<filter id="drop" x="-20%" y="-20%" width="140%" height="150%"><feDropShadow dx="0" dy="3.5" stdDeviation="3.2" flood-color="#0a1440" flood-opacity="0.42"/></filter>
"""

HEAD = "M100 50 C137 50 166 71 167 106 C168 139 139 160 100 160 C61 160 32 139 33 106 C34 71 63 50 100 50 Z"
BOLT = "M108 28 L91 60 H102 L96 82 L118 51 H106 Z"


def fur_strokes(rng: random.Random, n: int) -> str:
    """Short curved strokes that follow the fur direction (radiating from the nose)."""
    out = []
    cx, cy = 100, 118
    tries = 0
    while len(out) < n and tries < 4000:
        tries += 1
        x, y = rng.uniform(44, 156), rng.uniform(60, 152)
        # inside the head ellipse
        if ((x - 100) / 64) ** 2 + ((y - 106) / 52) ** 2 > 0.92:
            continue
        # keep the face (eyes, muzzle) clean
        if abs(x - 100) < 46 and 86 < y < 138:
            continue
        ang = math.atan2(y - cy, x - cx)
        ln = rng.uniform(6, 12)
        x2, y2 = x + math.cos(ang) * ln, y + math.sin(ang) * ln
        bend = rng.uniform(-2.2, 2.2)
        mx, my = (x + x2) / 2 - math.sin(ang) * bend, (y + y2) / 2 + math.cos(ang) * bend
        op = rng.uniform(0.22, 0.45)
        out.append(f'<path d="M{x:.1f} {y:.1f} Q{mx:.1f} {my:.1f} {x2:.1f} {y2:.1f}" stroke="#9db8e2" stroke-opacity="{op:.2f}" stroke-width="1.15" stroke-linecap="round" fill="none"/>')
    return "\n".join(out)


def detailed() -> str:
    rng = random.Random(11)
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200" width="1024" height="1024">
<defs>{DEFS}<clipPath id="headclip"><path d="{HEAD}"/></clipPath></defs>
<rect width="200" height="200" rx="46" fill="url(#bg)"/>
<rect width="200" height="200" rx="46" fill="url(#bgglow)"/>
<circle cx="100" cy="82" r="78" fill="url(#aura)"/>
<g fill="#ffffff" fill-opacity="0.8"><circle cx="24" cy="44" r="1.8"/><circle cx="176" cy="60" r="1.5"/><circle cx="168" cy="30" r="1.2"/><circle cx="30" cy="150" r="1.4"/><circle cx="180" cy="132" r="1.1"/>
<path d="M30 24 l1.6 4.2 4.2 1.6 -4.2 1.6 -1.6 4.2 -1.6 -4.2 -4.2 -1.6 4.2 -1.6z" fill-opacity="0.9"/><path d="M172 94 l1.1 2.8 2.8 1.1 -2.8 1.1 -1.1 2.8 -1.1 -2.8 -2.8 -1.1 2.8 -1.1z" fill-opacity="0.7"/></g>

<g filter="url(#drop)">
  <g filter="url(#fuzz)">
    <circle cx="50" cy="64" r="24" fill="url(#fur)"/><circle cx="150" cy="64" r="24" fill="url(#fur)"/>
    <path d="{HEAD}" fill="url(#fur)"/>
  </g>
</g>
<!-- inner ears with depth -->
<ellipse cx="51" cy="66" rx="14" ry="15" fill="url(#earin)"/><ellipse cx="149" cy="66" rx="14" ry="15" fill="url(#earin)"/>
<ellipse cx="51" cy="72" rx="10" ry="9" fill="#6f93dc" fill-opacity="0.3" filter="url(#soft2)"/><ellipse cx="149" cy="72" rx="10" ry="9" fill="#6f93dc" fill-opacity="0.3" filter="url(#soft2)"/>

<g clip-path="url(#headclip)">
  <ellipse cx="100" cy="150" rx="70" ry="26" fill="#8fa9d6" fill-opacity="0.55" filter="url(#soft)"/>
  <ellipse cx="62" cy="112" rx="26" ry="20" fill="#ffffff" fill-opacity="0.35" filter="url(#soft)"/>
  {fur_strokes(rng, 78)}
</g>
<!-- muzzle -->
<ellipse cx="100" cy="128" rx="23" ry="18" fill="url(#muzzle)"/>
<ellipse cx="100" cy="128" rx="23" ry="18" fill="none" stroke="#c7d7f1" stroke-opacity="0.55" stroke-width="1"/>
<!-- blush -->
<ellipse cx="50" cy="124" rx="13" ry="8" fill="#ff8fae" fill-opacity="0.5" filter="url(#soft2)"/><ellipse cx="150" cy="124" rx="13" ry="8" fill="#ff8fae" fill-opacity="0.5" filter="url(#soft2)"/>
<!-- brow tufts -->
<g stroke="#b3c8ea" stroke-width="2" stroke-linecap="round" fill="none" stroke-opacity="0.85"><path d="M58 86 Q68 80 80 85"/><path d="M142 86 Q132 80 120 85"/></g>
<!-- eyes -->
<g>
  <ellipse cx="70" cy="106" rx="11" ry="13.2" fill="url(#iris)"/><ellipse cx="130" cy="106" rx="11" ry="13.2" fill="url(#iris)"/>
  <ellipse cx="70" cy="106" rx="11" ry="13.2" fill="none" stroke="#0a1230" stroke-width="1.3"/><ellipse cx="130" cy="106" rx="11" ry="13.2" fill="none" stroke="#0a1230" stroke-width="1.3"/>
  <ellipse cx="70" cy="112" rx="7.5" ry="5.5" fill="#4f74c8" fill-opacity="0.35"/><ellipse cx="130" cy="112" rx="7.5" ry="5.5" fill="#4f74c8" fill-opacity="0.35"/>
  <circle cx="65.8" cy="100" r="4.6" fill="#fff"/><circle cx="125.8" cy="100" r="4.6" fill="#fff"/>
  <circle cx="75.5" cy="112" r="2.3" fill="#fff" fill-opacity="0.9"/><circle cx="135.5" cy="112" r="2.3" fill="#fff" fill-opacity="0.9"/>
  <circle cx="76" cy="98" r="1.2" fill="#fff" fill-opacity="0.8"/><circle cx="136" cy="98" r="1.2" fill="#fff" fill-opacity="0.8"/>
</g>
<!-- nose + mouth -->
<path d="M93 116 Q100 111.5 107 116 Q106 123 100 125.5 Q94 123 93 116 Z" fill="#14224a"/>
<ellipse cx="97" cy="115" rx="3.4" ry="1.4" fill="#ffffff" fill-opacity="0.65" transform="rotate(-8 97 115)"/>
<path d="M100 125.5 V129" stroke="#14224a" stroke-width="2" stroke-linecap="round" fill="none"/>
<path d="M90.5 131 Q100 147 109.5 131 Q100 135 90.5 131 Z" fill="#14224a"/>
<path d="M94.5 136.5 Q100 146 105.5 136.5 Q100 139.5 94.5 136.5 Z" fill="#ff8da8"/>
<path d="M90.5 131 Q100 135 109.5 131" stroke="#14224a" stroke-width="2" stroke-linecap="round" fill="none"/>
<path d="M96.5 133.4 L97.7 137 L99 133.8 Z" fill="#fff"/>

<!-- bolt with glow -->
<path d="{BOLT}" fill="#ffb938" filter="url(#glow)" fill-opacity="0.9"/>
<path d="{BOLT}" fill="url(#bolt)" stroke="#ff9a22" stroke-width="1.1" stroke-linejoin="round"/>
<path d="M108.6 33.5 L94 61 H101" stroke="#fff7d0" stroke-width="1.3" stroke-linecap="round" fill="none" stroke-opacity="0.9"/>

<!-- scarf -->
<g filter="url(#drop)">
  <path d="M38 142 Q100 176 162 142 L166 158 Q100 196 34 158 Z" fill="url(#scarf)"/>
</g>
<g stroke="#c8650a" stroke-opacity="0.5" stroke-width="2" fill="none" stroke-linecap="round">
  <path d="M42 149 Q100 182 158 149"/><path d="M38 154.5 Q100 190 162 154.5" stroke-opacity="0.35"/>
</g>
<g stroke="#ffe3a0" stroke-opacity="0.6" stroke-width="1.3" fill="none" stroke-linecap="round"><path d="M44 144 Q100 178 156 144"/></g>
<!-- paws -->
<g filter="url(#drop)"><g filter="url(#fuzz)">
  <ellipse cx="66" cy="178" rx="19" ry="13" fill="url(#fur)"/><ellipse cx="134" cy="178" rx="19" ry="13" fill="url(#fur)"/>
</g></g>
<g stroke="#a9bfe6" stroke-width="1.6" stroke-linecap="round" fill="none"><path d="M58 172 V182"/><path d="M66 170 V182"/><path d="M74 172 V182"/><path d="M126 172 V182"/><path d="M134 170 V182"/><path d="M142 172 V182"/></g>
<rect x="0.75" y="0.75" width="198.5" height="198.5" rx="45.5" fill="none" stroke="#ffffff" stroke-opacity="0.22" stroke-width="1.5"/>
</svg>
"""


def small() -> str:
    """Simplified for 16-48 px: no filters, fewer details, bolder shapes."""
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200" width="1024" height="1024">
<defs>
<linearGradient id="bg" x1="0.15" y1="0" x2="0.85" y2="1"><stop offset="0" stop-color="#6aa8ff"/><stop offset="0.6" stop-color="#2f62ee"/><stop offset="1" stop-color="#14297a"/></linearGradient>
<radialGradient id="fur" cx="0.5" cy="0.34" r="0.78"><stop offset="0" stop-color="#ffffff"/><stop offset="0.7" stop-color="#eef4ff"/><stop offset="1" stop-color="#bcd0f0"/></radialGradient>
<linearGradient id="bolt" x1="0.2" y1="0" x2="0.8" y2="1"><stop offset="0" stop-color="#fff0b0"/><stop offset="0.4" stop-color="#ffc84a"/><stop offset="1" stop-color="#ff8e1c"/></linearGradient>
<linearGradient id="scarf" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffcf6a"/><stop offset="1" stop-color="#f08a1c"/></linearGradient>
</defs>
<rect width="200" height="200" rx="46" fill="url(#bg)"/>
<circle cx="50" cy="64" r="26" fill="url(#fur)"/><circle cx="150" cy="64" r="26" fill="url(#fur)"/>
<circle cx="51" cy="68" r="14" fill="#9db8ee"/><circle cx="149" cy="68" r="14" fill="#9db8ee"/>
<path d="{HEAD}" fill="url(#fur)"/>
<ellipse cx="100" cy="130" rx="26" ry="19" fill="#ffffff"/>
<ellipse cx="70" cy="106" rx="12.5" ry="15" fill="#0f1c4d"/><ellipse cx="130" cy="106" rx="12.5" ry="15" fill="#0f1c4d"/>
<circle cx="65" cy="99" r="5.4" fill="#fff"/><circle cx="125" cy="99" r="5.4" fill="#fff"/><ellipse cx="50" cy="126" rx="12" ry="7" fill="#ff8fae" fill-opacity="0.6"/><ellipse cx="150" cy="126" rx="12" ry="7" fill="#ff8fae" fill-opacity="0.6"/>
<path d="M91 116 Q100 110 109 116 Q108 125 100 128 Q92 125 91 116 Z" fill="#14224a"/>
<path d="M90 133 Q100 150 110 133 Z" fill="#14224a"/><path d="M95 140 Q100 147 105 140 Z" fill="#ff8da8"/>
<path d="{BOLT}" fill="url(#bolt)" stroke="#ff9a22" stroke-width="2" stroke-linejoin="round"/>
<path d="M38 142 Q100 176 162 142 L166 158 Q100 196 34 158 Z" fill="url(#scarf)"/>
<ellipse cx="66" cy="178" rx="19" ry="13" fill="url(#fur)"/><ellipse cx="134" cy="178" rx="19" ry="13" fill="url(#fur)"/><path d="M58 172 V182 M66 170 V182 M74 172 V182 M126 172 V182 M134 170 V182 M142 172 V182" stroke="#a9bfe6" stroke-width="2" stroke-linecap="round"/>
</svg>
"""


if __name__ == "__main__":
    (OUT / "snugbolt-icon.svg").write_text(detailed())
    (OUT / "snugbolt-icon-small.svg").write_text(small())
    print("wrote snugbolt-icon.svg and snugbolt-icon-small.svg")
