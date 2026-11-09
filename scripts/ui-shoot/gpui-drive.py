#!/usr/bin/env python3
"""Drive the GPUI console on the operator's display, one gesture at a time.

    printf '%s\\n' "shot 01-start" "clickc 1686 27" "shot 02-settings" \\
        | python3 scripts/ui-shoot/gpui-drive.py "TFG_GAME=43"

Why another harness, when `gpui-capture.sh` already photographs the console and
`ui-shoot/` already drives one: those two halves never met. `gpui-capture.sh`
launches, waits, photographs and kills — it cannot click. The `ui-shoot` driver
speaks X11/XTEST, and the console is a Vulkan/Wayland app, so it cannot reach
this window at all (`gpu-capture.sh` says why: Xvfb has no DRI3). This script is
the join: it launches the console the way the capture does, parks it alone on an
empty workspace the way the capture does, and then drives it and photographs
each step.

## The input comes from the COMPOSITOR, not from a device

`uimouse.py` cannot drive this console and the reason is recorded in
`README.md`: a uinput pointer is positioned through libinput's acceleration
curve (a delta of 100 arrives as 200), the absolute axes are refused by this
kernel, and the device was, on the last attempt, not picked up by the
compositor at all — it appears in `/proc/bus/input/devices` with
`ID_INPUT_MOUSE=1` and is absent from `hyprctl devices`, so every click went
nowhere while the hover still lit up under the moved pointer.

Hyprland's own dispatchers need no device and no focus:

    hl.dsp.cursor.move({ x, y })                    exact, to the pixel
    hl.dsp.send_shortcut({ mods, key, window })     one press+release
    hl.dsp.send_key_state({ mods, key, state, window })   hold, for drags

`key` is a keysym, and a MOUSE BUTTON is one: `mouse:272` is the left button,
`mouse:273` the right, `mouse:275` the middle. The `window` selector is the
point — input is routed to the console by ADDRESS, so it does not matter what
the compositor has focused, and a keystroke cannot land in somebody else's
window. The one thing that cannot be routed is `cursor.move`, so a click is
"move the pointer, then press at it", and the console is raised first.

Commands, one per line, read on stdin:

    wait 1.5                 idle
    shot NAME                capture to $SHOTS/NAME.png
    clickc X Y               click, coords read off a CAPTURE (÷1.25)
    click X Y                the same, in logical window coords
    dclickc X Y              two of them
    dragc X1 Y1 X2 Y2        press, travel in steps, release (capture coords)
    drag X1 Y1 X2 Y2         the same, logical
    wheel N                  N notches
    type TEXT                ASCII by keysym, SHIFT where the character needs it
    key combo                `key ctrl+l` (mods: ctrl/alt/shift/super)
    runs CMD...              a shell line, for checks between steps

`c` means "as it appears in a capture": the PNG is the compositor's output at
scale 1.25 cropped to the window, and the pointer speaks logical pixels.

## WHAT THIS CANNOT DO YET, and what it cost to find out

**A press sent this way reaches the WINDOW and not the ELEMENT under the
pointer.** The console's own container listeners hear it — the card's press
hook logged the exact coordinate it was aimed at — while the button at that
coordinate never sees a click. A button's `on_click` in GPUI checks
`hitbox.is_hovered(window)` on the way up (`vendor/gpui/src/elements/div.rs`,
`paint_mouse_listeners`), and the hover path is built from MOTION events. A
pointer that is only ever TELEPORTED (`hl.dsp.cursor.move` warps it) does not
produce motion the client recomputes from, so the path stays stale and the
click is dropped. Moving the pointer in two small steps first, and waiting 0.9 s
between arriving and pressing, both failed to change it.

The conclusion, after a session of chasing it: **on this compositor a warped
pointer cannot click this app.** What works is real input — the operator's hand,
or `uimouse.py`'s device where a kernel accepts it (see `README.md`: this one
does not). So this script is the LAUNCHER, the ARCHIVE and the RECORDER: it
parks the console on its own workspace, sizes it the same way every time, and
captures each step under a name. The clicks are still owed to a human, which is
what `docs/agents/verification.md` means by "a UI surface still needs a driven
binary and a capture before it is reported as working".

The one thing the synthetic press IS good for is `mouse:272` on a control that
listens on its CONTAINER, and moving the pointer at all: `hl.dsp.cursor.move`
is exact to the pixel.
"""

import json
import os
import subprocess
import sys
import time

