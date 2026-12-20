# Run your show

The operator's run sheet for `shows/live_show` on this Mac: start it, run it
from the board window, stop it. Engineering keeps this page true to the code.
If it isn't, that's a bug.

## Before you sit down

- **Power and lid.** The Mac is on AC with the lid open. `scripts/nbe check`
  says so and changes nothing.
- **Headphones.** The program plays on this Mac's output, and the camera's mic
  is the default input. Through speakers, the mic hears the program back.
- **Camera.** The camera called `main` in the show is the Mac's default camera.
  To use another one, run `NBE_CAMERAS=main=<its uniqueID>` before
  `scripts/nbe up`.
- **First run only.** MediaMTX, the local media server, is already installed
  in `~/.nbe/cache`. If it ever goes missing, run `scripts/nbe fetch-mediamtx`.

## Start

```
scripts/nbe up
```

This rebuilds the engine if its sources are newer, then starts MediaMTX, the
control plane, the engine and the Companion bridge. It loads
`shows/live_show` and opens the board window (title: **nbe — operating**).

The first time, macOS asks your terminal app for the **camera** and the
**microphone**. Allow both. If the View shows the fallback slate where your
camera should be, run `scripts/nbe down`, then `scripts/nbe up` again: the
engine only gets the camera once access is granted.

Options you may want:

| Option | What it does |
|---|---|
| `--audio null` | No sound on this Mac (the recording and stream still carry it). |
| `--no-mic` | The camera has no mic. |
| `--no-deck` | No Stream Deck bridge. |
| `--read-only-board` | Open the monitor's window instead: it sends nothing. |
| `--show DIR` | Run another show package. |

## The board

**Top banner.** The show's state and clock, then a row of status icons: REC,
STREAM, sounds, mics, guests, cameras. The words under the clock say
**OPERATING**: this window sends commands.

**Left side.**
- **ON AIR**, the View: the engine's own View, shown as soon as the engine
  runs, ten pictures a second. No stream is needed to see it. Without that
  feed (`--no-view`), the picture appears once STREAM is on. The stream goes
  to the local MediaMTX only; nothing leaves this Mac unless a stream target
  says otherwise. For a smooth full-rate picture, open
  `http://127.0.0.1:8889/live/first-show/` in a browser on this Mac while
  streaming (the stream, over WHEP).
- **NEXT**, the Preview, with the **TAKE** buttons beside it:
  - **CUT**, **MIX** and **WIPE** put NEXT on air with that transition.
  - **TO BLACK** fades the View to black. Press it again (**FROM BLACK**) to
    come back.
  - **SLATE** puts the fallback slate on air. The next take clears it.

**Middle column.**
- **RUNDOWN.** Click an item to make it NEXT. Double-click it to cut it
  straight to air.
- **GRAPHICS.** Each template takes its own fields: NAME takes a name and a
  role, HEADLINE takes a headline and a subhead, BREAKING takes a headline and
  a subhead. Type the text, press **SHOW**, then press **HIDE** to take it off.
- **OVERLAYS & TICKER.**
  - **LOGO**, **TICKER** and **CLOCK** turn each overlay on and off (solid red
    means on air).
  - Type the ticker's items one per line, then press **SET TICKER**.
  - **SHOW'S OWN** goes back to the package's own ticker text.

**Right column.**
- **SHOW.** **START SHOW** and **STOP SHOW**. Stop asks first. A refusal
  appears here in red, in the control plane's words; click it to clear it.
- **OUTPUTS.** **START REC** and **STOP REC**, **START STREAM** and **STOP
  STREAM**. Both stops ask first. Recordings go to
  `shows/live_show/recordings/`.
- **SOUNDBOARD.** One pad per sound, and **STOP ALL SOUNDS**. **SOUNDS** below
  it shows what is playing.
- **GUESTS.** See below.
- **HEALTH.** The audio device, dropped frames, the engine's load, the meters.

