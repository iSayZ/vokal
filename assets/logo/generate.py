#!/usr/bin/env python3
"""Génère les variantes du logo Vokal (SVG 1024×1024, grille d'icône macOS)."""
import os

OUT = os.path.dirname(os.path.abspath(__file__))

# Grille macOS : forme de 824 px centrée, rayon ~185 px, ombre portée légère.
SHAPE = 'x="100" y="100" width="824" height="824" rx="186" ry="186"'
SHADOW = '''<filter id="shadow" color-interpolation-filters="sRGB" x="-20%" y="-20%" width="140%" height="140%">
  <feDropShadow dx="0" dy="12" stdDeviation="14" flood-color="#000" flood-opacity="0.30"/>
</filter>'''
GLOSS = '''<radialGradient id="gloss" cx="30%" cy="12%" r="80%">
  <stop offset="0" stop-color="#fff" stop-opacity="0.28"/>
  <stop offset="0.55" stop-color="#fff" stop-opacity="0"/>
</radialGradient>'''


def v_wave_bars(fill):
    """Barres d'onde sonore dont les centres dessinent un « V »."""
    n, left, right = 9, 282, 742
    top, bottom = 322, 690
    heights = [120, 190, 150, 230, 160, 230, 150, 190, 120]
    w = 40
    step = (right - left) / (n - 1)
    out = []
    for i in range(n):
        x = left + i * step
        t = 1 - abs(x - 512) / (512 - left)          # 0 aux bords, 1 au centre
        cy = top + (bottom - top) * t
        h = heights[i]
        out.append(
            f'<rect x="{x - w / 2:.1f}" y="{cy - h / 2:.1f}" width="{w}" height="{h}" '
            f'rx="{w / 2}" fill="{fill}"/>'
        )
    return "\n  ".join(out)


def svg(defs, body, gloss=1.0, grain=0.0):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
<defs>
{SHADOW}
{GLOSS}
{defs}
</defs>
<g filter="url(#shadow)">
  <rect {SHAPE} fill="url(#bg)"/>
</g>
<rect {SHAPE} fill="url(#gloss)" opacity="{gloss}"/>
<clipPath id="shape"><rect {SHAPE}/></clipPath>
<filter id="grain" color-interpolation-filters="sRGB" x="0" y="0" width="100%" height="100%">
  <feTurbulence type="fractalNoise" baseFrequency="0.9" numOctaves="2" seed="7"/>
  <feColorMatrix type="saturate" values="0"/>
</filter>
<rect x="0" y="0" width="1024" height="1024" filter="url(#grain)" clip-path="url(#shape)" opacity="{grain}"/>
  {body}
</svg>
'''


VARIANTS = {
    # A — onde en V blanche sur dégradé violet → bleu → cyan.
    "a-onde-v": svg(
        '''<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
  <stop offset="0" stop-color="#8B5CF6"/>
  <stop offset="0.5" stop-color="#4F46E5"/>
  <stop offset="1" stop-color="#06B6D4"/>
</linearGradient>''',
        v_wave_bars("#FFFFFF"),
    ),
    # B — onde en V néon sur fond nuit.
    "b-onde-v-nuit": svg(
        '''<radialGradient id="bg" cx="50%" cy="30%" r="85%">
  <stop offset="0" stop-color="#2A2470"/>
  <stop offset="0.6" stop-color="#14123A"/>
  <stop offset="1" stop-color="#08080F"/>
</radialGradient>
<linearGradient id="neon" gradientUnits="userSpaceOnUse"
  x1="260" x2="764" y1="0" y2="0">
  <stop offset="0" stop-color="#C084FC"/>
  <stop offset="0.5" stop-color="#818CF8"/>
  <stop offset="1" stop-color="#22D3EE"/>
</linearGradient>
<filter id="glow" color-interpolation-filters="sRGB" x="-30%" y="-30%" width="160%" height="160%">
  <feGaussianBlur stdDeviation="18" result="b"/>
  <feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>
</filter>''',
        f'<g filter="url(#glow)">\n  {v_wave_bars("url(#neon)")}\n</g>',
        gloss=0.0,
        grain=0.07,
    ),
    # C — « V » plein, tracé arrondi, sur dégradé corail → violet.
    "c-v-trait": svg(
        '''<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
  <stop offset="0" stop-color="#FB7185"/>
  <stop offset="0.55" stop-color="#A855F7"/>
  <stop offset="1" stop-color="#6366F1"/>
</linearGradient>''',
        '''<path d="M318 330 L512 702 L706 330" fill="none" stroke="#fff" stroke-width="112"
    stroke-linecap="round" stroke-linejoin="round"/>
''',
    ),
}

for name, content in VARIANTS.items():
    with open(os.path.join(OUT, f"{name}.svg"), "w") as f:
        f.write(content)
    print(name)