T = 8  # seconds any compositor call may take
SCALE = 1.25  # physical = logical x 1.25 on this monitor
CAPTURE_WS = os.environ.get("TFG_CAPTURE_WS", "6")
SHOTS = os.environ.get("SHOTS", "/tmp/opencode/shots")
CLASS = "tfg-gpui"

LEFT, RIGHT, MIDDLE = "mouse:272", "mouse:273", "mouse:275"

# The keysyms for the characters a path or a coordinate is made of. Anything
# else is refused loudly rather than guessed at: a wrong keysym types the wrong
# character into a field and nothing says so.
CHARS = {
    " ": ("", "space"),
    "/": ("", "slash"),
    ".": ("", "period"),
    "-": ("", "minus"),
    "_": ("SHIFT", "minus"),
    ":": ("SHIFT", "semicolon"),
    ",": ("", "comma"),
    "+": ("SHIFT", "equal"),
    "=": ("", "equal"),
    "'": ("", "apostrophe"),
}


def hypr(*args):
    return subprocess.run(
        ("hyprctl", *args), capture_output=True, text=True, timeout=T
    )


def dispatch(expr):
    out = hypr("eval", expr)
    text = (out.stdout + out.stderr).strip()
    if text and text != "ok":
        raise SystemExit(f"compositor refused {expr}: {text}")
    return text


def clients():
    try:
        return json.loads(hypr("-j", "clients").stdout)
    except Exception:
        return []


def window(pid):
    """This process's window: the whole client record.

    THE PID FIRST, class as the fallback, for the reason `gpui-capture.sh`
    gives: two consoles of the same class can be running and a capture then
    drives somebody else's window.
    """
    rows = clients()
    for c in rows:
        if pid and c.get("pid") == pid:
            return c
    for c in rows:
        if c.get("class", "").split("\x00")[0].startswith(CLASS):
            return c
    return None


def rect(win):
    a, s = win["at"], win["size"]
    return a[0], a[1], s[0], s[1]


def reap_stale():
    """Kill a console from THIS checkout that a previous run left behind.

    A leftover window on the drive's workspace makes the new one tile BESIDE
    it — 734 px wide instead of 1512 — and every coordinate read off a
    full-width capture then lands somewhere else. `gpui-capture.sh` reaps for
    the same reason; only this checkout's binary, because another agent may be
    running their own.
    """
    here = os.path.realpath("./target/debug/tfg")
    for pid in subprocess.run(("pgrep", "-x", "tfg"), capture_output=True,
                              text=True).stdout.split():
        try:
            if os.path.realpath(f"/proc/{pid}/exe") == here:
                os.kill(int(pid), 15)
        except Exception:
            pass
    time.sleep(0.5)


def free_workspace():
    """A workspace with NOTHING on it, so the console is full width.

    The number is a convenience, not a reservation: workspaces are created by
    use, and one named in an earlier session can be somebody's browser by now.
    """
    used = {c.get("workspace", {}).get("name") for c in clients()}
    for n in range(90, 120):
        if str(n) not in used:
            return str(n)
    raise SystemExit("no free workspace between 90 and 119")


def bring(win):
    """Move the console alone onto an empty workspace, raise it, keep focus.

    `hl.dsp.*` BUILDS a dispatcher; nothing happens until `hl.dispatch()`
    hands it one — and a selector is `address:0x…`, never a bare address
    (that parses as a title). Both facts cost a pass each.
    """
    addr = win.get("address")
    ws = win.get("workspace", {}).get("name", "")
    if not addr:
        return
    global CAPTURE_WS
    CAPTURE_WS = free_workspace() if os.environ.get("TFG_CAPTURE_WS") is None else CAPTURE_WS
    if ws != CAPTURE_WS:
        dispatch(
            f'hl.dispatch(hl.dsp.window.move({{ window = "address:{addr}",'
            f' workspace = "{CAPTURE_WS}" }}))'
        )
        dispatch(f'hl.dispatch(hl.dsp.focus({{ window = "address:{addr}" }}))')
        time.sleep(1.5)
    dispatch(f'hl.dispatch(hl.dsp.window.bring_to_top("address:{addr}"))')
    time.sleep(0.6)


