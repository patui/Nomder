#!/usr/bin/env python3
"""Real native W1 integration acceptance via the Nomder executable, not a unit test.

Run from tests/ or supply --helper-dir pointing
to the checkout's tests directory. Supply fresh Linux tooling Release binary.
This exercises synthetic documents only and writes isolated per-case state.
No claim about Windows OS IME, product-complete WYSIWYG, or physical GPU.
"""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import runpy
import time

from PIL import Image

BOM = b"\xef\xbb\xbf"
MIXED = (
    "**中文**\r\n\r\n"
    "# Heading text\r\n\r\n"
    "Visible *emphasis* and **bold**\r\n\r\n"
    "Don't lose R&D: **keep** 2--3 ...\r\n\r\n"
    "```rust\r\nfn f() {}\r\n```\r\n\r\n"
    "<raw@example.invalid>\r\n"
)
VISIBLE = MIXED.replace("**中文**", "中文").replace("# Heading text", "Heading text").replace("*emphasis*", "emphasis").replace("**bold**", "bold").replace("**keep**", "keep").replace("```rust\r\nfn f() {}\r\n```", "fn f() {}")
SCREEN = (1120, 860)
STYLE_RUN = "HHHHHHHH"
STYLE_RAW = f"# {STYLE_RUN}\n\n{STYLE_RUN}\n\n**{STYLE_RUN}**\n\n{STYLE_RUN}\n\n"
STYLE_VISIBLE = STYLE_RAW.replace("# ", "").replace("**", "")

# Bound to the repository's tested tooling helpers in main().
Inspector = node = until = key = screenshot = None


def field(ui):
    return until(lambda: node(ui, "input"), "native editor field absent")


def lf(s):
    # Inspector platforms may normalize line separators in exposed text. Disk
    # assertions never normalize bytes, and selection checks use unambiguous
    # first- or last-line bytes in the stated live input model.
    return s.replace("\r\n", "\n")


def display(ui, expected):
    last = {}
    def check():
        candidate = node(ui, "input")
        if not candidate:
            return None
        last.update(candidate)
        return candidate if lf(candidate.get("text") or "") == lf(expected) else None
    try:
        return until(check, "native editor text differs", seconds=8)
    except AssertionError as e:
        raise AssertionError((expected, last.get("text"), last.get("selection"))) from e


def selected(ui, expected):
    last = {}
    def check():
        n = node(ui, "input")
        if not n:
            return None
        last.update(n)
        return n if n.get("selection") == expected else None
    try:
        return until(check, "native input anchor/focus mismatch", seconds=8)
    except AssertionError as e:
        raise AssertionError((expected, last.get("selection"), last.get("text"))) from e


def event(ui, **kwargs):
    return ui.rpc("input", {"events": [dict(t=0, **kwargs)]}, timeout=30)


def exact(path, raw):
    actual = path.read_bytes()
    assert actual == BOM + raw.encode("utf-8"), (str(path), actual, raw)


def file_stamp(path):
    s = path.stat()
    return dict(inode=s.st_ino, size=s.st_size, mtime_ns=s.st_mtime_ns)


def save(ui, path, raw):
    # Route through ordinary user-facing Ctrl+S while the document is active.
    key(ui, "s", cmd=True)
    until(lambda: path.read_bytes() == BOM + raw.encode("utf-8"), f"Save did not produce exact source bytes at {path.name}", seconds=10)


def mode(ui, name, expected=None):
    target = until(lambda: node(ui, f"mode-{name}"), f"mode-{name} button absent")
    assert not target.get("disabled"), (name, target)
    ui.tap(f"mode-{name}")
    if expected is not None:
        display(ui, expected)
    elif name == "preview":
        # Preview is the read-only view: readiness means no editable input.
        until(lambda: not node(ui, "input"), f"mode-{name}: source/live input remained exposed")
    else:
        # #165: expected=None on an editable mode (Source/Live/Split) only means
        # "no particular display string is required" (e.g. native table cells
        # own their text). Wait for the requested mode's own projection and its
        # active input instead of treating a missing string as read-only.
        projection = {"live": "live-viewport", "editor": "gutter-numbers", "split": "gutter-numbers"}.get(name)
        def editable_ready():
            if projection and not node(ui, projection):
                return None
            if name == "live" and node(ui, "gutter-numbers"):
                return None
            return node(ui, "input")
        until(editable_ready, f"mode-{name}: editable {name} input/projection not presented")


