# Run your show

The operator's run sheet for `shows/live_show` on this Mac: start it, run it
from the board window, stop it. Engineering keeps this page true to the code.
If it isn't, that's a bug.

## Before you sit down

- **Power and lid.** The Mac is on AC with the lid open. `scripts/nbe check`
  says so and changes nothing.
- **Camera and microphone.** The show starts with the Mac's own. Each one's
  row under **INPUTS** says which device it has: click it for the others, before
  the show or during it.
- **Headphones.** The show plays on this Mac's output without your own voice in it, so you do
  not hear yourself late. Wear headphones all the same: through speakers, the
  microphone hears your guests and your clips a second time.
- **First run only.** MediaMTX, the local media server, is already installed
  in `~/.nbe/cache`. If it ever goes missing, run `scripts/nbe fetch-mediamtx`.

## Start

Open **nbe**. Its window says what it is starting, one part of the line for
each step, and turns into the board when it is done, with `shows/live_show`
loaded. If nbe is running already, the window joins it.

The first time, macOS asks whether nbe may use your **camera** and your
**microphone**. Allow both; it does not ask again. If you said no, the window
says where in System Settings to change that.

If something is in the way, the window says what and offers what helps. After
an update the engine builds itself first, which takes some minutes.

### Once: make the app

In Terminal, in this folder:

```
scripts/nbe app
```

It puts **nbe** in the Applications folder of your home folder. Open it from
there, then right-click its icon in the Dock: Options, Keep in Dock.

### From Terminal instead: two commands

```
~/.nbe/bin/nbe-stable
~/.nbe/bin/nbe-latest
```

`nbe-stable` runs the main version, as merged. `nbe-latest` runs the newest
work in progress. They work from any folder, start in seconds and build
nothing. The first thing each says is which build it is:

```
NBE STABLE, main as merged
  build 59f83216 of 2026-12-27 20:54, "A picture over your shoulder, …"
  made 2026-12-27 23:57; nothing to build
```

The board's window has the same name on it. `nbe-stable status` says what is
running, and `nbe-stable down` turns it off; either command turns off what the
other started. What you change on the board, the files you put in and your
stream keys are the same in both. Recordings go to `~/Movies/nbe`.

A build is made with `scripts/nbe-build stable` or `scripts/nbe-build latest`.
It gets its name only after it has opened the show on this Mac, so a build that
cannot open it never takes the place of one that can.

### From this folder

```
scripts/nbe up
```

This runs what is checked out in this folder, which may be older than either;
it says so when it is. It rebuilds the engine and the show checker if their
sources are newer, starts
MediaMTX, the control plane, the engine and the Companion bridge, loads the
show and opens the board. macOS then asks for the camera and the microphone in
your terminal app's name. If the View says, over the slate, that your
camera **gives no picture**, run `scripts/nbe down`, then `scripts/nbe up`
again: the engine only gets the camera once access is granted.

Options you may want:

| Option | What it does |
|---|---|
| `--audio null` | No sound on this Mac (the recording and stream still carry it). |
| `--no-mic` | The show has no microphone. |
| `--no-deck` | No Stream Deck bridge. |
| `--show DIR` | Run another show package. |

## The board

One screen, nothing to scroll, and nothing changes its place while you work.

- **The scenes** are near the foot, the whole width: the one place that puts a
  scene in the Preview.
- **The recall strip** is the foot itself: ten keys for what you may want at
  any moment, as they lie under your hands (**Q W E R**, **G**, **C**,
  **U I O P**).
- **The middle** is the View, the Preview under it, and the switches that put
  the Preview on air.
- **At the left** are your **INPUTS**, and under them what the scene in your
  hand is made of.
- **At the right** are the show, the stream and the recording, a line that says
  whether anything needs you, and under them the library: sounds, media,
  graphics, overlays, routines and chat.

The board is dark glass, lit from within, and the light tells you what a
thing is doing:

| Light | What it says |
|---|---|
| **Gold**, all of it | Active: the scene on air, the tab that is open, a switch that is on |
| **Amber**, low inside | A key you run the show with, waiting for you |
| **Green** | Next: the Preview and the scene in it. On a small lamp: here, and well |
| **Red** | Danger: the View itself, a live stream, a recording, whatever ends them, and anything broken |
| **Orange** | Look here soon |
| **Blue** | The slate, or going out to somewhere else |
| None, grey | Quiet: nothing is happening there |

A thin line around the window's edge is red while you are recording or live.

**A key with a red edge puts something in the picture at once**, over what the
viewers see: a graphic, an overlay, a message pressed a second time. Everything
else goes to the Preview first, where only you see it, or is one of the switches
beside the Preview, which are there to put it on the air.

**The scene on the air is locked.** At the left you see what it is made of, and
**UNLOCK** lets you change it; from then on every change is seen at once, and
the list has a red edge. A press on the scene's own key, now **UNLOCKED**, locks
it again, and it locks itself when another scene comes on. A scene that is not
on the air is never locked. With the Preview off nothing is
locked, because then every click goes straight to the air.

**The bar along the top tells, and changes nothing.** It has a mark for each
part of the show, with a word under it. A press on one keeps its details open
until the next press, and they say where its keys are. No press on the bar mutes
you, starts anything or ends it.

| Mark | Its light |
|---|---|
| Person and microphone: **MIC** | Your voice's level; **MIC OFF** when you are muted |
| Person: **GUESTS** | Gold for each guest on air; a dot for each guest here |
| Camera: **CAMERAS** | Gold on air, green next, one part for each camera |
| Loudspeaker: **SOUND** | The whole show's level; held open it has the spectrum, low notes at the left |
| Speech bubble: **CHAT** | White while there is something you have not read, orange when a chat is away; dark: no chat is connected. A press opens your viewers' chat |
| Ring: **REC** | Red while recording, with how long; the line is the room left, an hour a part |
| Waves: **STREAM** | Red while you are **LIVE**, with how long |
| Gear: **ENGINE** | The ring is how busy it is, the line its last two minutes, orange for a late frame, red for a dropped one |
| Three points: **DESTINATION** | Where the stream goes, and how each place is |
| Shield: **PREVIEW** | Bright while the Preview is on, red when a click goes straight to air |
| Globe | This board's line to the show; it speaks only when something is wrong |