def shot(name):
    win = window(PID)
    if not win:
        raise SystemExit("shot: the window is gone")
    x, y, w, h = rect(win)
    px, py = round(x * SCALE), round(y * SCALE)
    pw, ph = round(w * SCALE), round(h * SCALE)
    path = os.path.join(SHOTS, f"{name}.png")
    subprocess.run(("grim", "-o", "eDP-1", "/tmp/_drive_full.png"),
                   check=False, timeout=T)
    subprocess.run(
        ("magick", "/tmp/_drive_full.png", "-crop", f"{pw}x{ph}+{px}+{py}",
         "+repage", path),
        check=False, timeout=T,
    )
    size = os.path.getsize(path) if os.path.exists(path) else 0
    print(f"shot {path} ({size} bytes)", flush=True)


def shot_full(name):
    """The whole output, for windows that are NOT the console.

    The portal's file chooser is its own window: cropping to the console cuts
    the dialog off, and a dialog's own coordinates cannot be checked against a
    picture of the console behind it.
    """
    path = os.path.join(SHOTS, f"{name}.png")
    subprocess.run(("grim", "-o", "eDP-1", path), check=False, timeout=T)
    size = os.path.getsize(path) if os.path.exists(path) else 0
    print(f"shotfull {path} ({size} bytes)", flush=True)


def addr():
    win = window(PID)
    if not win:
        raise SystemExit("the window is gone")
    return win["address"]


def cursor_pos():
    try:
        x, y = hypr("cursorpos").stdout.strip().split(",")
        return int(x), int(y)
    except Exception:
        return None


def at(x, y):
    """Window-relative logical coords -> the compositor's pointer.

    VERIFIED, then pressed. The pointer on this display is SHARED WITH THE
    OPERATOR: their hand is on a real mouse while the drive runs, and a press
    lands wherever the pointer is at that instant, not where it was aimed. One
    drive put a click on the course dial while it was aimed at SETTINGS,
    because the operator moved the mouse in between — and a click that lands
    somewhere else is worse than one that fails, since the app obeys it.
    """
    win = window(PID)
    if not win:
        raise SystemExit("the window is gone")
    wx, wy, _, _ = rect(win)
    want = (wx + x, wy + y)
    for _ in range(8):
        dispatch(
            f"hl.dispatch(hl.dsp.cursor.move({{ x = {want[0]}, y = {want[1]} }}))"
        )
        time.sleep(0.02)
        got = cursor_pos()
        if got and abs(got[0] - want[0]) <= 1 and abs(got[1] - want[1]) <= 1:
            # A WIGGLE, and it is not decoration. A press is routed to the
            # window by address, but WHICH ELEMENT under the pointer receives
            # it comes from the hover path, and that path is built from MOTION
            # events. A cursor that is only ever teleported can leave the path
            # stale: the press arrives (the window hears it) and the button
            # under the pointer never does. Two small moves make the client
            # recompute it, and cost 120 ms.
            for dx, dy in ((2, 1), (0, 0)):
                dispatch(
                    f"hl.dispatch(hl.dsp.cursor.move({{ x = {want[0] + dx},"
                    f" y = {want[1] + dy} }}))"
                )
                time.sleep(0.06)
            return
        time.sleep(0.05)
    raise SystemExit(
        f"the pointer will not stay at {want} (it is at {cursor_pos()}): "
        "somebody is moving the mouse. Take a hand off it and re-run."
    )


def ensure_front():
    """The console is the window the compositor has in front, or this stops.

    Input is routed BY ADDRESS, so a keystroke cannot land in another window —
    but a CLICK still lands at a screen coordinate, and the pointer is shared
    with the operator. A drive that presses while somebody else's window is in
    front is a click on somebody else's window. So: bring the console forward,
    confirm, and refuse rather than guess.
    """
    active = json.loads(hypr("-j", "activewindow").stdout or "{}").get("address")
    win = window(PID)
    if not win:
        raise SystemExit("the window is gone")
    if active == win.get("address"):
        return
    dispatch(
        f'hl.dispatch(hl.dsp.focus({{ window = "address:{win["address"]}" }}))'
    )
    time.sleep(0.5)
    active = json.loads(hypr("-j", "activewindow").stdout or "{}").get("address")
    if active != win.get("address"):
        raise SystemExit(
            "REFUSING to press: the console is not the focused window "
            f"(focused is {active}). Somebody is using the desktop; the drive "
            "needs the pointer for itself."
        )