def tap_x_y(ui, x, y):
    # Single click in rendered glyph area (no model-position injection).
    event(ui, type="tap", x=x, y=y)


def place_inside_first_cjk(ui, visible):
    display(ui, visible)
    # Click the real field, command-Home to start, then advance one visible
    # grapheme. The editable Live input owns the display-domain UTF-8 offsets.
    ui.tap("input")
    key(ui, "Home", cmd=True)
    selected(ui, [0, 0])
    key(ui, "Right")
    # 中 is one scalar and one grapheme, 3 UTF-8 bytes.
    selected(ui, [3, 3])


def idle(ui):
    ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=17)


def edit_case(binary, output):
    run = output / "edit"
    run.mkdir()
    path = run / "Mixed.md"
    path.write_bytes(BOM + MIXED.encode("utf-8"))
    before = file_stamp(path)
    visible_after_paste = VISIBLE.replace("中文", "中好文", 1)
    raw_after_paste = MIXED.replace("中文", "中好文", 1)
    raw_after_ime = MIXED.replace("中文", "中新好文", 1)
    visible_after_ime = VISIBLE.replace("中文", "中新好文", 1)
    with Inspector(binary, run / "host", [path], watching=False, autosave=False,
                   size=SCREEN, duration=180, scale=1, theme="light") as ui:
        ui.rpc("hello", timeout=45)
        mode(ui, "live", VISIBLE)
        # Every source literal in unsupported blocks remains exposed.
        live = display(ui, VISIBLE)
        assert "```rust" not in live["text"] and "fn f() {}" in live["text"] and "<raw@example.invalid>" in live["text"]
        first = screenshot(ui, run / "mixed-live.png")
        clip_input(ui, run / "mixed-live.png", run / "mixed-live-input.png")
        mode(ui, "editor", MIXED)
        second = screenshot(ui, run / "mixed-source.png")
        clip_input(ui, run / "mixed-source.png", run / "mixed-source-input.png")
        with Image.open(run / "mixed-live-input.png") as a, Image.open(run / "mixed-source-input.png") as b:
            assert any(hi-lo > 100 for lo,hi in a.getextrema()), "live input crop has no actual text contrast"
            assert any(hi-lo > 100 for lo,hi in b.getextrema()), "source input crop has no actual text contrast"
            assert a.size != b.size or a.tobytes() != b.tobytes(), "actual input pixels did not change"
        assert first != second, "mode switches did not change actual window pixels"
        mode(ui, "preview")
        mode(ui, "live", VISIBLE)
        idle(ui)
        exact(path, MIXED)
        assert file_stamp(path) == before, "opening/mode switches unexpectedly wrote the canonical file"

        place_inside_first_cjk(ui, VISIBLE)
        event(ui, type="paste", text="好")
        display(ui, visible_after_paste)
        selected(ui, [6, 6])
        assert not node(ui, "live-pending"), "ordinary CJK insertion was refused"
        exact(path, MIXED)
        save(ui, path, raw_after_paste)
        after_paste_stamp = file_stamp(path)
        mode(ui, "editor", raw_after_paste)
        mode(ui, "live", visible_after_paste)

        # Real Rune IME event replay: preedit is visible but not persisted.
        place_inside_first_cjk(ui, visible_after_paste)
        event(ui, type="ime", preedit="新", cursor=[3, 3])
        display(ui, visible_after_ime)
        exact(path, raw_after_paste)
        assert file_stamp(path) == after_paste_stamp, "IME preedit wrote canonical file"
        preedit = screenshot(ui, run / "native-preedit.png")
        event(ui, type="ime", preedit="")
        display(ui, visible_after_paste)
        exact(path, raw_after_paste)
        assert file_stamp(path) == after_paste_stamp, "canceled composition wrote canonical file"
        assert file_stamp(path) != before, "accepted insertion did not really write the file"

        place_inside_first_cjk(ui, visible_after_paste)
        event(ui, type="ime", preedit="新", cursor=[3, 3])
        event(ui, type="ime", commit="新")
        display(ui, visible_after_ime)
        selected(ui, [6, 6])
        assert not node(ui, "live-pending"), "ordinary CJK IME commit was refused"
        exact(path, raw_after_paste)
        save(ui, path, raw_after_ime)

        # Undo/Redo is the canonical history, not a second visible-buffer history.
        # The operation here is initiated in Source after leaving Live; redo in Live.
        mode(ui, "editor", raw_after_ime)
        ui.tap("input")
        key(ui, "z", cmd=True)
        display(ui, raw_after_paste)
        save(ui, path, raw_after_paste)
        mode(ui, "live", visible_after_paste)
        ui.tap("input")
        key(ui, "z", cmd=True, shift=True)
        display(ui, visible_after_ime)
        save(ui, path, raw_after_ime)
        # The previous paste must also be a single independent canonical edit.
        mode(ui, "editor", raw_after_ime)
        ui.tap("input")
        key(ui, "z", cmd=True)
        display(ui, raw_after_paste)
        key(ui, "z", cmd=True)
        display(ui, MIXED)
        save(ui, path, MIXED)
        mode(ui, "live", VISIBLE)
        screenshot(ui, run / "mixed-after-undo.png")

    # True mixture of mode switches and persistence; restart uses a distinct host
    # but the same saved file and state so reopening must expose the accepted bytes.
    with Inspector(binary, run / "reopen", [path], watching=False, autosave=False,
                   state=run / "host" / "state", size=SCREEN, scale=1, theme="light") as ui:
        ui.rpc("hello", timeout=45)
        mode(ui, "editor", MIXED)
        mode(ui, "live", VISIBLE)
        exact(path, MIXED)
    return dict(before_stamp=before, after_stamp=file_stamp(path), source_after_paste=raw_after_paste,
                source_after_ime=raw_after_ime, source_final_sha256=hashlib.sha256(path.read_bytes()).hexdigest(),
                native_preedit_pixel_hash=preedit)