**The timing lane**, over the View, says how the show stands, and its line is
the whole rundown: a part for each scene, as long as its plan. Gold fills the
scene on air as it runs, green is the one waiting in the Preview. It reads
left to right:
- **ON AIR**: how long the show has run.
- **TO GO**: what is left of the scene on air and of every scene after it.
  It counts each scene's planned length, and a clip's own length. A scene
  with no planned length is not guessed: the lane says how many there are,
  for example **TO GO (2 UNTIMED)**.
- **RUNS**: where the show will end against its length if everything to
  come keeps to plan: **1:20 LONG** (cut something), **0:45 SHORT** (fill),
  or **ON TIME**.
- **OFF AIR IN**: the time to the end. It turns orange in the last minute,
  and past the end it reads **PAST THE END** and counts up.

The end is a field: press it to set the show's length, 15 to 120 minutes, a
minute longer or shorter, or the show's own. Before the show starts the same
field, **LENGTH**, stands beside **START SHOW**. You can change it while the
show runs. The
View's clock counts a scene down to its planned length, then up past it
(**+0:12 over**).

**Inputs (left, at the top).**
- **INPUTS** lists the microphone, each camera, each guest, each web page,
  each screen share and every sound that is playing. Each one has its own controls: **MUTE** for the microphone;
  **INVITE** for a guest, **LET IN** once they are here and **MUTE** once they
  are in the show; **STOP** for a sound.
  A web page has a place for its address (see **A web page** below).
  Cameras are numbered (**Camera 1**, **Camera 2**) and a guest goes by the
  name they gave. Double-click a name to call it what you like; press
  Return to keep it. Clear it and it goes back to the plain name. Names stay
  on this Mac from show to show.
- **With many inputs each is one line**, its **MUTE** still on it. Click the
  arrow at the end of a line to open it; the one that was open closes. Your
  microphone never folds: its level and its keys are always there.
- **Your microphone is open in every scene**, over a guest, a page or a clip,
  from the moment the show is loaded. **MUTE** is the switch, and it holds
  until you press it again: through every transition, under **SLATE**, and if
  the engine has to restart. A scene the show file gives no microphone says
  **off in this scene**.
- **Hold MUTE to cough**, as the key says. While you hold it the microphone is
  off; let go and it is open again. If it is muted, hold it to say a word. A
  guest's **MUTE** and the **M** key do the same.
- **What a fader says is its way back.** Where a level is not at 0 dB, a press
  on its number puts it there.
- **Three dots** come up in the corner of what your pointer is on, a scene, a
  sound, a graphic, a slot or an element, when more can be done with it. A press
  on them opens the same menu as a right-click.
- **Music makes room for a voice.** While you or a guest speaks the music goes
  down, and it comes back when you stop. Long sounds from **Sounds** (15 seconds
  and more) do the same; stings and hits stay as loud as they are. How far is in
  **SOUND**, at the right, in the row **Music**: **Off**, **Some** or **Low**.
- **NOBODY HEARS YOU** comes up when you talk into a muted microphone and the
  show is silent. Press **MUTE**, or **M**.
- **Which camera, which microphone.** The dark field with the device's name on
  its row. Click it and pick another, also while you are on the air: the one
  you have stays on until the new one is there. **Automatic** is the one your Mac would pick.
  **Mirror the Picture** turns a camera left to right, for the viewers too.
  **No Microphone** lets go of it. A device you unplug is waited for, and the
  row says so; nothing else takes its place until you pick it. Your choice
  stays for the next show.
- **How you sound.** **VOICE**, beside the microphone's name, has three settings:
  the **hiss**, left in or taken out; the **tone**, as it is, clear or warm; and a
  **level** that brings your loud and your quiet words together. Each is one
  press, also on the air. They stay for the next show.
- **An audio interface** works as it is, with the microphone in either of its
  first two inputs. Set the interface's gain so that your loudest voice stays
  out of the red. The meter moves before you press START, so you can do this
  first.
- **Levels.** The microphone has a level under its meter, and so does each
  guest once they are connected: a guest's level moves that guest alone, in
  the show and in what the other guests hear. Drag the silver knob to change
  it; a click alone changes nothing, and a double-click puts it back to 0 dB
  (the tick on the line). A guest who drops and comes back starts again at
  0 dB. The Sounds tab has one level for every sound, and SOUND, at the right,
  has the whole show's.

**The library (right, at the bottom).** A switcher on top says which side of it
you see:
- **Media**: every video and picture there is, small. Click one and it is a
  scene in the Preview (on air at once with the Preview off). Or carry it:
  onto a monitor, into a corner of one, onto a scene's tile, between two
  tiles. Gold is on the air, green is next. A red one is missing: click it
  and press **FIND**. Files dropped here from the Finder go into the show at
  its end.
- **Sounds**: click one to play it. While it plays it shows in INPUTS. The
  key left of the sounds' fader says what the fader moves: **EVERY SCENE**,
  or **THIS SCENE** when the scene on the air has a sound level of its
  own. Press **EVERY SCENE** to give the scene on the air its own level
  (it keeps the level you hear), then move the fader; press **THIS SCENE**
  to put it back on every scene's. When you take a scene, the sounds move
  to its level over the transition. Loading a show starts every scene on
  the one level.
- **Graphics**: pick a template, fill in its fields, then **SHOW** or
  **HIDE**. That puts it over whatever is on, and it stays until you hide
  it. Press the clock (**8 S**) first and it goes by itself after 8
  seconds.
  - **WITH** and the scene's name gives it to that scene instead: it comes
    in with the scene and goes with it, and you see it in the Preview
    before it airs.
  - **KEEP** keeps it in the list above for next time. Click a kept one to
    put it up, and again to take it down. Or drag it: onto the Preview or
    a scene's tile to give it to that scene, onto the View to put it on
    the air over every scene. Green means it is waiting with a scene, gold
    means it is on the air.
  - A tile with a graphic carries a small **Aa**. The scene's own list names
    what comes with a scene; the ✕ beside a name takes it off.
