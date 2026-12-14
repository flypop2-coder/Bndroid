"""Regenerate the two-page, local PDF reader sample (ReportLab 4.4.9)."""
from pathlib import Path
from math import sin, cos, pi

from reportlab.pdfgen import canvas
from reportlab.lib.colors import HexColor as color


def line(page, value, x, y, font, size, ink, *, right=False):
    page.setFont(font, size)
    page.setFillColor(color(ink))
    width = page.stringWidth(value, font, size)
    if (right and x - width < 18) or (not right and x + width > 342):
        raise ValueError("Text outside the page")
    if right:
        page.drawRightString(x, y, value)
    else:
        page.drawString(x, y, value)


def shape(page, ink, points):
    path = page.beginPath()
    path.moveTo(*points[0])
    for pt in points[1:]:
        path.lineTo(*pt)
    path.close()
    page.setFillColor(color(ink))
    page.drawPath(path, fill=1, stroke=0)


def art(page, sea):
    page.saveState()
    box = page.beginPath()
    box.roundRect(24, 229, 312, 296, 12)
    page.clipPath(box, stroke=0)
    page.setFillColor(color("#FFCCA3" if sea else "#283F7C"))
    page.rect(24, 229, 312, 296, fill=1, stroke=0)
    page.setFillColor(color("#F86140" if sea else "#FEF1CA"))
    page.circle(238 if sea else 116, 439 if sea else 446, 49 if sea else 40, fill=1, stroke=0)
    if sea:
        for i, ink in enumerate(("#102F56", "#086479", "#118899", "#27ABA9", "#93DECA", "#F4FCE7",
                                 "#E8A26E", "#F9BD83")):
            y = 390 - i*19
            edge = [(x, y + 9*sin(x/45 + i*.47) + (.12*x if i > 3 else 0)) for x in range(20, 346, 2)]
            shape(page, ink, [(20, 226)] + edge + [(346, 226)])
        for i in range(9):
            x = 190 + 6*i + 11*sin(i/3)
            y = 382 - 14*i
            page.setStrokeColor(color("#FFF3C9"))
            page.setLineWidth(1.8)
            page.line(x, y, x+20+12*cos(i), y)
        for x, y in ((70, 457), (95, 468), (125, 462)):
            page.setStrokeColor(color("#213449"))
            page.setLineWidth(1.9)
            page.bezier(x-11, y+5, x-6, y+5, x-2, y+3, x, y-2)
            page.bezier(x, y-2, x+3, y+3, x+6, y+4, x+10, y+4)
    else:
        for i in range(31):
            x, y = 33 + i*107 % 301, 366 + i*61 % 145
            page.circle(x, y, .7 if i%3 else 1.2, stroke=0, fill=1)
        shape(page, "#586DA5", [(22, 328), (22, 405), (68, 381), (102, 412), (158, 348), (314, 432),
                                 (338, 402), (338, 328)])
        shape(page, "#B284A5", [(64, 326), (205, 473), (238, 432), (252, 438), (339, 353), (339, 326)])
        shape(page, "#F7CCBA", [(139, 404), (205, 473), (238, 432), (252, 438), (287, 404), (250, 420),
                                 (232, 410), (211, 437), (183, 409), (185, 426)])
        shape(page, "#38477F", [(205, 472), (177, 389), (194, 393), (162, 333), (66, 326)])
        shape(page, "#192E58", [(20, 229), (20, 386), (101, 338), (206, 319), (308, 369), (338, 374),
                                 (338, 226)])
        shape(page, "#668AC1", [(23, 325), (339, 325), (339, 225), (23, 225)])
        shape(page, "#475E9F", [(82, 324), (191, 229), (311, 324)])
        for i in range(33):
            page.setStrokeColor(color("#C0D5E2" if i%2 else "#A3C2EA"))
            page.setLineWidth(1.2)
            x, y = 34 + 77*i%273, 244 + 19*i%77
            page.line(x, y, x+17+10*sin(i*pi/5), y)
        for x, h in ((20, 77), (36, 90), (57, 64), (86, 31), (300, 42), (323, 72), (340, 86)):
            for t in (0, 15, 28):
                shape(page, "#192E58", [(x-19, 211+t/2), (x, 206+h+t), (x+19, 211+t/2)])
    page.restoreState()


def draw(page, sea):
    ink = "#183C43" if sea else "#172A53"
    accent = "#B5442B" if sea else "#405FAC"
    page.setFillColor(color("#FFF5E6" if sea else "#F2F5FC"))
    page.rect(0, 0, 360, 650, stroke=0, fill=1)
    line(page, "BNDROID    /    FIELD NOTES", 24, 614, "Helvetica-Bold", 10, accent)
    line(page, "02" if sea else "01", 335, 614, "Helvetica-Bold", 12, accent, right=True)
    line(page, "Pacific cove" if sea else "Alpine lake", 23, 554, "Times-Bold", 47, ink)
    art(page, sea)
    line(page, "DUSK     /     18:40" if sea else "DAWN     /     05:20", 24, 196, "Helvetica-Bold", 10, accent)
    lines = ("By sunset the tide has almost reached",
             "our footprints. Three gulls turn inland.",
             "We leave the path to the crabs.") if sea else (
             "Before the first boat leaves the dock,",
             "a mountain and its reflection share",
             "a single line of blue water.")
    for i, sentence in enumerate(lines):
        line(page, sentence, 24, 162 - i*24, "Times-Roman", 18, ink)
    page.setStrokeColor(color(accent))
    page.setLineWidth(.65)
    page.line(24, 74, 336, 74)
    line(page, "End of the walk" if sea else "Next stop", 24, 43, "Helvetica", 12, ink)
    line(page, "2 / 2" if sea else "Pacific cove  >", 336, 43, "Helvetica-Bold", 12, ink, right=True)
    page.showPage()


if __name__ == "__main__":
    out = Path(__file__).resolve().parents[3] / "output/pdf/field-notes.pdf"
    out.parent.mkdir(parents=True, exist_ok=True)
    document = canvas.Canvas(str(out), pagesize=(360, 650), invariant=1, pageCompression=1)
    document.setTitle("Field notes")
    document.setAuthor("Bndroid")
    for ocean in (False, True):
        draw(document, ocean)
    document.save()