def refusal_case(binary, output):
    run = output / "structural-refusal"
    run.mkdir()
    raw = "# Heading\r\n\r\n**中文**"
    shown = "Heading\r\n\r\n中文"
    path = run / "Refusal.md"
    path.write_bytes(BOM + raw.encode())
    before = file_stamp(path)
    attempted = "Attempted replacement across blocks"
    with Inspector(binary, run / "host", [path], watching=False, autosave=False,
                   size=SCREEN, scale=1, theme="light") as ui:
        ui.rpc("hello", timeout=45)
        mode(ui, "live", shown)
        ui.tap("input")
        key(ui, "Home", cmd=True)
        selected(ui, [0, 0])
        key(ui, "a", cmd=True)
        sel = field(ui).get("selection")
        assert sel in ([0, len(shown.encode())], [0, len(lf(shown).encode())]), ("whole visible document not actually selected", sel)
        event(ui, type="paste", text=attempted)
        banner = until(lambda: node(ui, "live-pending"), "ambiguous structural edit did not produce a visible recovery banner")
        x, y, w, h = banner["rect"]
        assert banner.get("opacity", 1) > .5 and w > 0 and h > 0 and 0 <= x < SCREEN[0] and 0 <= y < SCREEN[1], banner
        display(ui, shown)
        normal_hash = screenshot(ui, run / "refusal-pending.png")
        key(ui, "s", cmd=True)
        idle(ui)
        # The UI must still expose a pending action or explicitly block Save.
        assert node(ui, "live-pending"), "Save silently cleared unresolved attempted input"
        exact(path, raw)
        assert file_stamp(path) == before, "refused edit caused a real disk write"
        discard = until(lambda: node(ui, "live-discard"), "pending input has no explicit discard action")
        assert not discard.get("disabled"), discard
        ui.tap("live-discard")
        until(lambda: not node(ui, "live-pending"), "explicit discard did not clear pending UI")
        display(ui, shown)
        exact(path, raw)
        assert screenshot(ui, run / "refusal-discarded.png") != normal_hash, "pending/discard state was not reflected by window pixels"
        mode(ui, "editor", raw)
        exact(path, raw)
        assert file_stamp(path) == before
    return dict(selection=sel, attempted=attempted, exact_bytes_preserved=True,
                file_write_avoided=True, banner_pixel_hash=normal_hash)