- **Overlays**: turn the logo, ticker and clock on or off. Under them is
  what the ticker says:
  - **MY LINES**, **NEWS** or **BOTH**: whose words go by. The list below
    shows them in order, gold for what goes by.
  - Type a line and press **Return** (or **+**): it joins the end of the
    ticker. The **bolt** sends it as **BREAKING** instead: it goes by alone,
    in red, until you take it out.
  - The **✕** on a line takes it out. One of your own goes back into the
    field, so you can change it. A headline stays out until you press its
    **+**.
  - **FEEDS**: paste the address of an RSS or Atom feed and press **ADD**.
    Its headlines are read again by themselves every few minutes. Each feed
    has a switch, and says here when it can't be reached; the headlines it
    last gave stay on.
  - The fader is the speed. **Pause** holds the ticker still. **←** and
    **↑** choose whether the words run past or change one at a time.
- **Routines**: one key that does several things, one after the other. Press
  a key to run it; press it again to stop it where it is.
  - **WATCH ME** makes one: do it once, as you would in the show, and press
    **DONE** at the foot. Every press was a step, and a pause of a second or
    more is kept.
  - The **pencil** opens one. Give it a name, **ADD** a step from the list,
    take one out with its **✕**. The clock on a step's line sets how long it
    waits after the one before it, and moves it earlier or later.
  - **WHEN** lets it begin by itself too: at a time of day, so long after
    **START SHOW**, with a scene, after a video, or when a guest joins.
  - If a step can't be done, the routine stops there and says why. What came
    after it was meant for a show in which that step had worked.
  - At the foot of the library, whatever it shows: **BY THEMSELVES**. While
    it is gold, routines may begin by themselves. One press and none does;
    one that had begun by itself stops where it is. **STOP** beside it ends
    the one that runs.

**The View (middle).**
- **VIEW** is on air: the engine's own picture, shown as soon as the engine
  runs. No stream is needed to see it. While the show isn't running, the
  View carries **START SHOW**; click it to start.
- **PREVIEW** sits under the View. It's what goes on air next. A clip
  waits there on its first frame, which is where it starts on air; **PLAY**
  on the Preview runs it to check it, and **STOP** puts it back on its first
  frame.
  - **PUT ON AIR**, on the Preview, puts it on air. The key says how it will
    go (**WIPE 0.7 s**), and the space bar does the same.
  - **After a take, the next scene is there by itself**: the next one in the
    row that can be shown, or after the last one, the scene that just went
    off. So a show in its order is one press a scene. For another one, click
    it. A second press in haste, while a scene is still coming on, does
    nothing.
