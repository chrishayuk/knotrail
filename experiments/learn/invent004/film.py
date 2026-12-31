"""Optional silent motion graphic, rendered from the recorded experimental receipts on macOS."""

import json
import subprocess
import sys
from functools import lru_cache
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

w, h, fps = 1920, 1080, 24
green = "#113e35"
ink = "#10372f"
paper = "#f6f5ed"
mint = "#d4f9aa"
amber = "#ffae6d"
pale = "#c7ded6"
faint = "#3b6256"


def read(f):
    return json.loads(Path("results/" + f + ".json").read_text())


audit = read("audit")
steps = read("power")["steps"][0]
trace = audit["power"]["audit"]["reports"][-2]
failure = next(r for r in read("retry")["counterfactual"] if r["before"][0] is None)
neg = audit["squaretimes"]["audit"]["reports"][-2]
assert (
    trace["input"] == [3, 4]
    and trace["answer"] == 81
    and failure["failed"]["args"] == [2, 32]
)


@lru_cache(None)
def face(size, style):
    root = "/System/Library/Fonts/"
    if style == "title":
        return ImageFont.truetype(root + "Supplemental/Georgia.ttf", size)
    if style == "mono":
        return ImageFont.truetype(root + "Menlo.ttc", size)
    return ImageFont.truetype(
        root + "Avenir Next.ttc", size, index=2 if style == "bold" else 5
    )


def label(x, y, t, size=42, c=paper, style="bold", align="lm", maxw=1690):
    if "←" in t or "→" in t:
        style = "mono"
    font = face(size, style)
    length = font.getlength(t)
    if length > maxw:
        font = face(int(maxw / length * size), style)
    draw.text((x, y), t, font=font, anchor=align, fill=c)


def box(x, y, a, b, c=green, border=faint):
    draw.rounded_rectangle((x, y, a, b), radius=25, fill=c, outline=border, width=2)


def arrow(x, y):
    draw.line((x - 39, y, x + 36, y), fill=mint, width=4)
    draw.line([(x + 18, y - 16), (x + 36, y), (x + 18, y + 16)], fill=mint, width=4)


def show(value):
    return str(value).replace("-", "−")


def unit(x):
    return max(0, min(1, x))


def ease(x):
    return 1 - (1 - unit(x)) ** 3


def top(i, t, sub):
    label(110, 208, t, 86, paper, "title")
    label(112, 322, sub, 40, pale, "normal")
    label(1808, 78, f"{i + 1:02d}  /  07", 28, mint, "mono", "rm")


def foot(a):
    label(112, 944, a, 37, pale, "normal")


def card(x, y, W, H, tag, text, active=False, size=68):
    box(x, y, x + W, y + H, mint if active else green, mint if active else faint)
    label(x + 32, y + 51, tag, 26, ink if active else pale, "mono", maxw=W - 64)
    label(
        x + 32, y + H * 0.64, text, size, ink if active else paper, "bold", maxw=W - 64
    )


def ribbon(t, tags):
    for j, (a, b) in enumerate(tags):
        dx = 24 * int(100 * (1 - ease((t - j * 0.48) / 0.6))) / 100
        card(112 + 444 * j, 453 + dx, 364, 286, a, b, t > j * 0.48 + 0.6)


bg = Image.new("RGB", (w, h), ink)
draw = ImageDraw.Draw(bg)
for x in range(10, w, 32):
    for y in range(391, 884, 32):
        draw.ellipse((x, y, x + 2, y + 2), fill=faint)
draw.line([(116, 95), (116, 57), (116, 76), (135, 76), (154, 57)], mint, 6)
draw.line([(135, 76), (154, 95)], mint, 6)
draw.ellipse((148, 51, 160, 63), fill=amber)
label(184, 78, "Knotrail Learn", 34)
label(510, 78, "INVENT    /    EXPERIMENTAL REPLAY", 26, pale, "mono")
draw.line((112, 135, 1808, 135), faint, 2)


