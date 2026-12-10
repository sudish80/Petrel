import pathlib

MARK = """
  <defs>
    <linearGradient id="wing" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#2dd4bf"/>
      <stop offset="1" stop-color="#0284c7"/>
    </linearGradient>
    <linearGradient id="body" x1="0" y1="0" x2="1" y2="0.4">
      <stop offset="0" stop-color="#0d9488"/>
      <stop offset="1" stop-color="#0284c7"/>
    </linearGradient>
  </defs>
  <!-- far wing: long swept blade -->
  <path d="M258 242 C212 152 150 104 72 86 C122 166 178 222 234 256 Z" fill="url(#wing)" opacity="0.72"/>
  <!-- tail fork -->
  <path d="M134 276 L88 254 L104 280 L86 300 Z" fill="url(#body)"/>
  <!-- body -->
  <path d="M128 278 C205 224 302 204 374 222 C390 226 392 240 376 249 C300 286 204 296 128 278 Z" fill="url(#body)"/>
  <!-- beak -->
  <path d="M372 221 L412 233 L374 247 Z" fill="#f59e0b"/>
  <!-- eye -->
  <circle cx="353" cy="232" r="5.5" fill="#ffffff"/>
  <!-- updraft waves -->
  <g fill="none" stroke-linecap="round">
    <path d="M118 362 Q188 332 258 362 T398 362" stroke="#38bdf8" stroke-width="15" opacity="0.9"/>
    <path d="M158 408 Q228 380 298 408 T438 408" stroke="#2dd4bf" stroke-width="13" opacity="0.85"/>
    <path d="M218 450 Q278 428 338 450" stroke="#0284c7" stroke-width="11" opacity="0.75"/>
  </g>
"""

def svg_icon(bg=None, transform=""):
    bg_rect = ""
    if bg:
        bg_rect = f'<rect x="0" y="0" width="512" height="512" rx="116" fill="{bg}"/>'
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">
{bg_rect}
<g transform="{transform}">
{MARK}
</g>
</svg>
'''

def svg_full(text_fill, sub_fill):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1140 512" width="1140" height="512">
<g transform="translate(0,0) scale(0.92) translate(20,20)">
{MARK}
</g>
<text x="545" y="282" font-family="DejaVu Sans, Liberation Sans, Arial, sans-serif" font-size="118" font-weight="700" letter-spacing="-2" fill="{text_fill}">petrel</text>
<text x="550" y="338" font-family="DejaVu Sans, Liberation Sans, Arial, sans-serif" font-size="27" font-weight="600" letter-spacing="7" fill="{sub_fill}">RUST DESKTOP FRAMEWORK</text>
</svg>
'''

out = pathlib.Path(__file__).resolve().parent
out.mkdir(exist_ok=True)
(out / "logo.svg").write_text(svg_icon())
(out / "logo-app-icon.svg").write_text(svg_icon(bg="#0b1220", transform="translate(38,38) scale(0.85)"))
(out / "logo-full.svg").write_text(svg_full("#0f172a", "#64748b"))
(out / "logo-full-dark.svg").write_text(svg_full("#f1f5f9", "#94a3b8"))
print("written", sorted(p.name for p in out.iterdir()))