- **The bar** on the Preview's right:
  - **CUT**, **MIX**, **WIPE**, **MOVE**, **SLIDE** and **DIP** put the
    Preview on air. **MOVE** flies what is in both scenes from where it
    is to where it goes (the host's camera into its box in Host and guest)
    and fades the rest. **SLIDE** pushes the scene on air out of the frame
    to the right as the new one comes in from the left. **DIP** goes
    through black: the scene on air fades out, then the new one fades in.
    A show with a swipe preset has a **SWIPE** switch too: the new scene
    comes in over the old one, which stays still.
  - **TO BLACK** fades the View to black; it takes two presses. **FROM
    BLACK** brings it back.
  - **SLATE** covers the View with the slate at once, for when something has
    gone wrong. Press it again, or press **BACK TO** on the View, or click the
    scene that is under it, and that scene is back as it was. Any transition
    clears it too. It covers the picture only: the sound goes on, and your
    microphone with it unless you **MUTE** it.
  - **The T-bar**, the tall bar beside the switches (Preview on): drag it
    down to bring the Preview on air by hand. It mixes (or wipes, moves,
    slides, swipes or dips, if that is the switch you picked), and goes
    back when your hand does. **Let go above the mark at half and it goes
    back by itself**, as if nothing had been; let go below it and it
    finishes. The words over the switches say which: **LET GO: BACK** or
    **LET GO: ON AIR**. The picture never stays half way. At the bottom the
    scene is on air and the bar springs back to the top. The sound comes in
    over the switch's length from your first move; it does not follow your
    hand.
- **When the slate goes up by itself**, the View says why, and whether it goes
  by itself:
  - The camera or the guest that is the whole picture has given nothing for
    three seconds. Until then the last picture stays. It is back a moment after
    they are; or put another scene on.
  - This Mac has fallen so far behind that the picture had all but stopped for
    three seconds. It goes when the Mac has kept up for a second.
  - A video's file is gone. Put another scene on.

  In a scene with more than one person, one who drops out never brings the
  slate: the rest of the picture goes on.
- **NO GUEST** or **NO CAMERA** on a scene: there is nobody in it yet, and on
  air it would be the slate. The board asks before it puts it on; press again
  within five seconds if you mean it.
- **The scenes** run along the foot, in the show's order, each with its number
  (the key that puts it in the Preview), its name and a small picture: what it
  looked like when it was last in the Preview or on the air, and until then
  where the things in it are. One click on a scene:
  - **Preview on**: the scene goes to the Preview. Nothing changes on air
    until you press a switch in the bar.
  - **Preview off** (the eye on the Preview turns it off; click the dark
    Preview, or the shield, to turn it back on): the scene goes straight to
    air, with the switch you picked last in the bar (a mix until you pick
    one). As long as it is off, the row is framed in red and says **A CLICK
    GOES ON AIR**. The app always starts with the Preview on.

  A right-click on a scene has both, whichever it is: **Preview** and **Put
  on Air**.

  A scene that has already played can simply be clicked again.

  **Change the show as it runs.** Pick up a scene and carry it:
  - **along the row**, to play it earlier or later. The gap it will go into
    lights up.
  - **onto the Preview**, to have it wait there.
  - **onto the View**, to put it straight on air. The View lights red and
    says so first ("Let go: ON AIR, WIPE 0.7 s"). Whatever waited in the
    Preview goes on waiting.

  **Esc** while you hold it puts it back. **Right-click** a scene to
  **Skip** it: it goes dark and keeps its place, and the show goes past it,
  but you can still click it. **Put Back in the Show** undoes that. **Add
  Again After This** plays it a second time. **Rename…** lets you type a new
  name on the tile; **Return** keeps it. **⌘Z** takes back the last change
  you made to the order, to a scene or to a picture, and **⇧⌘Z** does it
  again; the Edit menu says which.

  **Make a scene.** Press **SCENE** (the **+** at the end of the row) and
  pick what it shows: a camera, a guest, a web page, your screen, a video or a
  picture, by the names they have in INPUTS. It is a new scene at the end of the show. Every
  camera connected to this Mac is in the list, also one the show has not used
  yet, an iPhone's among them.
  **Empty Scene** starts with nothing in it, and **Show a Scene Again** adds
  one you already have. **New Guest** and **New Web Page** give you one more
  of either in INPUTS, with its own link or address.

  **Or carry it there.** Take a camera, a guest, a web page or your screen by
  its name in INPUTS, or a video or a picture from **Media** in the library, and
  drag it:
  - **onto a monitor**: it is a scene of its own, waiting in the Preview, or
    on air at once from the View. If the show has that scene already, it is
    that one, not a second;
  - **into a corner of a monitor**: it goes in that corner of the scene that is
    there, as large as the box that lights up. If the scene has it already, it
    moves to that corner;
  - **onto a scene's tile**: it goes into that scene. **Between two tiles** it is
    a new scene there;
  - **onto the scene's own list**, under the inputs: into the scene it shows.

  The place lights up before you let go, and the words say what happens: green
  where nobody sees it yet, **red** with **ON AIR** where viewers would at once.
  **Esc** puts it back. Files from the Finder go to the same places.

  To put more in a scene, click its tile so it is in the Preview, and press
  **ADD** under the inputs: the same list. The first thing
  fills the picture; the next ones go in a corner, and you move and size
  them in the Preview. You can also drop a file from the Finder on the list.
  What is higher in the list is in front: drag a name over or under another.
  Right-click a name for **Rename…**, **Bring to Front**, **Send to Back** and
  **Take Out of the Scene**; an open row has an **✕** that takes it out too. Your show's
  own scenes change the same way.

  **Breaking news.** Press **BREAKING** at the end of the row, or **B**.
  Type the headline and press **Return**: it is the next scene, with the
  breaking banner already on it, and it goes where a click on its tile
  would: into the Preview, or straight to air with the Preview off. The key
  beside the headline says which. It goes over the scene you used last time;
  pick another under the headline. **Esc** puts the scenes back and keeps
  what you typed. **⌘Z** takes the scene back out, also when it waits in the Preview; what
  was there before it is back. A scene on the air stays.

  **Drop in a video or a picture.** Drag a file from the Finder onto the
  board, even in the middle of the show:
  - **between two scenes**, to put it in the show there;
  - **onto the Preview**, to have it wait there;
  - **onto the View**, to put it on air as soon as it is ready, a second or
    so. If it takes longer than five seconds, or you put something else on
    in the meantime, it waits in the row for a click instead;
  - **into a corner of a monitor**, **onto a scene's tile** or **onto the Scene
    list**, to put it into that scene.

  It gets a tile like any scene, so you can move it, skip it, size it in the
  Preview, or give it a graphic. The tile says **GETTING READY** until it can
  go on air. **SCENE > Video or Picture…** picks files from a window instead. A
  very large video this Mac cannot play smoothly is made lighter first; the
  board shows how far that is, with **STOP** beside it. Your own file is
  never changed: the show plays its own copy, so you can move the file or
  unplug its disk. A copy nothing plays any more is cleared away after a
  week.

  **A file is missing.** A show opens also when some of its files have been
  moved or renamed. Under **START** the board says which, with **FIND** beside
  it: pick the file, and the show has it again. If others are missing too, the
  ones in the same place are found with it. A scene that was only that file has
  a red tile, **MISSING**; you can drop the file on that tile instead. The rest
  of the show is as ever, so **START** still works (it asks once more), and you
  can find a file while you are on the air.

  Your order, your scenes and where you put the pictures are kept for this
  show, also when you start it another day. **SCENE > Put the Show Back as
  Written** returns to the show as it was made, and **⌘Z** right after
  brings yours back. The show's files are never changed.

  **Move a picture where it is.** In the Preview, drag a camera, a guest or
  a clip to move it, and drag a corner to make it bigger or smaller. Drag an
  edge over it to cut that side off; drag the edge back and it is there
  again. It settles on the frame's edges and middle and on the other pictures' lines;
  hold **⌘** to place it freely. Click a picture for the rest of its
  controls; double-click it to put it back the way the show has it. **Esc**
  while you hold it puts it back too. With the Preview off you do the same
  on the View, and the viewers see it as you do it.

  **How a picture comes and goes.** What you show with the eye, put in with
  **+** or take out comes in softly and goes the same way. Right-click its row
  in the scene's list, **Comes and Goes**: **Cut**, **Fade**, **Slide** or
  **Grow**, and how long. It is for this scene alone, or for every scene when
  the open row says **EVERY SCENE**. A picture you send to one of the seven
  places glides there; one you drag is where your hand is.

  **Take a green screen out.** Click the camera or the guest in the Scene
  list, and press the green dot after **Remove**: the wall behind them is
  gone, and what is under them in the list shows through. The blue dot does
  it for a blue wall, the black one for a logo on black. The fader beside it
  says how much goes: a little more if some of the wall is still there, a
  little less if they begin to go with it. Press the dot again to leave the
  wall in.

  **Put something behind them.** With the wall out, **BEHIND** stands at the
  end of that line. Press it and pick any picture or video of the show, or
  **Picture or Video…** for a file of yours. It covers the whole picture,
  whatever its shape; a video goes round and round, without its sound. Pick
  another and it takes the first one's place; **Nothing** takes it away. In
  the scene on the air it is seen at once, so put it there in the Preview.

  **Make a picture look right.** Press a name in the Scene list and it opens,
  with all of its settings in sight, each a key with its name; the others wait
  under **3 more** while it needs their room, and the same press closes it. The
  lit key is what the fader under them moves. A setting that is not as it came
  says how much on its key, and a press on the fader's number puts it back.
  **Light** and **Contrast** help a dark guest; **Color** at -100% is black
  and white; **Warmth** makes two cameras match, warmer to the right and
  colder to the left; **Sharp** helps a soft picture; **Blur** hides what
  a picture shows, at 100% whoever is in it; **Corners** makes a square
  picture a circle. **RESET** puts all of it back the way the show has it. In a
  low window an element with words or lines of its own has the settings in a
  menu, on the word beside the fader.

  **Read over a video.** A video in a scene has a speaker on its row. Press
  it, and nobody hears the video while you read; press it again when they
  should. For something in between, open the row, press **Sound**, and drag the
  fader down until your voice is well over it. It is for
  this scene alone, so the same video can be heard in the next one.

  **A video plays from its start each time you show it.** Leave one in a scene
  with its eye shut, and press the eye when you come to it: it begins there and
  then, with its sound. In the Preview it waits on its first picture. While it
  is on the air its row says how much is left, **0:12 left**, and **over** when
  it has ended; a **▶** is beside it then, and plays it once more. What it does
  after its last picture is the key at the foot of its open row: **THEN STOPS**
  and stays on that picture, **THEN HIDES** and is gone, or **THEN REPEATS**.

  **Videos and animations you can see through.** One whose file has a clear
  background keeps it: a DJ loop, a logo that turns, an animated title. What is
  under it in the scene shows through, with clean edges. Drop it on the board
  like any other video. It has to be a kind that can be clear: **ProRes 4444**,
  or **HEVC with alpha** as Apple's own tools write it. A picture is a **PNG**.
  An animated GIF or a WebM is not read yet.

  **A picture over your shoulder.** In the scene's list press **+ ADD**, then
  **Over the Shoulder**: words alone, or any video or picture. It stands
  beside you in a frame, on the side where nothing else is, and its headline
  is ready to be typed in its open row. Press **Return** to put the words in;
  on the air, words you have not finished stay on the board until then. The
  small pictures of places take it to the other side, or to the **whole
  screen** and back: it glides there, and is the same box. Drag it on the
  monitor to put it anywhere, and its edges to give it any shape.

  Its look is on the fader, like everything else: **Panel**, **Band**,
  **Edge**, **Corners** and **Shadow**, each with its color beside it. Right-click the row, **Frame**, **Make Every
  Frame Look Like This** gives the show's other frames that look; a new one
  has it from the start. The first of the small keys takes any picture out of
  its frame or puts it in one: your camera, a guest, a web page. Two guests in
  frames with their names under them are two boxes side by side.

  **A chart.** Drop a table (`.csv`, as any spreadsheet saves one) or a chart
  file (`.json`) on the board like a video, on a scene, a monitor or the
  Media side. The first column is the years, or whatever the lines go along;
  each other one is a line. It is drawn for the place it is in, so put it
  **Over the Shoulder** and its words are still read. In its open row each
  line is a key: press one to take it out, press it again to bring it back;
  a right-click shows only that one. **PANELS** gives each line its own
  small chart in its own unit, **TOGETHER** puts them on one. For the two
  looks in one story, have a scene with it over your shoulder in panels and
  the next with it full screen, together, and press **MOVE**: the one becomes
  the other.

  Under it there is always what the file says about itself ("Model scenario,
  not a forecast") and where the numbers are from. In a table those are lines
  before it: `# title: …`, `# label: …`, `# source: …`. A line the file marks
  as not for air is not on the board at all.

  **A whole story.** Press **T**, or right-click **+ SCENE** and choose
  **A Whole Story**. Its desk opens under the inputs; the scenes and what is on
  the air stay where they are. Choose what kind it is, for example **Video, They
  Speak**: you read it, you talk over a video, then somebody in a video
  speaks. Type the headline. Drop a video on each part that is still dark,
  from **Media** or from the Finder, or click the part and choose one. The
  field beside whoever speaks is for their name: **Ana Ruiz, harbour
  master**. Then **NEXT** puts every scene of it straight after the one on
  the air, and **AT END** (Return) at the end of the show.

  The sound of the video you talk over is already off, and the headline and
  the name come in by themselves. The kind is only a beginning: click a part
  and **Then** adds another one after it, or take the part out. **You** is
  the scene you read from, as you have it; click it to read from another.
  **Esc** puts the desk away, and **⌘Z** takes the whole story back.

  A scene can come on air its own way, if the show says so: a wipe, a
  sting, or a particular way from one scene to another. Its tile says it
  (e.g. **WIPE 0.7 s**). The space bar, and a click with the Preview off,
  bring it in that way. **SPACE**, the field under the switches, always says
  how the space bar will go: in green when it is the next scene's own way.
  Press it to have the space bar go another way, or to set how long that way
  takes and what it looks like; nothing goes on the air by it. Pressing a
  switch yourself always does what the switch says.

- **Keys.** A key does what a click does, nothing more:
  - **1** to **9**, then **0**: the scene with that number in its corner.
  - **Space**: the next thing goes on air. With the Preview on, the Preview
    goes, the way that **SPACE** under the switches says (the switch you pressed
    last, or picked there). With the Preview off, the next scene goes. One you skipped, or
    one whose clip is missing or still getting ready, is passed over, and
    the board says so.
    With nothing in the Preview the bar says **PICK A SCENE**, and a press
    says so too.
  - **G**, **Q W E R**, **U I O P** and **C**: fast recall (below).
  - **B**: breaking news (above).
  - **S**: the slate, and off again.
  - **T**: a whole story (above).
  - **M**: mutes your microphone, or opens it. Hold it to cough.
  - **Esc**: an armed button (STOP SHOW, END STREAM, STOP REC, TO BLACK)
    stands down; a scene, a picture, a graphic or a file in your hand goes
    back.

  The stops have no key; they always take two presses by hand. Holding any
  other key down fires it once. While you type a name or a headline, keys go to it.
  The keys are the same with the soundboard's window in front.

- **Press once.** Every press counts, also while the show is still answering
  the one before. Click a scene and press a switch right after it: that scene
  goes. Click three scenes quickly: the last one is in the Preview. The same
  switch pressed twice within half a second is one press. A press that slides
  a little is a press still; only what leaves its tile is carried. When the
  show says no, the reason stands over the scenes for a few seconds, and what
  you had pressed after it is not done.

- **Fast recall.** Ten keys along the foot of the board, always in sight. Fill
  them before the show; on the air you never have to look for anything.
  - **G** is the graphic of the scene on air. Press it and it is up, press it
    again and it is down. The key shows its words, and is gold while it is up.
    A scene with none of its own and a guest in it has the guest's name there.
    With nothing to show it is dark, and says why.
  - **Q W E R** and **U I O P** are eight slots, and what is in them is up to
    you: a graphic, a video, a picture, a sound, a routine, an overlay, a scene.
    Click an empty one to choose, or carry something onto it from the library
    or from the scenes. A right-click on anything in the library has **Put in
    Slot** too.
  - **C** takes down every graphic that you put up by hand, and breaking news.
    What came with the scene stays, and so do the logo and the clock.

  One rule for all of them: **what covers the whole picture goes to the
  Preview** (a video, a picture, a scene) and waits for **Space**. **What goes
  over the picture, or is a sound, goes at once**, and the same key takes it
  off again. A slot is gold while its thing is on the air and green while it is
  in the Preview. It is dark when its file is missing; press it and the board
  helps you find the file.

  To fill them quickly, press **/** (or **Command-F**) and type a few letters
  of a name, or the number of a scene. Each line says where it goes, and
  **Return** does it: scenes, videos and pictures go to the Preview; graphics,
  sounds, routines and overlays go on the first empty key, and then you type the
  next. **Tab** goes down the list, **Escape** puts the library back, and a line
  can be carried onto any key. **Find by Name…** in a slot's own menu looks for
  what goes on that key. Nothing goes on the air from here: looking for things
  is for before the show, or while a clip plays.

  Nothing moves the slots but you: carry one onto another and they change
  places, right-click one to change or to empty it. They are kept on this Mac,
  each show its own; a new show starts with eight empty ones. A fast double
  press counts once.

  While a field is open the letters are words, not keys: the strip says **KEYS
  ARE TYPING**, and its letters go faint. Letters that come quickly one after
  the other do nothing either, nor does the rest of a word when its field has
  just gone away.

**The show, the stream and the recording (right, at the top)**, each with its
state, its time and one key. **STOP SHOW**, **END STREAM** and **STOP
REC** take two presses: the first press arms the button (full red, counting
down from 3) and the second press acts. There is no dialog. **SOUND** says how
loud the show is; click it and it
shows the loudness against its target, the peak, and the whole show's level. Under them are the
two things that hold the sound together for you:
- **Even out** brings loud moments down so quiet ones are heard: **Off**,
  **Gentle**, **Medium** or **Strong**, and the show's own setting when it has
  one. The number beside it is how much it is holding back right now. **Off**
  keeps the setting; press it again and it is back as it was.
- **Auto level** rides the whole show toward its loudness target.

Both go back to the show's own settings when a show is loaded.

**What needs you** has a line of its own under them. **Nothing needs you** is
the good news. Otherwise the most urgent thing stands there with its reason, and
**+2** beside it says that there are two more; click it to read them all.

A press the show refuses is said over the scenes, where your hand is.

The Stream Deck still works beside the board. The deck's keys and the board
send the same commands.

## The Mac stays awake

While a show runs, streams or records, and while a web page is open, the Mac
does not go to sleep and its display does not turn off, on battery too. None
of its settings are changed. Closing the lid still puts it to sleep, and a
battery still runs out: plug it in for a show.

## Another show

**File > Open Show…** (**⌘O**) opens another show package: pick its folder.
With no show loaded, the View and **SHOW** carry **OPEN SHOW**, which does the
same. While a show runs, it can't be swapped: stop it first.

## A suggested first run

1. Click **START SHOW** on the View.
2. Press **START STREAM** if you want the stream running, twice, for the first
   press turns the key into **GO LIVE NOW** for a moment, and **START REC**
   if you want a take to watch back.
3. In the library's **Overlays**, turn on **LOGO**, **CLOCK** and
   **TICKER**. Type a line for the ticker and press **Return**.
4. Click **Host camera** (A2): it goes to the Preview. Press **MIX**.
5. In **Graphics**, fill in the name, press **SHOW**, wait, then press
   **HIDE**. Then click **Host and guest** (A3), press **WITH HOST AND
   GUEST** and look at the Preview: the name is on it, and comes in with it
   in the next step.
6. Press **MOVE**. Your camera flies
   from the whole frame into its box, and the guest's box fades in beside
   it; it stays empty until a guest joins, and the show stays on air.
7. Play a sound from **Sounds**.
8. Turn the Preview off (the eye). Click **Host camera**: it goes straight
   to air with a mix. Turn the Preview back on.
9. Click **Field report** (B2), then press **SLIDE**: the report comes in
   from the left and pushes Host camera out to the right.
10. Click **Close** (C2), then press **DIP**: the show goes through black
    to the close. Then **STOP REC**, **END STREAM** and **STOP SHOW**, each
    pressed twice.

## When you are done

Quit the board (**⌘Q**) and everything turns off: the engine (so the camera
and the microphone), the control plane, the media server and the deck
bridge, as `scripts/nbe down` does. On the air (streaming or recording), the
first **⌘Q** only arms: the board says so, and a second **⌘Q** within 3
seconds stops the show as **STOP SHOW** does, then turns everything off.
Closing the board's window on the air leaves the show running; click the
Dock icon to bring the window back. Off the air, closing the window quits.
`scripts/nbe down` still turns everything off by hand; what it did on quit
is in `~/.nbe/run/down-on-quit.log`.

## What you read

**PROMPTER**, over the microphone, or **⇧⌘P**, lets a small window down under
the built-in camera with what you want to read. Drag it by its foot to
another camera, and pull its edges to make it larger.

- **The script is one text file.** **NEW SCRIPT** makes one with the name of
  every scene of the show in it; **OPEN…** takes one you have (`.txt`,
  `.md`). NBE remembers it for the show.
- **A line with `#` and a scene's name begins that scene's words:**

      # Host camera
      Good evening. The coast road is closed tonight.

      # Field report
      Our reporter is at the harbour.

  When the scene goes on air, the text is there. A scene that comes twice in
  the show takes the next words of its name.
- **It goes on while you talk and waits while you don't.** There is nothing
  to press. **−** and **+** set how many words a minute. With **WITH MY
  VOICE** off it goes on by itself, and **HOLD** stops it either way. Two
  fingers on the trackpad move it by hand.
- **EDIT**, or a double click on the words, lets you type; **DONE** or
  **Escape** goes back to reading. It is saved as you type. If you change the
  file in another program, the new words are there within a second.

Your viewers never see it: it is not in the picture. It is a window on this
Mac's screen, though, so it can be in the picture of a screen you show.

## A guest

A guest joins from a web browser with one link: no app, no password. They
see themselves, choose their camera and microphone, press **JOIN**, and hear
the show without their own voice (headphones, so the show does not hear
itself through them). From then on their page says, large, where they stand:
**BACKSTAGE**, **STAND BY** when the scene in the Preview shows them, and
**YOU ARE ON THE AIR**.

1. In **INPUTS**, press **INVITE** on the guest's row. The show waits for them
   from then on, and their invite is copied: paste it into a message to them.
   The row says **waiting for** and their name. **COPY INVITE** copies it again,
   and **CANCEL** stops the waiting: that invite lets nobody in any more.
   - The key's arrow offers **Invite Someone You Trust**: direct and a little
     faster, but the guest's browser learns this Mac's address. A plain press
     never does that.
2. The guest opens the invite, allows the camera, checks their picture and
   level, and presses **JOIN**.
   - **No camera?** They join all the same, by their voice: the page does it by
     itself when there is none, or they pick **No camera, only my voice**. The
     viewers see their name, and bars that move as they speak. Double-click
     **Guest 1** in **INPUTS** and type who they are: the viewers read that,
     at once, also on the air.
3. The guest's row says **backstage**. They hear the show, and nobody hears
   them yet: a white line on their row shows their voice arriving. Hold **TALK**
   for a word aside; you hear their answer, and the viewers hear neither.
4. Put **Guest** (B1, full frame) or **Host and guest** (A3, the two-shot) on
   air. **That is all it takes: from the moment they are seen, they are
   heard.** They stay in the show over your next scene too, until you mute them,
   send them backstage or drop them. If their picture stops, the row says that
   they are gone and keeps all of its keys while it waits for them.
   - **LET IN** on their row lets them speak before they are seen, or without
     being seen at all. Once they are in, **MUTE** is there instead.
   - **Send Backstage** is under the three dots on their name.
   - **Words for their screen**: right-click their name and choose a card
     ("Please wrap up", "Stand by, you are next"), and it is on their own page.
     Their row says what they read until you take it off. The viewers do not
     see it. With their row open, the same is under their level, and there you
     can write words of your own.
5. An invite lasts an hour. Each join and each reconnect uses one of its 20;
   opening or reloading the page does not. Once the guest has joined, the
   invite works only from where they joined, so a forwarded copy is useless.
   The three dots on their name have **Copy a New Invite**; the old one keeps
   working until it runs out, or until you press **DROP**.
6. **DROP** hangs up: their picture and sound no longer reach this Mac, their
   page says that the call is over, and no invite of theirs lets anybody in.

For now the guest is on **this Mac**: the invite's address is
`http://127.0.0.1:8464/guest#…`, and a browser grants the camera to plain
`http` only on the same machine. A guest anywhere else needs an https tunnel
pointed at `127.0.0.1:8464` (set `NBE_GUEST_ORIGIN` to its address and
`NBE_GUEST_TRUST_PROXY=1`) and a TURN relay (`NBE_TURN_SECRET`,
`NBE_TURN_URIS`). Neither is set up yet.

## A web page

A news site, a streamed clip, or a page a guest asks you to show, over the
whole picture.

1. In **INPUTS**, click the web page's address, type or paste one (a site's name
   is enough: `apnews.com`), and press Return or **GO**. Words that are no
   address are searched for. You can drop a link on it too. Nothing is on the
   air yet: the row turns green when the page is up.
2. Click **Web page** (B4): it goes to the Preview. Take it like any scene.
3. The keys on its row, as on a browser's window:
   - **The window** opens the page on this Mac, where you scroll, click and
     type in it. Viewers see the page move, never your pointer or the window
     itself. The two letters in its bar make the page's words smaller or
     bigger.
   - **The arrows** put the page's clip over the whole picture; press again
     for the whole page.
   - **The dashed square** takes the page's background away: see below.
   - **The cross** closes the page. Its scene is empty until you open another.

While the page is on the air, **GO** is red: the viewers would see the page
change.

**An alert box, a player, a chat over the picture.** Many sites for streamers
give you a private address for these: a page with only the thing itself on it.
Open it as any page, press **the dashed square**, and only what is on the page
shows, over the scene. Put the page in a scene with your camera, over the whole
picture: it is as large as its maker meant. NBE remembers the key for that
address, so the next time it comes up right by itself, in any show.

**Its sound.** Viewers hear what the page plays while it is on the air. The
first time, macOS has to be told that they may: the speaker on the page's row
is orange and struck. Press it, and macOS asks whether **NBE Web Page** may
record this Mac's sound; it hears only its own page. Press **Allow** and that
is done (macOS asks again after an update of the app). From then on the speaker
is the page's mute, with its own fader beside it: sites are often louder than
your clips. While viewers hear the page, this Mac does not play it as well.

What you sign in to and the cookie choices you make are kept on this Mac from
show to show, apart from Safari's.

## Your screen

Slides, a video call, an app, or the whole screen of this Mac, in a scene.

1. Press **SCENE** (or the **+** in a scene's own list) and pick **Screen
   share**. macOS opens its own list: choose a window, an app or a screen.
   Only what you choose there can be seen, and nothing is on the air yet.
2. Take its scene like any other. In a scene with your camera it comes in a
   corner; move and size it with the mouse.

On its row in **INPUTS**, **CHANGE** opens the list again: viewers see what they saw
until you have chosen. The cross stops sharing, and so does **Stop Sharing** in
macOS's menu bar: viewers no longer see it at once. If the window is closed or
put in the Dock, its last picture stays and the row says so.

**Its sound.** Viewers hear the window or app you share, with a mute and a fader
on its row. You go on hearing it from the app itself. A whole screen has no
sound: this Mac also plays your show, and that would be heard twice.

After you load a show, choose again: what you share is for the show you have,
and is never kept.

## Your show in Zoom or Meet

Be in a video call as your whole show: scenes, graphics and all.

1. In **OUT**, under **CAMERA FOR ZOOM, MEET**, press **On**.
2. In Zoom, Meet or any other program that asks for a camera, choose **OBS
   Virtual Camera**. That is the camera macOS allows on this Mac; OBS itself
   stays closed. If you do open OBS, do not start its virtual camera as well.

The people in the call see what is on the air. Your own picture may look
mirrored to you there; to them it is not.

**The sound is chosen there too:** pick your microphone in the call. Clips and
guests are not heard in the call.

It stays on for your next show, until you press **Off**. If the call shows no
picture, the panel and the notices under it say why.

## Your viewers' chat

Open **Chat** in the library (or press the bubble on the top bar) and say whose
chat it is. It is only read, and kept for the next show. YouTube's and Twitch's
come as one list; the **CHATS** key at its foot brings the two back.

- **Twitch:** your channel's name. No account and no key.
- **YouTube:** your channel's name (it begins with @) and, once, a key of your
  own from Google. It is free. On console.cloud.google.com make a project,
  switch on **YouTube Data API v3**, then **Credentials**, **Create
  credentials**, **API key**, and paste it into the board, never into a message
  to anybody. It is kept on this Mac alone, can read what is public and can
  write nothing. It gives about five hours of chat a day.
- YouTube's chat begins with your stream: until then the board says that it
  waits. For a stream that is not public, give the stream's own address in place
  of the channel.

Then:

- **Press a message** and it is lined up: it turns green, and the list stands
  still. **Press it again** and it is on the air as a headline, with the writer's
  name under it. A third press takes it down. **Esc** lets go of one that is
  lined up, and so does a press on another.
- **Drag it onto a scene** and it comes in with that scene. A right click keeps
  it in **Graphics**.
- The list stands still while your hand is over it; the key at its foot says
  how many wait, and brings the newest.
- What a moderator removes goes from the list, and from the air.
- A message somebody paid for says how much, in green.
- Emoji are left out on the air. A message in letters your show's font does not
  have is dim: it cannot be shown.
- The bubble on the top bar is lit while there is something you have not read.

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

## Streaming to YouTube, to Twitch, or to a server of your own

The STREAM panel has three keys: **YouTube**, **Twitch** and **Custom**. The
stream goes to every one that is lit, at the same time.

1. Press **YouTube**. The first time, it asks for your stream key: YouTube
   Studio has it under Go live, Stream. Paste it and press Return. The key
   lights amber: *ready*. Twitch is the same; its key is in the Creator
   Dashboard, under Settings, Stream (Primary Stream key).
2. Press **START STREAM** once the show runs, and again when it says **GO LIVE
   NOW**. Each key turns its platform's own
   colour and says *live* when that platform is taking the stream.

You give a key once; it is kept for the next show. **KEYS**, at the top of the
panel, opens the fields again: paste a new key over an old one, or **Forget**
one. A key you gave is never shown again, not on the board and not in a log. It
is in `~/.nbe/stream-places.json`, which only your account can read.

- **During the show** a press adds a place, and its viewers join with a clean
  picture. To leave a place that is live, press it twice: its audience loses
  the show. The others notice nothing either way. The last one stays on until
  you press END STREAM.
- **A key turns orange** when its platform is not taking the stream, and the
  notices at the right say why. *refused*: it did not take your
  stream key, so paste the key again under KEYS. *no contact*: it cannot be
  reached. *lost*: the connection dropped. Each is tried again by itself.
- **Custom** is any other server that takes RTMP. Under KEYS, give its address
  (`rtmp://` or `rtmps://`) and, if it is not part of that, its key.
- **With no key lit**, the panel says where START STREAM would go: *stays on
  this Mac* is the local media server, for a rehearsal.
- **The picture is as good as the least of them takes.** Twitch takes 6 Mbps,
  so with Twitch lit YouTube gets 6 Mbps too. Your uplink carries the stream
  once for each place.

The View on a phone or a browser in the house keeps playing while the stream
goes out. DUMP and END STREAM are for all of them.

### Captions for your viewers

Press **CC** on the STREAM panel. It turns gold, and the show's captions go out
inside the stream, for each viewer on YouTube or Twitch to turn on. Beside it,
**FOOT** or **TOP** says where they stand in the picture; put them at the top
when a lower third or the ticker is at the foot.

- **YouTube** has to be told before each broadcast, in Studio's stream
  settings: Closed captions on, **Embedded 608/708**, normal latency. Leave
  that off, and CC too, for a show with no captions: with it on, YouTube does
  not make its own.
- **Twitch** needs nothing. Its replay keeps them.
- **Try it once** on an unlisted broadcast before you rely on it on YouTube.
- **DUMP takes the captions too**: no word of what you dumped is in one, not
  even in one that was written after it.
- With a **delay**, a caption is on the picture it belongs to. With none, one
  that is written while you speak comes late.
- Your recording has the same captions beside it, in a `.vtt` file.

**What you say, written down as you say it:** the key with the microphone,
beside CC. It is off until you press it, and stays as you left it. The first
time, fetch what it needs (about 90 MB, once):

```
~/.nbe/bin/nbe-latest fetch-scribe
```

- It runs on this Mac, and nothing you say leaves it.
- It hears your microphone as your audience does: nothing while you are muted
  or talk to a guest alone, and no guest, clip or web page.
- **Gold**: it hears you. Open KEYS to read the last words it wrote. **Orange**:
  it stopped, and is being started again, or it is not on this Mac. The show
  goes on as it was either way.
- It will get words wrong, names above all. A DUMP takes its words too.

A `~/.nbe/stream-url` file from before still works: it is the Custom key until
you give Custom an address on the board.

## Your recording

**REC** makes a file of your show, in its `recordings` folder. It plays and
uploads like any other video. Inside it, beside the show's sound, is **each voice on a
track of its own**: your microphone, videos and web pages, music, sounds, and
each guest by name. A player leaves them alone. An editor such as DaVinci
Resolve or Final Cut finds them, so a guest who was too quiet, or a cough, can
be mended afterwards.

- Each track has what the viewers heard of it, by its fader. What you muted is
  in none of them.
- A guest who joins after you pressed REC, and whom the show has no place for,
  is on **Other guests**.
- **Each guest has a file of their own beside it**, named after them: their
  whole picture and their voice as they came in, whatever the show had on, what
  you muted and what they said backstage included. It is exactly as long as the
  show's file: lay it over the show in an editor and the two are in step.
  - They read before they join that the show may record them, and see a red dot
    for as long as it does.
  - It is about 2 GB an hour for each guest. With less than 4 GB free on the
    disk they are left out, so that the show itself has the room, and a notice
    says so.
- Some editors show the tracks' names and some only their numbers: 1 is the
  whole show, 2 your microphone, 3 videos and web pages, 4 music, 5 sounds,
  then the guests.
- The tracks make a recording larger: about half a gigabyte an hour.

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