def read_only_autosave_case(binary, output):
    run = output / "readonly-autosave"
    run.mkdir()
    path = run / "ReadOnly.md"
    path.write_bytes(BOM + MIXED.encode())
    before = file_stamp(path)
    with Inspector(binary, run / "host", [path], watching=False, autosave=True,
                   size=SCREEN, scale=1, theme="light") as ui:
        ui.rpc("hello", timeout=45)
        mode(ui, "live", VISIBLE)
        mode(ui, "editor", MIXED)
        mode(ui, "preview")
        mode(ui, "live", VISIBLE)
        place_inside_first_cjk(ui, VISIBLE)
        event(ui, type="ime", preedit="无", cursor=[3, 3])
        display(ui, VISIBLE.replace("中文", "中无文", 1))
        time.sleep(2)  # preedit must not enter the autosave queue
        exact(path, MIXED)
        event(ui, type="ime", preedit="")
        display(ui, VISIBLE)
        time.sleep(2)
        exact(path, MIXED)
        assert file_stamp(path) == before, "typing-free transitions or canceled IME wrote source with autosave ON"
    return dict(no_disk_write=True, autosave_enabled=True, canceled_ime_preserved_bytes=True)


def clip_input(ui, full, dest):
    """Extract the *actual* native input pixels from captured full Vulkan frame.

    Use reported window points and observed image dimensions rather than assuming
    that declared scale and PNG resolution happen to agree. Fails if not inside
    a real screenshot. Margin avoids scrollbar/footer and chrome interference.
    """
    x, y, w, h = field(ui)["rect"]
    with Image.open(full) as im:
        im = im.convert("RGB")
        sx, sy = im.width / ui.size[0], im.height / ui.size[1]
        assert .9 <= sx <= 2.1 and abs(sx - sy) < .02, (im.size, ui.size)
        box = (round((x + 1) * sx), round((y + 1) * sy),
               min(im.width, round((x + w - 24) * sx)),
               min(im.height, round((y + min(h - 4, 420)) * sy)))
        assert 0 <= box[0] < box[2] <= im.width and 0 <= box[1] < box[3] <= im.height, box
        im.crop(box).save(dest)
    return box


