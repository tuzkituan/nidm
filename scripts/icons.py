#!/usr/bin/env python3
"""Renders the PNG icons from the SVGs in assets/ (needs librsvg's Python bindings)."""
from pathlib import Path

import cairo
import gi

gi.require_version("Rsvg", "2.0")
from gi.repository import Rsvg  # noqa: E402

root = Path(__file__).resolve().parent.parent
app = root / "assets/io.github.tuzkituan.nidm.svg"
tray = root / "assets/tray.svg"


def render(svg, size, out):
    handle = Rsvg.Handle.new_from_file(str(svg))
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, size, size)
    rect = Rsvg.Rectangle()
    rect.x, rect.y, rect.width, rect.height = 0, 0, size, size
    handle.render_document(cairo.Context(surface), rect)
    surface.write_to_png(str(out))


render(app, 256, root / "assets/nidm.png")
render(tray, 64, root / "assets/tray.png")
for s in (16, 32, 48, 128):
    render(app, s, root / f"extension/public/icon/{s}.png")