def render(i, t):
    global draw
    pic = bg.copy()
    draw = ImageDraw.Draw(pic)
    if i == 0:
        top(
            i,
            "Could it invent multiplication?",
            "I gave the learner four examples of powers. It never saw a multiplication lesson.",
        )
        ribbon(
            t,
            [(f"INPUT   {a}, {b}", f"→  {c}") for a, b, c in read("power")["lessons"]],
        )
        foot(
            "INVENT-004   /   Each lesson contained two inputs and the required answer."
        )
    elif i == 1:
        top(
            i,
            "A tiny language with no loop instruction",
            "The learner could copy, add, subtract, test for zero and choose where to go next.",
        )
        card(112, 446, 483, 302, "SUPPLIED", "3 registers")
        card(715, 446, 483, 302, "EXECUTION LIMIT", "96 steps per call")
        card(1315, 446, 493, 302, "PROGRAM SIZE", "3 + 3", t > 2)
        arrow(654, 600)
        arrow(1255, 600)
        foot("We allowed a caller and one helper, each with up to three instructions.")
    elif i == 2:
        top(
            i,
            "The search kept 719 possible helpers",
            "Programs were grouped by their outputs on 49 unlabelled inputs.",
        )
        k = int(ease(t / 4.4) * 719)
        for j in range(719):
            x = 113 + j % 40 * 24
            y = 419 + j // 40 * 23
            draw.rounded_rectangle(
                (x, y, x + 15, y + 15),
                3,
                fill=amber
                if k > j == steps["selection"]["index"]
                else mint
                if k > j
                else faint,
            )
        card(
            1150,
            445,
            652,
            317,
            "HELPER–CALLER PAIRS",
            f"{k * steps['per_helper']:,}",
            k == 719,
        )
        foot(
            "One retained helper enabled a complete answer on the probe grid in this run."
        )
    elif i in [3, 4]:
        child = i == 3
        if child:
            top(
                i,
                "The helper multiplies in a loop",
                "To multiply 3 by 4, it counted down from 3 and added 4 each time.",
            )
            seq = [0, 4, 8, 12]
            labels = ["R0 = 0 ?", "R0 ← R0 − 1", "R2 ← R2 + 4"]
        else:
            top(
                i,
                "The caller runs a second loop",
                "To calculate 3 to the fourth power, it invoked that helper four times.",
            )
            seq = [1] + [r["answer"] for r in trace["calls"]]
            labels = ["R1 = 0 ?", "R1 ← R1 − 1", "R2 ← call(3, R2)"]
        u = unit((t - 0.45) / 4.6) * (len(seq) - 1) * 3
        j = int(u)
        for m, k in enumerate(labels):
            card(
                112 + 443 * m,
                442,
                363,
                221,
                ["EXIT IF TRUE", "DECREMENT", "UPDATE"][m],
                k,
                j % 3 == m,
                40,
            )
            if m != 2:
                arrow(515 + m * 443, 550)
        draw.line(
            [(1178, 664), (1178, 743), (295, 743), (295, 671)], fill=mint, width=4
        )
        draw.polygon([(295, 665), (281, 689), (309, 689)], mint)
        card(1454, 442, 354, 301, "RESULT  R2", str(seq[j // 3]), t >= 5.04, 102)
        label(
            682,
            818,
            "   →   ".join(str(s) for s in seq[: 1 + j // 3]),
            42,
            mint,
            "mono",
            "mm",
        )
        foot(
            "Fresh checks after reopening      "
            + ("256 / 256   products" if child else "24 / 24   powers")
        )
    elif i == 5:
        top(
            i,
            "What if discovery cannot use the helper?",
            "In INVENT-002, we taught the product first and varied its promotion permission.",
        )
        card(
            112,
            450,
            790,
            291,
            "NO HELPER    /    1,304,172 PROGRAMS",
            "0 matches",
            False,
        )
        card(
            997,
            450,
            810,
            291,
            "PRODUCT    /    2,352,564 PROGRAMS",
            "4 complete fits",
            t > 1.8,
        )
        foot(
            "The saved product still runs. Supplying unrelated addition also gave zero fits."
        )
    else:
        top(
            i,
            "Two ways to multiply. Only one worked here.",
            "Both gave the same 49 answers in 490 steps. The difference appeared inside a call.",
        )
        first = failure["failed"]["args"]
        card(112, 442, 467, 308, "LAST CALL FOR 2⁶", f"{first[0]} × {first[1]}")
        arrow(638, 593)
        card(704, 442, 496, 308, "COUNT DOWN 32", "97 steps", False)
        card(1268, 442, 540, 308, "COUNT DOWN 2", "7 steps", t > 2.2)
        if t > 1:
            label(950, 804, "Over the 96-step limit", 32, amber, "bold", "mm")
        if t > 2.2:
            label(1537, 804, "Returns 64", 32, mint, "bold", "mm")
        foot(
            "Reconsidering one tied helper restored the power program without another lesson."
        )
    for k in range(7):
        a = 112 + k * 244
        draw.line((a, 1026, a + 231, 1026), faint, 6)
        if k <= i:
            draw.line(
                (a, 1026, a + 231 * (unit(t / 6) if k == i else 1), 1026), mint, 6
            )
    return pic


if __name__ == "__main__":
    if len(sys.argv) == 1:
        sheet = Image.new("RGB", (1280, 1440), ink)
        for i in range(7):
            sheet.paste(render(i, 5.5).resize((640, 360)), (i % 2 * 640, i // 2 * 360))
        sheet.save("/private/tmp/inv4-sample.png")
    else:
        cmd = [
            "ffmpeg",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgb24",
            "-video_size",
            "1920x1080",
            "-framerate",
            str(fps),
            "-i",
            "-",
            "-an",
            "-c:v",
            "libx264",
            "-threads",
            "3",
            "-crf",
            "17",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            sys.argv[1],
        ]
        with subprocess.Popen(cmd, stdin=subprocess.PIPE) as proc:
            for frame in range(7 * 6 * fps):
                i, r = divmod(frame, 6 * fps)
                pic = render(i, r / fps)
                if r < 8 and i:
                    pic = Image.blend(render(i - 1, 6), pic, r / 8)
                proc.stdin.write(pic.tobytes())
            proc.stdin.close()
            assert proc.wait() == 0