def ink_bands(path):
    """Independent measurable glyph shape data; no inspector style claims.

    Test document consists only of equal repeated capital H runs separated by
    blank lines. Compare per-band height, total ink mass and width; a highlight
    or caret alone cannot satisfy the four measured glyph-band checks. Actual
    image rows estimate background from the right quarter, excluding scrollbar.
    """
    with Image.open(path) as img:
        im = img.convert("RGB")
        width, height = im.size
        pixels = im.load()
        rows = []
        for y in range(height):
            # Uniform color at end of row: same field, no glyphs expected.
            bg = Counter(pixels[x, y] for x in range(3*width//4, width)).most_common(1)[0][0]
            ink = []
            for x in range(0, 3*width//4):
                p = pixels[x, y]
                # Threshold intentionally rejects antialiasing fringes and a
                # weak shadow. Compare opaque text-shaped contrast.
                if max(abs(a-b) for a, b in zip(p, bg)) >= 75:
                    ink.append(x)
            # 8 Hs make a broad stroke row; lone blinking caret cannot qualify.
            if len(ink) >= 12:
                rows.append((y, min(ink), max(ink), len(ink)))
        groups = []
        for row in rows:
            if not groups or row[0] - groups[-1][-1][0] > 3:
                groups.append([])
            groups[-1].append(row)
        bands = [dict(top=g[0][0], bottom=g[-1][0], height=g[-1][0]-g[0][0]+1,
                      left=min(r[1] for r in g), right=max(r[2] for r in g),
                      width=max(r[2] for r in g)-min(r[1] for r in g)+1,
                      mass=sum(r[3] for r in g))
                 for g in groups if g[-1][0]-g[0][0] >= 5]
    assert len(bands) == 4, ("expected four separately rendered H-run bands", bands, str(path))
    return bands


def style_case(binary, output, scale):
    run = output / f"styles-{scale:g}x"
    run.mkdir()
    path = run / "StyleProof.md"
    path.write_bytes(STYLE_RAW.encode())
    with Inspector(binary, run / "host", [path], watching=False, autosave=False,
                   size=SCREEN, scale=scale, theme="light") as ui:
        ui.rpc("hello", timeout=45)
        mode(ui, "live", STYLE_VISIBLE)
        # Remove caret from measured glyph rows. There are two trailing blank
        # lines; normal field input/keyboard (not a state injection).
        ui.tap("input")
        key(ui, "End", cmd=True)
        selected(ui, [len(STYLE_VISIBLE.encode())] * 2)
        idle(ui)
        full = run / "actual.png"
        shot = screenshot(ui, full)
        crop = run / "native-input-crop.png"
        box = clip_input(ui, full, crop)
        bands = ink_bands(crop)
        heading, plain, bold, plain2 = bands
        # Secondary plain line refutes incorrect alignment/capture. Raster
        # subpixel offsets vary slightly by y, hence modest nonzero tolerances.
        assert abs(plain["height"] - plain2["height"]) <= 2, bands
        assert abs(plain["width"] - plain2["width"]) <= 3, bands
        assert .80 <= plain["mass"] / plain2["mass"] <= 1.25, bands
        assert heading["height"] >= plain["height"] * 1.22, ("heading did not actually grow", bands)
        assert bold["mass"] >= plain["mass"] * 1.12, ("bold had insufficient real ink increase", bands)
        assert heading["right"] > heading["left"] and bold["right"] > bold["left"], bands
        assert all(bands[i]["bottom"] < bands[i+1]["top"] for i in range(3))

        # Hit test via measured image geometry (not guessed monospace advances):
        # use the midpoint of the first run near its second or third glyph.
        # Convert observed pixel crop to actual window points before pointer.
        with Image.open(full) as im:
            sx, sy = im.width / SCREEN[0], im.height / SCREEN[1]
        target = heading
        py = (box[1] + (target["top"] + target["bottom"]) / 2) / sy
        px = (box[0] + target["left"] + .32*target["width"]) / sx
        tap_x_y(ui, px, py)
        def header_hit():
            n = node(ui, "input")
            s = n and n.get("selection")
            return s if s and s[0] == s[1] and 1 <= s[0] < len(STYLE_RUN) else None
        hit = until(header_hit, "pointer on scaled heading pixels did not hit that real glyph run")
        # Insert with a native event and observe exact canonical bytes under the
        # heading marker, not a neighbor line or a stale source coordinate.
        event(ui, type="paste", text="X")
        changed_line = STYLE_RUN[:hit[0]] + "X" + STYLE_RUN[hit[0]:]
        expected = STYLE_RAW.replace("# " + STYLE_RUN, "# " + changed_line, 1)
        expected_visible = STYLE_VISIBLE.replace(STYLE_RUN, changed_line, 1)
        display(ui, expected_visible)
        key(ui, "s", cmd=True)
        until(lambda: path.read_bytes() == expected.encode(), "scaled heading hit wrote wrong canonical bytes")
        key(ui, "z", cmd=True)
        display(ui, STYLE_VISIBLE)
        key(ui, "s", cmd=True)
        until(lambda: path.read_bytes() == STYLE_RAW.encode(), "heading edit undo did not restore original source")
    return dict(pixel_hash=shot, crop=box, bands=bands, native_pointer=hit,
                source_restored=True, scale=scale)


def raw_cue_case(binary, output):
    run=output/"raw-cue"; run.mkdir(); p=run/"Fallback.md"
    raw="Don't lose R&D: **keep** 2--3 ...\r\n\r\n ```rs\r\nlet x = 1;\r\n```\r\n\r\n<raw@example.invalid>"
    shown=raw.replace("**keep**","keep")
    p.write_bytes(BOM+raw.encode());before=file_stamp(p)
    with Inspector(binary,run/"host",[p],watching=False,autosave=False,size=SCREEN,scale=1) as ui:
        ui.rpc("hello",timeout=45);mode(ui,"live",shown)
        def hint():
            return (node(ui,"live-source-hint") or {}).get("label")
        ui.tap("input");key(ui,"Home",cmd=True)
        until(lambda: hint()=="2 blocks shown as Markdown source","unexplained or incorrect raw-fallback count")
        idle(ui); before_y=field(ui)["rect"][1]
        key(ui,"Down");key(ui,"Down");key(ui,"Home");key(ui,"Right")
        until(lambda: hint()=="Editing Markdown source: Code block","real caret on fence did not expose original-source status")
        key(ui,"End",cmd=True);key(ui,"Left")
        until(lambda: hint()=="Editing Markdown source: Link","link was not identified as editable raw source")
        idle(ui); after_y=field(ui)["rect"][1]
        assert abs(before_y-after_y)<=0.5,("caret navigation moved the document",before_y,after_y)
        assert node(ui,"live-source-open"),"no direct Source alternative for unsupported block"
        screenshot(ui,run/"active-link-source-cue.png")
        ui.tap("live-source-open");display(ui,raw);selected(ui,[len(raw.encode())-1]*2)
        exact(p,raw);assert file_stamp(p)==before,"inspecting a raw block wrote to disk"
    return dict(ordinary_prose_formatted=True,raw_fence_and_link_labeled=True,
                source_route=True,no_write=True,field_y_before_after=[before_y,after_y])


def set_product_dark(ui):
    # The inspector host theme does not override Nomder's own Appearance setting.
    ui.tap("more"); ui.tap("settings")
    until(lambda: node(ui,"settings-dark"),"product Appearance dark setting absent")
    ui.tap("settings-dark"); ui.tap("settings-back")


def size_limit_case(binary, output):
    run=output/"bounded-source";run.mkdir();p=run/"Above limit.md"
    line="A local document line. "+"x"*105+"\n";text=(line*2100)[:256*1024+1]
    assert len(text.encode())==256*1024+1
    p.write_bytes(BOM+text.encode())
    stamp=file_stamp(p)
    with Inspector(binary,run/"host",[p],watching=False,autosave=False,size=(780,580),scale=1) as ui:
        ui.rpc("hello",timeout=45)
        control=until(lambda:node(ui,"mode-live"),"Live control absent above W1 budget")
        assert control.get("disabled") and "256 KiB" in str(control.get("label") or ""),control
        assert not node(ui,"mode-editor").get("disabled"),"ordinary Source also disabled"
        ui.tap("mode-editor");display(ui,text)
        exact(p,text);assert file_stamp(p)==stamp
    return dict(source_bytes=len(text.encode()),source_available=True,
                live_disabled_with_reason=True,no_write=True)


def narrow_dark_case(binary, output):
    run=output/"dark-narrow"; run.mkdir()
    path=run/"Narrow.md"; raw="# Narrow heading\r\n\r\n"+"A sentence with **bold** text. "*12+"\r\n"
    shown=raw.replace("# ","",1).replace("**","")
    path.write_bytes(BOM+raw.encode())
    with Inspector(binary,run/"host",[path],watching=False,autosave=False,
                   size=(620,720),duration=90,scale=1,theme="dark") as ui:
        ui.rpc("hello",timeout=45); set_product_dark(ui); mode(ui,"live",shown)
        x,y,w,h=field(ui)["rect"]
        assert 0<=x<620 and w>100 and y<720 and h>35,(x,y,w,h)
        screenshot(ui,run/"live-dark-narrow.png")
        with Image.open(run/"live-dark-narrow.png") as im:
            rgb=im.convert("RGB"); assert max(rgb.getpixel((rgb.width-20,rgb.height-40)))<100
        ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Right");selected(ui,[1,1])
        event(ui,type="paste",text="X");display(ui,shown.replace("Narrow","NXarrow",1))
        save(ui,path,raw.replace("Narrow","NXarrow",1))
        key(ui,"z",cmd=True);display(ui,shown);save(ui,path,raw)
    return dict(full_window="live-dark-narrow.png",ink_rect=[x,y,w,h],source_restored=True)


def command_case(binary, output):
    run = output / "commands"
    run.mkdir()
    path = run / "Commands.md"
    raw = "alpha beta\r\n"
    path.write_bytes(BOM + raw.encode())
    with Inspector(binary, run / "host", [path], watching=False, autosave=False,
                   size=SCREEN, duration=120, scale=1, theme="light") as ui:
        ui.rpc("hello", timeout=45); mode(ui,"live",raw)
        ui.tap("input"); key(ui,"Home",cmd=True)
        for _ in range(5): key(ui,"Right",shift=True)
        selected(ui,[0,5])
        button=until(lambda: node(ui,"format-bold"),"Live toolbar missing Bold")
        assert not button.get("disabled"),button
        ui.tap("format-bold"); display(ui,raw)
        bold="**alpha** beta\r\n"
        save(ui,path,bold)
        # A caret strictly inside 'beta': no selection necessary for Italic.
        ui.tap("input"); key(ui,"Home",cmd=True)
        for _ in range(8):key(ui,"Right")
        selected(ui,[8,8]); key(ui,"i",cmd=True)
        decorated="**alpha** *beta*\r\n"; display(ui,raw); save(ui,path,decorated)
        # Consecutive undo/redo commands must not lose native keyboard focus.
        key(ui,"z",cmd=True); save(ui,path,bold)
        key(ui,"z",cmd=True); save(ui,path,raw)
        key(ui,"z",cmd=True,shift=True); save(ui,path,bold)
        key(ui,"z",cmd=True,shift=True); save(ui,path,decorated)
        mode(ui,"editor",decorated); mode(ui,"live",raw)
        exact(path,decorated)
    return dict(selection_bold=True,caret_italic=True,
                same_source_undo_redo=True,bytes_preserved=True)


def clipboard_history_case(binary, output):
    """Exercise user keyboard clipboard and history on two real file tabs."""
    run = output / "clipboard-history"
    run.mkdir()
    raw, shown, dest = "**one** and `two`\r\n", "one and two\r\n", "target: "
    a, b = run / "A.md", run / "B.md"
    for p, v in ((a, raw), (b, dest)):
        p.write_bytes(BOM + v.encode())
    with Inspector(binary, run / "host", [a, b], watching=False, autosave=False,
                   size=SCREEN, duration=180, scale=1, theme="dark") as ui:
        ui.rpc("hello", timeout=45)
        set_product_dark(ui)
        def tab(filename):
            def find():
                return next((n["key"] for n in ui.tree() if
                             (n.get("key") or "").startswith("select-") and filename in str(n.get("label") or "")),None)
            return until(find, f"real tab not found: {filename}")
        ta, tb = tab("A.md"), tab("B.md")
        def home_select(n):
            ui.tap("input"); key(ui,"Home",cmd=True)
            selected(ui,[0,0])
            for _ in range(n): key(ui,"Right",shift=True)
            selected(ui,[0,n])
        def paste_b(text):
            ui.tap(tb); mode(ui,"editor",dest)
            ui.tap("input"); key(ui,"End",cmd=True); key(ui,"v",cmd=True)
            # Only line endings in the exchanged clipboard may normalize.
            pasted=until(lambda:s if (s:=field(ui).get("text")) in (dest+text,dest+lf(text)) else None,
                         "clipboard sink did not receive the expected visible selection")
            save(ui,b,pasted)
            key(ui,"z",cmd=True); display(ui,dest); save(ui,b,dest)
            ui.tap(ta)
        ui.tap(ta); mode(ui,"live",shown)
        home_select(3); key(ui,"c",cmd=True); paste_b("one")
        display(ui,shown); home_select(2); key(ui,"x",cmd=True)
        display(ui,shown.replace("one","e")); save(ui,a,raw.replace("one","e"))
        paste_b("on")
        display(ui,shown.replace("one","e")); ui.tap("input")
        key(ui,"z",cmd=True); display(ui,shown); save(ui,a,raw)
        # A certified Ctrl+A/Cut clears the document. It copies rendered
        # prose (no Markdown delimiters); Undo restores the exact source.
        ui.tap("input"); key(ui,"a",cmd=True)
        selection=field(ui)["selection"];assert selection==[0,len(field(ui)["text"].encode())]
        key(ui,"x",cmd=True);display(ui,"");selected(ui,[0,0]);save(ui,a,"")
        assert not node(ui,"live-pending")
        paste_b(shown);mode(ui,"live","");ui.tap("input");selected(ui,[0,0])
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,selection);save(ui,a,raw)
        key(ui,"z",cmd=True,shift=True);display(ui,"");selected(ui,[0,0]);save(ui,a,"")
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,selection);save(ui,a,raw)
        # A version differs from current and must be genuine Markdown, not the projection.
        home_select(2); key(ui,"x",cmd=True); save(ui,a,raw.replace("one","e"))
        event(ui,type="tap",button="secondary",key=ta)
        until(lambda: node(ui,"tab-local-history"),"Live tab has no history route")
        ui.tap("tab-local-history")
        until(lambda: any((n.get("key") or "").startswith("history-item-") for n in ui.tree()),
              "canonical Live save has no history revision")
        until(lambda: any("**one**" in str(n.get("text") or "") for n in ui.tree()),
              "historical source does not contain original markdown marks")
        image=screenshot(ui,run/"history-in-dark.png")
        exact(a,raw.replace("one","e")); exact(b,dest)
    # A new application instance independently reads the canonical saved files.
    with Inspector(binary,run/"reopen",[a],watching=False,autosave=False,size=SCREEN,duration=90) as again:
        again.rpc("hello",timeout=45);mode(again,"editor",raw.replace("one","e"))
        mode(again,"live",shown.replace("one","e"));exact(a,raw.replace("one","e"));exact(b,dest)
    return dict(saved_reopened=True,copy="one",cut="on",whole_cut_exact_visible_clipboard=True,whole_cut_undo_redo=True,
                history_source_original=True,dark_history_pixel_hash=image)


def main():
    global Inspector, node, until, key, screenshot
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("new_output", type=Path)
    parser.add_argument("--helper-dir", type=Path, default=Path(__file__).parent)
    parser.add_argument("--case", action="append", help="Run one named case only; full acceptance requires all")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    output = args.new_output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    helpers = runpy.run_path(str(args.helper_dir / "verify-format-toolbar.py"))
    Inspector, node, until, key, screenshot = [helpers[n] for n in ("Inspector", "node", "until", "key", "screenshot")]
    cases = {"edit": edit_case, "raw-cue": raw_cue_case, "dark-narrow": narrow_dark_case, "bounded-source": size_limit_case, "commands": command_case, "clipboard-history": clipboard_history_case, "structural-refusal": refusal_case,
             "readonly-autosave": read_only_autosave_case,
             "styles-1x": lambda b,o: style_case(b,o,1),
             "styles-1.5x": lambda b,o: style_case(b,o,1.5)}
    names = args.case or list(cases)
    assert set(names) <= set(cases), names
    result = {"binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
              "cases": {}, "complete_acceptance": False}
    for name in names:
        result["cases"][name] = cases[name](binary, output)
        (output / "partial.json").write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n")
    result["complete_acceptance"] = set(names) == set(cases)
    (output / "result.json").write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(dict(cases=len(result["cases"]), complete_acceptance=result["complete_acceptance"])))


if __name__ == "__main__":
    main()