def focused_addr():
    """The address of whatever is in front — for windows that are NOT ours.

    The portal's chooser is a window of its own, and a keystroke for it cannot
    be addressed to the console. It is already in front (we just opened it),
    so it is named at the moment of the keystroke rather than remembered.
    """
    try:
        w = json.loads(hypr("-j", "activewindow").stdout)
        if w.get("address"):
            return w["address"]
    except Exception:
        pass
    raise SystemExit("nothing is focused: no window to type into")


def press_focused(key, state, mods=""):
    dispatch(
        f'hl.dispatch(hl.dsp.send_key_state({{ mods = "{mods}", key = "{key}",'
        f' state = "{state}", window = "address:{focused_addr()}" }}))'
    )


def tap_focused(key, mods=""):
    dispatch(
        f'hl.dispatch(hl.dsp.send_shortcut({{ mods = "{mods}", key = "{key}",'
        f' window = "address:{focused_addr()}" }}))'
    )


def type_focused(text):
    for ch in text:
        if ch.isdigit():
            tap_focused(ch)
        elif ch.isalpha():
            tap_focused(ch.lower(), "SHIFT" if ch.isupper() else "")
        elif ch in CHARS:
            mods, key = CHARS[ch]
            tap_focused(key, mods)
        else:
            raise SystemExit(f"no keysym known for {ch!r}")


def press(key, state, mods=""):
    dispatch(
        f'hl.dispatch(hl.dsp.send_key_state({{ mods = "{mods}", key = "{key}",'
        f' state = "{state}", window = "address:{addr()}" }}))'
    )


def tap(key, mods=""):
    dispatch(
        f'hl.dispatch(hl.dsp.send_shortcut({{ mods = "{mods}", key = "{key}",'
        f' window = "address:{addr()}" }}))'
    )


def type_text(text):
    for ch in text:
        if ch.isdigit():
            tap(ch)
        elif ch.isalpha():
            if ch.isupper():
                tap(ch.lower(), "SHIFT")
            else:
                tap(ch)
        elif ch in CHARS:
            mods, key = CHARS[ch]
            tap(key, mods)
        else:
            raise SystemExit(f"no keysym known for {ch!r}")


def from_capture(px):
    return int(round(px / SCALE))