The Stream Deck still works beside the board. The deck's keys and the board
send the same commands.

## A suggested first run

1. Press **START SHOW**.
2. Press **START STREAM** if you want the stream running (the View shows
   its picture either way). Press **START REC** if you want a take to watch
   back.
3. In OVERLAYS, turn on **LOGO**, **CLOCK** and **TICKER**. Type two ticker
   lines and press **SET TICKER**.
4. Click **A2** (your camera), then **MIX**.
5. Fill in the NAME graphic, press **SHOW**, wait, then press **HIDE**.
6. Click **A3** (the two-shot), then **WIPE**. The guest's box stays empty
   until a guest joins; the show stays on air.
7. Play a sound pad.
8. Click **C2**, then **CUT**. Then **STOP REC**, **STOP STREAM** and
   **STOP SHOW**.

## A guest

A guest publishes from a web browser to MediaMTX. For now the guest is on
**this Mac**: a browser only grants the camera to an `http` page on the same
machine. A guest on another device needs TLS on the media server, and that
isn't built yet.

1. In **GUESTS**, press **CONNECT** next to `g1`. The engine starts listening
   for the guest's picture.
2. Press **NEW LINK**. The board shows the page to open and the link.
3. In Safari or Chrome on this Mac, open `http://127.0.0.1:8889/g1/publish`.
   When it asks for a sign-in, enter the user name `guest` and paste the link
   as the password (**Copy link (password)** copies it). Allow the camera and
   press publish.
4. The guest row reads **PICTURE IN**. Take **B1** (the guest, full frame) or
   **A3** (the two-shot).
5. A link lasts an hour and admits 20 sign-ins. Every page load counts as
   one, so reloading spends them. Press **NEW LINK** for another.

## Did the show drop frames?

Every show leaves a record of its dropped View frames: from START to STOP,
in `~/.nbe/run/shows/`. `scripts/nbe status` prints the running show's line;
`scripts/nbe down` prints the last show's:

```
  last show: show 30m02s: 0 dropped View frames (proven: one engine, max gap 1.0 s)
```

"Proven" means the engine reported the whole time, never went quiet for more
than 2 seconds, never restarted, and the show ended with STOP.
`scripts/nbe down` with the show still running stops it first, as STOP
does: the recording and the stream end cleanly and the record closes with
the show. If any of
those failed, the line says "NOT proven" and why; the count is still there.
The `.json` file beside it is the evidence.

## Streaming to a platform

START STREAM goes to the local media server unless you give it a platform.
Keep the platform's key out of the show package. Put the full publish URL,
with its key, in a file only you can read:

```
printf '%s\n' 'rtmps://<server>/<app>/<your stream key>' > ~/.nbe/stream-url
chmod 600 ~/.nbe/stream-url
```

`scripts/nbe up` picks the file up and says so. It never shows what's in it.
START STREAM, on the board or the deck, then goes to that platform. If the
file can be read by others, or doesn't hold an `rtmp://` or `rtmps://` URL, it
is refused with a warning in `~/.nbe/run/cp.log`, and the stream goes to the
package's own target. To stream locally again, move the file away. While the
show goes to a platform, the board's ON AIR picture (it plays the local feed)
stays dark.

## Stop

```
scripts/nbe down
```

This stops everything and deletes the session's tokens. The logs stay in
`~/.nbe/run`, and the recordings stay in `shows/live_show/recordings/`.

## If something goes wrong

- **NO CONTACT covers the board.** The window lost the control plane. Press
  **R** to reconnect. The show may still be running: `scripts/nbe status`.
- **A button is greyed out.** Hover over it to see why: not allowed in this
  state, already sent, or no contact.
- **Anything else.** `scripts/nbe status`, and the logs in `~/.nbe/run`
  (`engine.log`, `cp.log`, `board.log`). Tell engineering what you pressed and
  what you saw.