def run(commands):
    for raw in commands:
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        verb, args = parts[0], parts[1:]
        if verb == "wait":
            time.sleep(float(args[0]))
        elif verb == "shot":
            shot(args[0])
        elif verb == "shotfull":
            shot_full(args[0])
        elif verb in ("clickw", "clickwc"):
            # A HUMAN CLICK, IN THREE BEATS: arrive, settle, press. A move and
            # a press in the same instant can reach the client out of order --
            # the compositor knows where the cursor is, the client has not yet
            # heard it moved, and the press lands on whatever was under the
            # pointer before. That looks exactly like a dead button.
            if verb.endswith("c"):
                x, y = from_capture(int(args[0])), from_capture(int(args[1]))
            else:
                x, y = int(args[0]), int(args[1])
            ensure_front()
            at(x, y)
            time.sleep(0.9)
            press(LEFT, "down")
            time.sleep(0.12)
            press(LEFT, "up")
            print(f"{verb} {args[0]},{args[1]} -> {x},{y}", flush=True)
        elif verb in ("click", "clickc", "dclick", "dclickc"):
            if verb.endswith("c"):
                x, y = from_capture(int(args[0])), from_capture(int(args[1]))
            else:
                x, y = int(args[0]), int(args[1])
            ensure_front()
            at(x, y)
            tap(LEFT)
            if verb.startswith("dclick"):
                time.sleep(0.06)
                tap(LEFT)
            print(f"{verb} {args[0]},{args[1]} -> {x},{y}", flush=True)
        elif verb in ("drag", "dragc"):
            if verb == "dragc":
                x1, y1 = from_capture(int(args[0])), from_capture(int(args[1]))
                x2, y2 = from_capture(int(args[2])), from_capture(int(args[3]))
            else:
                x1, y1, x2, y2 = (int(v) for v in args[:4])
            ensure_front()
            at(x1, y1)
            press(LEFT, "down")
            # Travel in steps: a press and a release at two positions with
            # nothing in between is a teleport, and a drag threshold sees no
            # gesture.
            for i in range(1, 13):
                at(x1 + (x2 - x1) * i // 12, y1 + (y2 - y1) * i // 12)
                time.sleep(0.02)
            press(LEFT, "up")
            print(f"{verb} {x1},{y1} -> {x2},{y2}", flush=True)
        elif verb == "wheel":
            raise SystemExit(
                "the wheel is not injectable: the compositor's dispatchers "
                "carry buttons and keysyms, and a wheel notch is an axis "
                "event. Use the control the console offers for the same "
                "gesture -- the band's +/- for zoom, the trace bar's for size."
            )
        elif verb == "type":
            ensure_front()
            type_text(" ".join(args))
            print(f"type {' '.join(args)}", flush=True)
        elif verb == "key":
            combo = args[0]
            if "+" in combo:
                mods, base = combo.rsplit("+", 1)
                tap(base, "+".join(m.upper() for m in mods.split("+")))
            else:
                tap(combo)
        elif verb in ("typec", "keyc"):
            # For the DESKTOP'S OWN windows: the chooser, a dialog. They are
            # not the console and cannot be addressed as it.
            if verb == "typec":
                type_focused(" ".join(args))
                print(f"typec {' '.join(args)}", flush=True)
            else:
                combo = args[0]
                if "+" in combo:
                    mods, base = combo.rsplit("+", 1)
                    tap_focused(base, "+".join(m.upper() for m in mods.split("+")))
                else:
                    tap_focused(combo)
        elif verb == "clicka":
            # ABSOLUTE, in FULL-SCREEN capture pixels: for a window that is not
            # the console, whose coordinates cannot be described in the console's
            # own frame.
            ax, ay = from_capture(int(args[0])), from_capture(int(args[1]))
            for _ in range(8):
                dispatch(
                    f"hl.dispatch(hl.dsp.cursor.move({{ x = {ax}, y = {ay} }}))"
                )
                time.sleep(0.02)
                got = cursor_pos()
                if got and abs(got[0] - ax) <= 1 and abs(got[1] - ay) <= 1:
                    break
            else:
                raise SystemExit(
                    f"the pointer will not stay at {ax},{ay} (it is at {cursor_pos()})"
                )
            time.sleep(0.3)
            press_focused(LEFT, "down")
            time.sleep(0.1)
            press_focused(LEFT, "up")
            print(f"clicka {args[0]},{args[1]} -> {ax},{ay}", flush=True)
        elif verb == "runs":
            subprocess.run(" ".join(args), shell=True, check=False)
        else:
            raise SystemExit(f"unknown command {verb!r}")
        time.sleep(0.12)


def main(argv):
    env_extra = argv[1] if len(argv) > 1 else ""
    run_secs = float(os.environ.get("TFG_DRIVE_WAIT", "25"))
    os.makedirs(SHOTS, exist_ok=True)
    env = dict(os.environ)
    env.setdefault("TFG_API_USER", "superuser")
    env.setdefault("TFG_API_PASS", "nasipadangudawandi")
    for pair in env_extra.split():
        if "=" in pair:
            k, v = pair.split("=", 1)
            env[k] = v
    reap_stale()
    log = f"/tmp/gpui_drive.{os.path.basename(os.getcwd())}.log"
    with open(log, "w") as fh:
        proc = subprocess.Popen(
            ("./target/debug/tfg",), env=env, stdout=fh, stderr=subprocess.STDOUT
        )
    print(f"launched pid {proc.pid} (env: {env_extra or 'none'}) log {log}",
          flush=True)
    try:
        started = time.time()
        win = None
        while time.time() - started < run_secs:
            win = window(proc.pid)
            if win:
                break
            time.sleep(0.4)
        if not win:
            raise SystemExit("no window: did it exit? see " + log)
        global PID
        PID = proc.pid
        # LET IT SETTLE BEFORE IT IS MOVED. A window dragged to another
        # workspace the instant it maps is photographed mid-relayout: the
        # surface is still the old size, the crop is the new one, and the
        # picture shows the console in the corner of itself with the
        # operator's wallpaper around it.
        time.sleep(max(0.0, run_secs - (time.time() - started)))
        bring(win)
        # ... AND ONCE MORE AFTER THE MOVE, until the rect stops changing.
        last = None
        for _ in range(20):
            now = window(proc.pid)
            if not now:
                raise SystemExit("the window went away")
            r = rect(now)
            if r == last:
                break
            last = r
            time.sleep(0.5)
        time.sleep(1.5)
        win = window(proc.pid)
        x, y, w, h = rect(win)
        print(f"window {x},{y} {w}x{h}", flush=True)
        shot("00-launched")
        run(sys.stdin.read().splitlines())
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()


if __name__ == "__main__":
    main(sys.argv)
