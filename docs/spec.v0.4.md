# NBE SPEC v0.4  
**News Broadcasting Engine**  
Status: normative specification — self-contained. Supersedes SPEC v0.3 (patch level v0.3.3), which remains in `docs/` as history.

v0.4 is written after the midpoint integration review (`docs/review-midpoint-report.md`, merged as PR #8). It closes the gaps Prompts 07–13 cannot execute without, and nothing else. Two of its entries are **corrections**: the declared target hardware was wrong, and a schema hook reserved in v0.3.2 is being retired rather than resolved.

| # | Change | Sections |
|---|---|---|
| 1 | **Target-hardware correction.** §0.1 named Apple Silicon as the primary target. The reference machine is an Intel MacBook Pro with discrete AMD graphics, and that is the mission rather than a fallback. | 0.1 (corrected), 0.3 (new) |
| 2 | **Package resource model.** A schema-legal, preflight-passing package could exceed the reference machine by an order of magnitude: `vramBudgetMib` has no maximum, `assets` has no `maxItems`, and preflight enforced no resource model at all. v0.4 makes package demand a preflight check, speaking both memory models. | 12.11 (new), 19.2 |
| 3 | **`viewItemStartFrame` in the resync snapshot**, and the rule that an empty `visibleOverlays` array clears. §5.9.4 said *what* is on air but not *since when*, so a resynced timed item restarted from its first frame; and "no overlays" was a state the snapshot could not express. The clearing rule is implemented with the overlay level itself (Prompt 07) — the engine has no overlay level to clear today. | 5.9.4 |
| 4 | **`showState` in telemetry.** The §10.1 tick carried no show state; it rode only on `stateChange`, so a client holding telemetry alone could not say whether the show was running. | 10.1, 10.1.1 |
| 5 | **`sequenceRef` retired.** The v0.3.2 reservation is withdrawn rather than resolved: the hook is deleted from the schema and the `sequence.*` commands with it. | 16.4 (amended), 3.1, 16.0, Appendix A |
| 6 | **Contradictory items are a preflight failure.** `{"kind":"slate","sceneRef":…}` validated schema-clean and passed preflight while being semantically contradictory — the engine drew a slate and the audio path resolved the scene. | 17.5 (new), 19.2 |
| 7 | **House-rate reconciliation.** Nothing compared the engine's rate with the package's, so a 25 fps package on a 30 fps engine mis-mapped every asset undetected. `show.load` rejects; preflight warns. | 7.15, 16.1 (failure modes), 19.2 |

Schema impact: `schemas/manifest.v0.4.json` removes the `sequenceRef` hook and adds no new required fields. A v0.3 manifest is a valid v0.4 manifest **unless** it uses `sequenceRef` **or** declares a stream protocol v0.4.5 refuses (`srt`, `whip` — see §9.4's refusal rule).

*Amended 2026-09-22 (§2c). The sentence read:* ~~"A v0.3 manifest that does not use `sequenceRef` is a valid v0.4 manifest."~~ *v0.4.5 narrowed `outputs.stream.protocol` to `["rtmp"]`, which made that false for a manifest declaring `srt` or `whip` — and the exception was stated only in v0.4.5's changelog entry and in §9.4, so a reader of this preamble learned a rule the tree no longer keeps. PR #29's two-key pass proved it against the v0.3 fixture: adding `protocol: "srt"` to a `sequenceRef`-free v0.3 manifest yields* `manifest declares stream protocol "srt", which this build does not implement`. *The first half stands unchanged: `url` and `tapPath` are optional, so v0.4.5 still adds no new required fields.*

v0.4.46 — **drafted by engineering under the operator's goal of 2026-12-19
("make operating my show effortlessly intuitive: I can run a live show by
intuition alone, with every control where my hand expects it"); each row
ratified by the merge of the PR that built it.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **`scripts/nbe down` ends a running show as STOP does, and the control plane closes on its signal** (AC-5's record; the gap the operator named on 2026-12-19). `down` sent SIGTERM to each component; the control plane had no handler, so Node exited at once, `close()` never ran, and a running show's record kept its running copy (`ended: null`), read afterwards as NOT proven with no end. Two changes. (a) `down` first asks this session's control plane, as admin, for `show.stop` with `quiesceOutputs` when the show is RUNNING: the engine ends the recording and the stream cleanly, and the record closes as a stopped show's (proven when its evidence holds). Any other state, or no answer, is said and left alone, and `down` goes on. (b) On SIGTERM or SIGINT the control plane closes itself, which ends an open record (`cp-shutdown`, NOT proven: the show was not stopped), and exits 0; a close that has not finished in 4 s exits 1. | AC-5, launcher | `index.ts` `closeOnSignals`; `nbe-helper.mjs stop-show`; `scripts/nbe` `down`; `close-on-signals.test.ts`; `launcher.test.ts` |
| 2 | **The View is visible from the moment the engine runs, with no stream** (the operator's principle 3: nothing waits for START SHOW or START STREAM to be visible). The board's View picture was the stream played back from the media server, so it was black until START STREAM. The engine now serves the View as it serves the Preview (GUI PR 5): with `NBE_VIEW_THUMBS=<port>`, a loopback port carrying the View's own frames at 1920x1080, ten a second, under their own magic (`NBEVIW01`), copied after the View's submission is stamped so the frame's timing is unchanged; nothing is read back while no client is connected. The board shows that picture whenever it arrives, and falls back to the stream's playback otherwise. A client of one bus refuses the other's frames, by name. `scripts/nbe up` starts the engine and the board with it (port 8472, `--view PORT`, `--no-view`). The thumbnails-on dress rehearsal now runs both buses and fails if the View sent nothing. | 5.6 (board), 10 | `thumbs.rs` `ThumbBus`; `render.rs` `enable_view_thumbs`; `tests/preview_thumbs.rs` (the View's own pixels, size and magic; the Preview reads nothing back); `PreviewThumbs.swift`, `PreviewPicture.swift` `ViewSource`; `PreviewThumbsTests`, `ViewSourceTests`; `launcher.test.ts`; `ci.yml` (dress, thumbnails on) |
| 3 | **Board v3: the operating window, by the operator's circulation plan** (the direction of 2026-12-19, principles 1–6 and 10; `--operate` only, `--board` unchanged). One screen with nothing to scroll: a layout that fits the pictures to the height left and gives the columns the width the View does not need, from 1024x680 up. **In** (left): the microphone, each camera, each guest and each sound playing, each with its own controls (MUTE by `audio.bus.set`; CONNECT, MUTE and a link for a guest; STOP for a sound by `soundboard.stop`); below them the library, one panel with a switcher on top (Sounds, Graphics, Overlays). **The program** (centre): the View over the smaller Preview, the transition bar snug on the Preview's right under the View, the scenes below, each tile the scene's own name. **Out** (right): the show, the stream, the recording, the sound that leaves. Red is on air and green next in every zone. **Monitors are switches**: the View carries START SHOW while the show is not running; the Preview turns off and on where it sits. **The monitors on screen set the safety level**: with the Preview on, a scene click stages the Preview and only a transition switch puts it on air; with the View alone, a click puts the scene on air with the transition in force (the operator's pick, else the show's first that is not a cut; a pair's preset will come first once the package has a pair table). A scene that played (DONE) or failed is made ready (`item.reset`) by the same click. The word "take" is gone from the window. **Stops arm, no dialog**: STOP SHOW, END STREAM, STOP REC and TO BLACK act on a second deliberate press within 3 s (a double click does not count); SLATE acts at once. This replaces v0.4.45 row 3's operating controls (a rundown double click that cut, a dialog before a stop). `show.getState` adds `scenes` (each scene's `name`) and `transitions` (each preset's `kind` and `durationFrames`), additive. | 5.6 (board), 16 (proposal) | `OperateDesign.swift` (`SceneClick`, `TransitionSwitches`, `ArmedStops`, `Inputs`, `SceneTile`, `SceneGrid`, `OperateLayout`); `OperateBoard.swift`, `OperateZones.swift`; `OperateDesignTests`; `OperateLiveTests` (one click with the View alone puts a scene on air; a played clip staged again with the Preview on, the View untouched); `show-get-state.test.ts`; `live-show.e2e.ts` (the real package's scene names and presets) |
| 4 | **A clip on the Preview waits on its first frame** (the direction of 2026-12-19, principle 8). `preview.set` cues a plain clip paused on its first frame, the frame a take starts it from, so the Preview shows what goes on air: before this a staged clip ran from the moment it was staged, and the Preview showed a moment the View would not. New command `preview.play { playing: boolean }` (§16.2; operator): `true` runs the Preview's clip on from the frame it waits on, `false` waits on the frame it shows; refused `E_FORBIDDEN_STATE` with nothing on the Preview. A live input or a loop on the Preview runs either way: only a plain clip's frame index reads the cue (`BusScene::clip_t0`; the engine's `PreviewCue`). The control plane reports `previewPlaying` (show.getState, system.status, the resync, which cues the engine's clip afresh and runs it only when this says so) and, per rundown item, `clip` (the item plays a clip: a `clip` element in its scene, or a video asset of its own). The board's Preview carries **PLAY** for a clip and, while it runs, **STOP**, which stages it again on its first frame. It offers no pause: a paused frame mid-clip is not where a take starts the clip, so the Preview would show what does not go on air. A take that starts a clip where its cue stands (the View's `t0`, the item's end, its audio and the control plane's clocks moved together) is the follow-up. Staged and never played, a clip's read-ahead also rests at its head, primed for the take. | 16.2, 12.8.1 | `state.rs` `PreviewCue` (unit tests); `clip_hold.rs` `a_clip_staged_on_the_preview_waits_on_its_first_frame_until_played`; `preview-cue.test.ts`; `live-show.e2e.ts` (B2 staged waits, played runs, applied by the engine; the live show's clip items); `OperateDesignTests.testThePreviewSwitchIsAClipsOnly` |
| 5 | **Devices and guests go by plain names the operator can change** (the direction of 2026-12-19, principle 7, its first step). The board's IN column named a camera by its source id ("Camera main") and a guest without a name by theirs ("Guest g2"). Cameras are now numbered in their sources' order ("Camera 1"), a guest goes by the name they gave the portal or else is numbered in the show's order ("Guest 1"), and the microphone is "Microphone". A double click on a name (or its menu) renames it in place, with no dialog; Return keeps it, Escape leaves it. An empty name, or the plain name's own words, brings the plain name back. Names are kept on this Mac by source (`camera:main`), so they hold from show to show. The top strip's camera and guest items carry the same names (principle 10). Choosing the physical or virtual device behind an element, and its properties and effects, are the next steps of principle 7. | 5.6 (board) | `OperateDesign.swift` `InputNames` (`relabel`), `Inputs.rows`; `OperateZones.swift` (the in-place rename); `OperateDesignTests.testTheOperatorNamesWinAndClearingBringsTheDefaultBack`, `testTheInputsAreTheMicTheCamerasTheGuestsAndWhatIsPlaying` |
| 6 | **The board has keys, and each key does what a click does** (the direction of 2026-12-19: sheet 1 C10, the next scene on the space bar; sheet 3 C5, every action where the hand expects it). 1 to 9, then 0, click the scene tile with that number, shown quietly in its corner. Space puts the next thing on air: with the Preview on, the Preview, with the transition in force (the switch marked SPACE in the bar, the one pressed last), as that switch would; with the View alone, the scene after the one on air, as a click on its tile. An empty Preview, or a take the control plane may not do now, does nothing and says why under the scenes. Escape stands an armed stop down. The stops have no key: they arm and fire by hand. A key held down fires once, keys with Command, Control or Option stay the menus', and while a name is being typed every key is the name's. The read-only board has none. | 5.6 (board) | `OperateDesign.swift` `BoardKey`, `KeyAction`; `OperateBoard.swift` `KeyCatcher`; `OperateDesignTests.testTheKeysAreTheTilesSpaceAndEscapeAndNothingElse`, `testANumberKeyIsAClickOnItsTile`, `testSpaceWithThePreviewOnPutsThePreviewOnAirWithTheTransitionInForce`, `testSpaceWithTheViewAlonePutsTheNextSceneOnAir` |
| 7 | **Levels are faders the hand moves** (the direction of 2026-12-19, sheet 2 A1, its first step). The microphone's IN row has a level fader under its meter; the library's Sounds tab has one for every sound (the sfx bus the soundboard plays into); SOUND OUT has the program's (master). A fader runs -60 to +12 dB (the bounds `audio.bus.set` takes): the top three quarters run -30 to +12, where levels are set, with a tick at 0 dB that holds the knob within 0.75 dB of it; the level shows beside it in plain dB. A drag moves the knob from where it is, so a click alone changes nothing on air; a double click sets 0 dB. Levels go as `audio.bus.set {bus, gainDb}`, one in flight per bus, the latest value waiting for the answer and then going, so a drag never floods the control plane and the value it ends on always lands; the knob shows the value under the hand, then the control plane's. A guest's own fader waited for a level of its own: `audio.bus.set` with a `guestId` addressed only `guestReturn`, and the engine applied that gain to the guest's bus into the program rather than to their return (found here; row 8 builds both). | 5.6 (board) | `OperateDesign.swift` `Fader`, `LevelQueue`, `InputRow.fader`; `ShellModel.setLevel`; `OperateZones.swift` `FaderView`; `ShellCommand.audioBusGain`; `OperateDesignTests.testAFaderRunsMinus60ToPlus12WithRoomWhereLevelsAreSet`, `testADragMovesFromWhereTheKnobIsAndAClickMovesNothing`, `testTheLevelReadsInPlainDecibels`, `testOneLevelInFlightPerBusAndTheLastOneAlwaysLands` |
| 8 | **Each guest has a level of their own, and so does what they hear** (sheet 2 A1, its second step; principle 7: a guest is an element with its own properties). `audio.bus.set {bus: "guest", guestId}` is that guest's own level: their voice in the program and in every other guest's return, and no one else's; the shared `guest` bus without a `guestId` is unchanged. `audio.bus.set {bus: "guestReturn", guestId}` is what that guest hears: a gain and a mute on their return, applied after the mix-minus, so it never changes the program and the guest's own voice stays out of it (§8.6). Before this row the engine applied a `guestReturn` level to the guest's bus into the program: the audience heard the guest change and the guest heard nothing change. Both levels belong to a connected guest: the engine holds them only while the guest is connected and starts both at 0 dB, open, at each connect, and the control plane does the same with its belief (`guest:<id>`, `guestReturn:<id>` under `audioBuses`), forgetting them on `guest.disconnect`; a level for a guest not connected is refused `E_NOT_FOUND`. A guest's own mute stays `guest.mute` (one truth): `muted` with `bus: "guest"` and a `guestId` is refused `E_BAD_PAYLOAD`. `guest.configureReturn` keeps refusing a `gainDb` or `muted`, and now names `audio.bus.set` as where the return's level is. On the board each connected guest's IN row has a fader (the microphone's kind) on their own level; a guest the show names but who is not connected has none. | 8.2, 8.6, 16.8, 16.9, 5.6 (board) | `audio.rs` `return_levels`, `guest_return_level_mut`, `render_guest_return_at`; `audio_control.rs` `apply` (`BusSet`); `commands/audio.ts` `audio.bus.set`; `commands/guest.ts` `forgetGuestLevels`, `guest.configureReturn`; `ShellCommand.level`; `Inputs.rows`; `prompt06.rs` `a_guests_return_level_changes_what_they_hear_and_nothing_the_audience_hears`, `a_guests_own_level_is_theirs_alone_in_the_program_and_the_other_returns`; `truthful-commands.test.ts` "audio.bus.set keeps a connected guest's own level and return level apart…", "audio.bus.set refuses a level for a guest who is not connected…", "a guest's levels are forgotten when they drop…"; `OperateDesignTests.testTheMicrophoneAndEachConnectedGuestHaveAFaderOfTheirOwn`, `testAFadersKeyIsItsLevelCommandAGuestsCarriesTheirId` |
| 9 | **The T-bar: a take the hand holds** (the operator's principle 5; sheet 1 C7: yes, vertical, right of the smaller Preview). With the Preview on, a vertical bar stands beside the transition switches. Dragging it down from the top brings the Preview's item on air as a take the hand holds: the switch in force if it is a mix or a wipe, else a mix. The View shows the incoming item as far as the hand has brought it, on every frame, whatever the clock; the item is on air from the first move, as with any take. The bar moves the take on and never back: once the incoming item shows, the board says it is on air, and a bar pulled back would show the audience the item it says is gone. Let go part way and the blend holds; take hold again and it carries on from there; the bottom completes it and the bar is back at the top for the next. `view.tbar {position}` (§16.2): its first move off the top is a take whose directive carries `handPosition`; later moves forward `view.tbar`; the control plane says where the hand is (`tbar`). A take, a cut, a recall, a load, an unload or a resync lets go of it. The render node's `Transition.hand` is the position `progress` reads. The sound arrives over the switch's length from the first move, as a timed mix's does; it does not yet follow the hand. Moves go one in flight, the latest waiting (the faders' queue), so a drag never floods the control plane. | 16.2, 5.6 (board) | `scene.rs` `Transition.hand`, `progress`; `directive.rs` `apply_take` (`handPosition`), `on_tbar`; `nbe-protocol` `TakePayload.hand_position`; `commands/view.ts` `view.tbar`; `state.ts` `tbar`; `server.ts` `sendResync`; `tests/tbar.rs` `a_take_in_the_hand_holds_where_the_hand_is_whatever_the_clock`, `the_bar_moves_the_take_on_one_way_and_the_end_completes_it`, `a_take_or_cut_replaces_the_take_in_the_hand_and_the_bar_then_moves_nothing`, `only_a_mix_or_a_wipe_is_held_and_positions_run_0_to_1`, `a_wipe_in_the_hand_shows_its_edge_where_the_hand_holds_it`; `tbar.test.ts` |
| 10 | **A scene comes on air its own way** (the operator's principle 5: pair preset > selected > global default; sheet 1 C2, C5). A rundown item may name the transition preset it comes on air by (`transitionIn`), and pair presets by the item on air (`transitionFrom`: the on-air item's id to a preset's id). When the operator presses no switch for it (the space bar; with the View alone, a click on its tile), a scene comes on air by its pair with the item on air, else by its own, else by the switch the operator picked, else by the show's first transition that is not a cut. A switch pressed by hand is the operator's choice and always does what it says. The board sends such a take by its preset (`view.take {preset}`), so a scene's own wipe keeps its edge and its own sting its clip and cut point; a preset that is a cut is sent as `view.cut`. The board says it before it happens (principle 10: same gesture, same result): a scene's tile names the way it would come in from the item on air ("WIPE 0.7 s"), and when the space bar's next scene has its own way, the transition bar shows it under the switches ("SPACE · STING · its own") and no switch wears SPACE. The T-bar keeps to the switch picked (a mix or a wipe; row 9). Preflight refuses a `transitionIn` or a pair naming a preset the package does not declare, and a pair from an item not in the rundown (`unknownTransition`). The control plane hands both fields to the board with the rundown; the engine never reads them. | 7.9, 14 (the manifest's `Item`), 16.2, 19.2 | `schemas/manifest.v0.4.json` (`Item.transitionIn`, `.transitionFrom`); `nbe-core` `manifest.rs`; `nbe-preflight` `scene_transitions`; `package.ts`, `state.ts` (`PackageItem`, `showStateView`'s rundown items); `ShellCommand.takePreset`; `TransitionChoice.preset`, `TransitionSwitches.pair`, `.spaceGoes`, `SceneClick.of(pair:)`, `KeyAction.of`, `SceneTile.comesIn`; `tests/scene_transitions.rs` (3), `scene-transitions.test.ts` (1), `OperateDesignTests` (3) |
| 11 | **Talkback: the operator talks to a guest, off the air** (sheet 2 B6: "both — hold-to-talk and toggle", a key per guest and one for all guests; principle 11: mix-minus/IFB is where this show is ahead). Each connected guest's row in the IN column has a TALK key, and the microphone's row TALK ALL while any guest is connected. Held, a key talks while the hand is on it; tapped (shorter than 0.35 s), it keeps talking, and a tap on a lit key stops; pressing another guest's key moves the talk to them. While it talks, the mic leaves the program and every return but the talked-to guests', which hear it at full level even with the mic muted on air (§8.6.4); the key is lit amber, the microphone's row says "talking to Ana, off the air", and the top strip's host mic reads TALK in amber. The talk ends when the guest leaves, on a resync (the engine ends it, so a control plane that restarted cannot leave the mic off the air), and when the connection that began it closes (the control plane sends the end through the one command path, after that connection's queued commands): a board that goes away cannot leave the mic off the air. A board sends talkback one command at a time, the latest waiting for the answer, so a quick hold's end is never dropped. `audio.talkback` is an on-air command for the audit sink (review4 step 5's "guest" family): ending a talk never waits on the audit disk. | 8.6.4, 16.8, 13.4.1 | `audio.rs` (`TalkTarget`, `set_talkback`, the mic's program and return gains), `audio_control.rs` (`AudioCommand::Talkback`), `directive.rs` (route; `on_resync` ends it); `commands/audio.ts`, `commands/guest.ts`, `state.ts` (`talkback`), `server.ts` (the release on close), `dispatch.ts` (`HandlerCtx.connectionId`), `audit.ts` (`ON_AIR_COMMANDS`); `ShellCommand.audioTalkback`, `StatusSnapshot.Talkback`, `TalkKey`, `TalkQueue`, `ShellModel.setTalk`, `TalkKeyView`, `BannerTiles` (`.hostMic`); `prompt06.rs` (5), `talkback.test.ts` (6), `OperateDesignTests` (6) |
| 12 | **The soundboard is a window of its own** (sheet 2 A10: "soundboard: modal window"; principle 10 keeps it the one window over the board while live). The Sounds tab's SOUNDBOARD, and Shift-Command-S, open it (or bring it forward). It floats above the board, so the program stays in sight while the hand is on the pads, and it takes none of the board's keys: 1 to 0, Space and Esc act on the board's window alone. It has a pad for every sound in the show, in the show's order, with STOP ALL SOUNDS and the sounds' level. A click on a pad plays it, again over itself if it is playing, as the Sounds tab's pad does (principle 10: same gesture, same result). A pad playing is red and says how long its newest start has left, counted as the IN row counts it (one sound reads one time wherever it shows), and how many starts are playing; it carries a STOP of its own, apart from the pad, that stops them all, as the IN row's STOP does. No new command: `soundboard.play`, `soundboard.stop {assetId}`, `soundboard.stopAll`, `audio.bus.set {bus: sfx}`. | — | `SoundPad` (`OperateDesign.swift`); `Soundboard.swift` (`SoundboardWindow`, `SoundPadView`, `OpenSoundboardButton`); `OperatorShellApp.swift` (the window's scene; `--snapshot-soundboard`); `OperateZones.swift` (the Sounds tab's SOUNDBOARD); `OperateDesignTests` (4) |
| 13 | **Kept graphics: a lower third in one press** (sheet 3 B9, quick recall: "fast is what we want, method unknown; coder to propose against the interaction budget"; AC-16 step 6). The proposal: a plain list, not numbered pages to remember. In the Graphics tab, KEEP keeps the words typed for the template chosen; each kept graphic is a button above the templates, its words on it ("Ana Ruiz — Reporter, Lisbon", the template's word small at its side). One press puts it up (`graphic.show` with its words, `breaking.show` for a breaking banner), in place of whatever its template had up; a press on the one up takes it down; right-click removes one. The one up is red. The control plane reports the template on air, not its words, so the board records the words of every accepted `graphic.show` and `breaking.show`, whichever control sent it (SHOW with the same words lights the same kept graphic), and claims nothing put up from elsewhere. Kept graphics are saved per show package on this Mac and come back with the show. From the Graphics tab, a lower third that took a template, its fields typed and SHOW is one press. No new command. | — | `GraphicPage`, `GraphicPages` (`OperateControls.swift`); `ShellModel` (`graphicPages`, `keepPage`, `removePage`, `shownPages`, `recordShown`; loaded when the package changes); `OperateZones.swift` (`KeptGraphics`, KEEP); `FixtureState.kept`; `GraphicPagesTests` (7), `ShellModelTests` (1: accepted recorded, refused not) |
| 14 | **Stream delay with DUMP: the audience behind by the seconds the operator chose, and what must not air never does** (sheet 4 A8: "delay + dump: seconds up to the user, coder picks a reasonable maximum, not always on"; row: "drop buffer, stay live", "beat OBS, news-grade safety"; principle 11). Before going live, the STREAM panel's Delay picks Off, 5, 10, 30 or 60 s; Off is the default and the choice is kept on this Mac. `stream.start` carries it (`delaySeconds`, a whole number, 0 to 60: a minute holds about 45 MB at the stream's bitrates and is far past a news delay's seven to ten seconds); it cannot change while the stream is live. Every payload the stream thread hands the RTMP publisher (pictures, sound, both sequence headers) waits in a delay line until the delay has passed since it was made, then goes in the order made; the recording never passes through it. While live and behind, the panel's line reads "audience 7 s behind" and DUMP LAST 7 s stands apart from END STREAM, one press (FALLBACK's precedent, v0.4.39: speed is the point). `stream.dump` drops what the line holds: every held picture is dropped, every held sound packet is replaced in place by one silent AAC frame carrying its own timestamp (the audio timeline has no hole), sequence headers stay, and the encoder is asked for a keyframe, so the next picture is the one made at the dump and the audience's decoder never meets a frame whose reference was dropped (pictures made between the dump and that keyframe are dropped too). The audience sees the picture before the dumped span, still, in silence, for that span; then the show goes on, still behind by the delay, so DUMP is ready again at once. Refused with no live stream, and with a stream running with no delay (nothing is held). An on-air command for the audit sink, of review4 step 5's "stream" family. The tick carries `streamDelayMs` and `streamDumps` while a stream runs delayed; the status, `streamDelaySeconds` (0 when live or no stream). **Known limits:** ~~END STREAM cuts what the audience has not yet seen (the board says so: wait the delay after the goodbye); draining the line before the stream closes is the next step.~~ *(§2c: row 15 sends the audience the end.)* How a platform treats a long still picture after a dump (YouTube's and Twitch's ingest) is untested: the test double and the local MediaMTX accept it. | 9.4, 10.1, 10.1.2, 13.4.1, 16.14 | `record/delay.rs` (`DelayLine`, `MAX_DELAY`), `record/stream.rs` (`StreamParams::delay_ms`, `StreamControl::Dump`, `StreamThread::flush`, `dump`, `silent_aac_tag`, the stats), `nbe-decode` `encode.rs` (`EncodeSession::request_keyframe`), `directive.rs` (`delaySeconds`, `on_stream_dump`), `telemetry.rs`, `nbe-protocol` (`stream_delay_ms`, `stream_dumps`, the command list), `nbe-preflight`, `automation_effects.json`; `commands/output.ts`, `state.ts` (`streamDelaySeconds`), `protocol.ts`, `dispatch.ts`, `audit.ts`; `ShellCommand.streamStart(delaySeconds:)`, `.streamDump`, `StatusSnapshot.streamDelaySeconds`, `StreamDelay`, `DelayChoice`, the STREAM panel; `delay.rs` (7), `zerocopy_g1.rs` (1: a requested keyframe is the next frame and only that one), `prompt10_rtmp.rs` (1, on the production loop against the RTMP test double: nothing of the show before its delay, no held picture after DUMP, the held sound as silence with no hole, the first picture a keyframe made at the dump, the connection up, the tick's counters), `disk-full.test.ts` (1, and the family pin), `OperateDesignTests` (4); falsified three ways (`.git/nbe-staged/delay-mutants.log`) |
| 15 | **END STREAM on a stream running behind sends the audience the end first** (row 14's known limit, removed). END STREAM is acknowledged at once and the stream leaves the loop at once (the control plane's belief and the engine's state are idle together), but a stream started with a delay is not cut: the frames already queued to its encoder are encoded, the sound its tap holds is drained, and every held payload goes out when it comes due, over the same connection; the transport closes once the delay line is empty. So the audience sees everything made before the press, the goodbye included. The drain runs on its own task, never on the directive path (directives apply one at a time, and a drain is up to a minute), bounded by the delay plus the stream thread's backstop. While it runs, the tick carries `streamDrainLeftMs` (ms until it closes; the control plane forwards it to the operator's tick), the STREAM panel reads "audience seeing the end · 5 s" and START STREAM waits; a `stream.start` meanwhile is refused by name ("the last stream is still sending its audience the end (N s left)"): one stream to the destination at a time (§9.1). A stream with no delay stops as before. `show.stop` still stops a delayed stream at once: STOP SHOW is everything off now; END STREAM first lets the audience see the end. A restart that replaces a stream shown FAILED (v0.4.40 row 5) cuts, since it was not reaching its audience. **2026-12-21: the end now always goes out.** Main 2235042 went red on this row's test (13 of the 75 pictures made reached the audience, one of them after the press). The thread waiting for a frame at the press hears the frames' channel close a moment before the word `Drain`, and left on that alone, sending nothing it held; it now waits for the word. Four more ways to lose part of the end are closed with it: the encoder's last pictures (it hands one back about four frames late) are flushed out and held as of the press; held payloads that come due together after the Mac stalls wait up to 5 s for room in the publisher's queue instead of being shed; the connection closes once the publisher has written its queue, not once it was given the last payload; a drain past its bound that is still sending goes on while each further backstop sees something go out. **2026-12-22:** the pictures and the sound still waiting in the thread's queues at the press were held as of when the thread came to them; after a stall they came due a delay after it, behind a silence longer than the backstop, which read as a hung thread, and the last two pictures were lost (#396's first CI run: 73 of 75). The press carries its time to the thread, and all it drains is held as of then. | 9.1, 10.1, 16.14 | `record/stream.rs` (`StreamControl::Drain`, `drain_out`, `StreamSession::drain_and_close`, `delay`, `close_with`; `stop_thread` takes what to send and its bound, holding the control channel open while it waits), `directive.rs` (`on_stream_stop`'s `drain`, the task, the start's refusal), `state.rs` (`stream_drain_until`), `telemetry.rs`, `nbe-protocol` (`stream_drain_left_ms`); `telemetry.ts` (`streamDrainLeftMs`), `protocol.ts`; `Telemetry.streamDrainLeftMs`, `StreamDelay.finishing`, the STREAM panel; `prompt10_rtmp.rs` (1, on the production loop against the RTMP test double: the stop acknowledged inside 300 ms and idle at once, the tick's time left, a start refused by name, the held pictures and the whole sound sent after the press up to it, over the one connection, then a start taken), `OperateDesignTests` (+4 assertions); falsified four ways (`.git/nbe-staged/drain-mutants.log`); 2026-12-21: `prompt10_rtmp.rs` (now 3 `end_stream` tests: every picture encoded arrives, also after a stall and with a slow receiver), `stream.rs` (`the_frames_end_alone_does_not_end_the_thread`), 30 repeats of the three together, falsified five ways (`.git/nbe-staged/tail-final.log`) |
| 16 | **Quitting the board turns the session off** (the operator's word of 2026-12-21: "make it turn off when the app closes"; the engine, and with it the camera and the microphone, had run on after the board closed). `scripts/nbe up` hands the board it opens `NBE_DOWN_ON_QUIT` (the script's own path) and `NBE_DOWN_ON_QUIT_LOG`; the board's quit runs `scripts/nbe down` detached, so it outlives the board, its output to that log. `down` stops a running show first, as STOP SHOW does, then every component, then deletes the tokens. Off the air the first Command-Q quits. On the air (the stream live, starting, reconnecting or held, or the recording running or starting, as the board last heard), Command-Q arms for 3 s and the board says "On the air: press ⌘Q again to stop the show and turn everything off"; a second Command-Q in time quits. No dialog: an armed press, as every stop (principle 10). Closing the window on the air leaves the app and the show running (the Dock icon brings the window back); off the air it quits. A board that crashes turns nothing off (the board is a window, not the show), and a board opened any other way (`--fixture`, a snapshot, `swift run`) has nothing to turn off. | launcher | `scripts/nbe` (the board's environment); `QuitGuard`, `DownOnQuit` (`OperateDesign.swift`), `QuitDelegate`, `QuitBanner`; `docs/run-your-show.md` ("When you are done"); `launcher.test.ts` (+1: a stand-in board that quits as the board does takes its session down, the engine, the control plane, MediaMTX and the tokens; and the board is handed this session's script and log), `QuitTests` (+4: what is on the air, the armed quit, a board not opened by `nbe up`, `down` run detached with its output logged); falsified three ways (`.git/nbe-staged/quit-mutants.log`) |
| 17 | **The library's level in each scene** (sheet 1 A9: "the library itself is an element in the scene by default, controllable that way, with per-scene overrides (e.g. library audio louder in one scene, softer in another, transitioning accordingly)"; the audio half; the visual half, per-scene element state on the Move transition, is its own row). The library (the `sfx` bus: the soundboard's voices and the sounds the show's items play) has every scene's level, the operator's fader, and each item may set its own (`audio.sceneLevel.set`, §16.8; `system.status` `libraryLevels`). A take moves the library to the incoming item's level, its own or every scene's, fading over the take's transition (a cut: a 10 ms ramp; a mix: the mix's length, at most 10 s; `Ramp::fade`, apart from the click-free ramps' 50 ms ceiling). A change to the item on the View is heard now; any other item's is carried by its take. The board's library fader always moves what is heard: its label is a key, **EVERY SCENE**, or **THIS SCENE** latched (dark on white) when the scene on the air has its own level. Pressed on EVERY SCENE, the scene keeps the level heard as its own, so nothing jumps; pressed on THIS SCENE, it goes back to every scene's. The soundboard window's fader is the same fader. The levels live with the loaded show: every load (engine and control plane) clears them. A fader moved while a source swap fades its bus out no longer strands the swap: the move lands on the swap's own level (it had turned the fade back up, and the new source never came in). Not built: the T-bar's hand does not move the library's level (it fades over the mix's length, as an item's own audio does). | engine, control plane, board | `audio.rs` (`Ramp::fade`, `MAX_FADE_MS`, the bus's scene level, `set_bus_level`/`set_bus_operator_db`/`set_bus_scene_db`), `audio_control.rs` (`LibraryLevelNow`, `TakeItem.library_db`), `directive.rs` (`on_scene_level`, the load's clear), `state.rs` (`library_levels`); `protocol.ts`, `commands/audio.ts`, `state.ts` (`libraryLevels`, journalled, restored filtered to the package's items); `LibraryLevel`, `LatestQueue` (`OperateDesign.swift`), `SceneScopeKey`, `LatchKeyStyle`, `FaderView.sceneItem`; `library_level.rs` (+4), `belief.test.ts` (+1), `LibraryLevelTests` (+6), the shared payload fixture; falsified eight ways (`.git/nbe-staged/scene-mutants.log`) |
| 18 | **The Move: what is in both scenes moves; the rest fades** (sheet 1 A9, the visual half: "same override logic applies to visual elements and the Move transition — per-scene element state, interpolated on transition"; §7.9's state diff; AC-23). A `move` take aired as a cut (v0.4.40 row 2) and preflight warned. The engine now draws it. Elements pair by id first (§7.9: "two element-state maps keyed by element ID"), when the two draw the same source or are both fills; what is left pairs by source, in order, so a camera moves whatever its element is called in each scene. A pair's rect and opacity, and a fill's colour, go from the outgoing scene's to the incoming's on the preset's easing (`linear`, `easeIn`, `easeOut`, or `easeInOut`, the default), at the incoming scene's z. An element in the incoming scene only fades in over the first half of the time; one in the outgoing scene only fades out over the second half, under the incoming one at the same z, so two backgrounds never dip to black between them. Each element reads its own item's clock (§12.1): one only in the outgoing scene the outgoing item's, every other the incoming item's, so nothing jumps when the move completes. A move is timed as a mix is: its sound crossfades over its length, the T-bar's hand holds it, and a 0-frame move is a cut. A take landing mid-move snaps the move done and starts from its incoming scene, whole; a move landing mid-mix snaps the mix the same way (the frozen underlay is a whole item at one alpha, and a move's picture is per element). The schema's `cubicBezier` and `spring` name no parameters: a move preset declaring one is a preflight warning (`moveEasing`) and is drawn `easeInOut`. The board offers a MOVE switch when the show has a move preset; the live show has one (20 frames: from Host camera to Host and guest, the camera flies into its box and the guest fades in beside it). | §7.9, AC-23, §16.2 `view.take` and `view.tbar`, §19 | `scene.rs` (`move_between`, `MoveEasing`, `SceneIndex::resolve_identified`), `render.rs` `transition_scenes_for`, `directive.rs` (parse, no underlay), nbe-protocol `TakePayload.easing`, `nbe-core` `unbuilt.rs` (`moveEasing`; `move` leaves the unbuilt kinds), control plane `commands/view.ts` (`resolveTransition`, `TIMED`), `protocol.ts`, board `TransitionSwitches.offered`, `TBar.command`, `scripts/make-live-show.py`. Tests: `move_tests` in `scene.rs` (7), `tests/move_transition.rs` (6, the real take and draw), `truthful-commands.test.ts`, preflight `unbuilt.rs` (+1), `take_payloads.json` (+2), Swift `OperateDesignTests` |
| 19 | **The guest portal: one link, one page, the camera and the show's sound** (the operator's goal of 2026-12-19, "a guest portal like OBS.Ninja"; the research of 2026-12-21, docs/research: "guest gets posture per link — trusted direct-first with relay fallback, everyone else relay-only so this Mac's address stays hidden"). The guest was sent to the media server's own publish page and typed the link as a password; nothing played them the show. Now the board's invite is one URL, the control plane's guest portal with the link in its fragment (`/guest#g=<guestId>&t=<link>`, which no server is sent; the page keeps it in the tab and strips it from the address bar). The page shows the guest their picture and their level, offers their cameras and microphones, and on **JOIN** publishes them (WHIP) and plays their return, the show without them (WHEP, `<guestId>-return`); **MUTE MY MIC** and **LEAVE**. A refused link is final: the page says "This link has expired, been used up or been withdrawn. Ask the operator for a new one." and never retries it, since each admitted publish spends a use; a lost connection reconnects, backing off. The portal is its own listener (`NBE_GUEST_LISTEN`; `scripts/nbe up`: `127.0.0.1:8464`, `NBE_GUEST_PORT`) serving its page and its routes only, so a tunnel in front of it reaches nothing else of the control plane; its page allows only its own origin (content security policy, no referrer, no third-party asset). Every offer goes through it to the media server with the guest's link and the guest's address (`X-Forwarded-For`; the media server trusts this machine alone as a proxy, `webrtcTrustedProxies`), so the link binds to the guest's own address, not this machine's; behind a tunnel (`NBE_GUEST_TRUST_PROXY=1`) the guest's address is the last entry, the one the tunnel appended. **Posture per link** (`guest.link` `posture`, §16.9): `relay` (the default, and a click on the board's link key) or `direct` (the key's menu: a trusted guest). A relay link's answers carry no ICE candidate of this Mac's but a relay's and loopback's, and its ICE servers are TURN only; a direct link's are passed whole and add STUN (`NBE_STUN_URIS`). TURN for both, when configured, from `NBE_TURN_SECRET` and `NBE_TURN_URIS` by §9.6.2's convention, good until the link's end (at most a day). **The return** (§9.6.1): the link that admitted the guest's publish also admits their read of `<guestId>-return`, from that address only, spending no use; refused before they have published. **Fail closed** (the security review of the PR): a WebRTC read that carries a link is decided by the link alone, from loopback too (no read of this machine's carries one), and the portal refuses a request bearing a proxy's headers (`X-Forwarded-For`, `Forwarded`, `X-Real-IP`, `CF-Connecting-IP`) when it is not told to trust a proxy, 403, before the media server is asked: behind such a proxy every guest would be this machine. The portal's refusals are audited up to the per-address bound (v0.4.45 row 8), never with a link in them (`event: "guest.portal"`). Not built: the media server's own TURN client and the ephemeral port per show (a guest beyond this network needs a relay both ends reach: the operator's TURN server and tunnel, the research's step 5); TURN over TCP 443 in the page. | control plane, board, launcher | `guest-portal.ts` (`handleGuestPortal`, `relayOnlyAnswer`, `guestAddress`, `iceServersFor`, `guestPortalConfig`), `guest-portal/` (the page), `guest-links.ts` (`posture`, `inspect`, `postureOf`, `admitReturn`, `returnPath`, the return in `mediaAuthDecision`), `server.ts` (`guestListen`), `protocol.ts` (`guest.link` `posture`); `GuestJoin.origin`/`inviteURL`, `GuestInvite`, the link key's menu (`OperateZones.swift`), `ShellCommand.guestLink(trusted:)`; `scripts/nbe` (`NBE_GUEST_PORT`, `NBE_GUEST_LISTEN`), `scripts/mediamtx-first-show.yml` (`webrtcTrustedProxies`); `guest-portal.test.ts` (+12, the page checked in a browser: the link stripped from the address bar, MUTE and LEAVE hidden until JOIN, a dead link's words), `guest-portal.e2e.ts` (+3, real MediaMTX; CI step), `launcher.test.ts`, `OperateControlsTests`, the shared payload fixture |
| 20 | **The slide, the swipe and the dip** (sheet 1 C3: "cut, mix/fade, wipe, slide/swipe, fade-to-colour, luma wipe, sting, track-matte sting; adopt full set over time"; principle 11, match OBS: its Slide and Swipe). Three kinds join the schema and the engine draws them. A **slide** brings the incoming scene in from the edge behind the take's `direction` and pushes the outgoing scene out ahead of it, the two joined at the edge, both whole: `right` brings the incoming scene in from the left, as a rightward wipe's edge travels. A **swipe** brings the incoming scene in the same way over the outgoing scene, which stays where it is. Both travel on the preset's easing (the move's four; `easeInOut` by default), and the downstream overlays stay put above them. A **dip** takes the outgoing scene to a colour (`color`, `#rrggbb`, the payload's over the preset's, black by default) over the first half of its length and brings the incoming scene up from it over the second, so its middle frame is the colour alone. Each is timed as a mix is: its sound follows over its length (the clip bus goes through silence and comes up over it, which a dip's picture matches), the T-bar's hand holds it, and a 0-frame one is a cut. A take landing on one snaps it done and starts from its incoming scene, whole, as a take landing on a move does; one landing mid-mix snaps the mix. A slide or a swipe preset declaring `cubicBezier` or `spring` warns as a move's does (`moveEasing`). The board offers SLIDE, SWIPE and DIP switches when the show has such presets; the live show gains a slide (20 frames) and a dip (30 frames, through black). A switch sends its kind and length, so its slide travels right and its dip goes through black; a scene's own or a pair's preset (row 10) carries the preset's direction, easing and colour. The luma wipe and the track-matte sting are not built: each needs a matte image the composite does not sample yet. | §7.9, §16.2 `view.take` and `view.tbar`, §19 | schema `TransitionPreset` (`kind` gains `slide`, `swipe`, `dip`; `color`), `nbe-core` `manifest.rs`, `unbuilt.rs` (`moveEasing` reads a slide's and a swipe's easing), `scene.rs` (`slide_offsets`, `shifted`, `dip_alphas`, `solid_scene`, `TransitionKind::freezes_when_interrupted`), `render.rs` `scene_for`, `directive.rs` (parse, colour, the hand, no underlay), nbe-protocol `TakePayload.color`, control plane `commands/view.ts` (`resolveTransition`: `DIRECTED`, `EASED`, the dip's colour; the T-bar's colour), `protocol.ts` (`DipColorSchema`), `package.ts`, board `TransitionSwitches.offered`, `.held`, `TBar.command`, `scripts/make-live-show.py`. Tests: `scene.rs` (+3), `tests/c3_slide_dip.rs` (8, the real take and draw: the slide's and the swipe's columns at a quarter, each direction, the default easing, the dip's levels and its colour, the hand, the sound, a take landing on each), `truthful-commands.test.ts` (+1), preflight `unbuilt.rs`, `take_payloads.json` (+4), `command_payloads.json` (+4), `mirror.rs`, `live-show.e2e.ts`, Swift `OperateDesignTests` |
| 21 | **The timing lane: the show counts back from its length** (sheet 4 C3 and sheet 3 A6: an always-visible timing lane, no scroll; front time, back time, over and under, a segment countdown that counts up when over, a hard-out warning). The board's top strip carried the master clock's timecode alone. The timing lane takes its place: **ON AIR** (the master clock since the start, m:ss); **TO GO** (what the scene on air has left of its plan, and every planned scene after it in the rundown that can still play: a played clip and a missing one do not; scenes with no plan are counted, "TO GO (2 UNTIMED)", never guessed); **RUNS** (the show against its length if what is to come keeps to its plan: "1:20 LONG", "0:45 SHORT", or "ON TIME" within a second); and **OFF AIR IN** (the time to the length, amber in its last minute, then "PAST THE END +0:30" counting up; while the show is not running, the length itself). The View's clock counts a live item down to its planned length, then up past it ("+0:12 over"). **The plan:** the manifest's rundown may give the show's length (`Sequence.lengthFrames`) and a live item its planned length (`Item.plannedFrames`; a clip's plan is its `durationFrames`), in house frames; neither ends anything. **Set as the show runs:** a click on the end cell offers lengths beside it (15 to 120 minutes, a minute longer or shorter, the show's own), a popover, never a dialog: `show.length.set { lengthFrames \| null }` (§16.1), operator and producer, kept by the control plane for the loaded show (journaled, so a restarted control plane that adopts the show keeps it; a load starts from the manifest's) and never sent to the engine. On a narrow board the lane keeps its time on air and its end first. | 6 (`Sequence`, `Item`), 16.0, 16.1 | `schemas/manifest.v0.4.json`, `manifest.rs` (`length_frames`, `planned_frames`); `package.ts`, `state.ts` (`showLength`, the rundown's `lengthFrames`, the items' `plannedFrames`, the journal and its adoption), `commands/show.ts`, `protocol.ts`, `dispatch.ts`, `persistence.ts`; `ShowStateItem.planned_frames` (the mirror), preflight's registry; `TimingLane`, `BoardTime.onAir` (`plannedFrames`), `TimingLaneView` (`OperateBoard.swift`), `ShellCommand.showLength`; `timing-lane.test.ts` (new, 3), `adoption.test.ts` +1, `BoardDesignTests` (the lane, the View clock), the shared payload fixture, the effects table |
| 22 | **An element changed in one scene** (sheet 1 principle 9: "an element per scene with per-scene overrides"; the ground for sheet 1 A17, the inspector beside the stack). `element.toggle` and `element.set` changed every element with the id, in every scene and overlay (v0.4.44 row 5), and refused a `scope`: §5.7.1's item scoping was never built. An element is declared in a scene, so a `scope` now names a **scene**: the change is that scene's own, and every other scene keeps its picture. A scene's own change lays over the change to every element with the id, which lays over the declaration, field by field. A change to every element with the id is the last word on what it changes: each scene's own change to the same fields gives way, and one left changing nothing is dropped. So the same gesture always gives the same result. A scoped toggle with no `visible` flips what that scene shows now. A scope must be a scene that declares the element; an item's id is not a scene. Otherwise the command is `E_NOT_FOUND` and changes nothing. The box check is the scene's own element: a graphic's box stays fixed in a scene too. The control plane sends the engine the scope with the change. `elementPatches` keeps a scene's own change under the key `<scene>/<element>`. No id can hold a `/`, so this key never meets an element id. Through that one map, the resync, the journal, adoption and a refused directive's undo carry a scene's own change as they carry the rest. On a resync or an adoption, a key naming a scene that does not declare the element is skipped. An overlay's elements take only the change to every element with the id. **Not in this row:** the board's inspector (sheet 1 A17) is the next row's; §5.7.1's `element:<item>.<element>` reference, for automation targets, is unchanged | 5.9.4 (the `elementPatches` paragraph), 16.5 (the `element.toggle` and `element.set` rows) | `scene.rs` (`scene_patch_key`, `patch_of`; `shown`, `layer_for` and `drawn_elements` read a scene's own; `patch_element` takes a scene, and with none clears each scene's own field by field; `replace_element_patches` checks a scene's own against its scene); `directive.rs` (`on_element`: the scope read, checked against its scene, and the box check on the scene's element); `tests/element_route.rs` (e3: a scope that names an item, an overlay's element in a scene, or a number is refused, and a graphic's box in a scene; e8, new: a scene's own hide leaves another scene's picture, a change to every element with the id gives way field by field and then whole, a scene's own opacity, a scene's own box in pixels, and a resync that carries a scene's own change and skips one no scene declares); `state.ts` (`scenePatchKey`, `elementVisible` and `patchElement` by scene, `sceneDeclares`, adoption); `commands/element.ts` (`sceneScope`); `protocol.ts` (`scope` on `element.set`, an id on both); `element-route.test.ts` (the scope refusals; six tests, new: the scene's own change and the scope sent, a scoped toggle flipping what the scene shows, the last word, a refused change giving each scene's own change back, the resync, journal and adoption, and a scoped box checked against the scene's own element); the shared payload fixture (a scoped case and an empty scope on each) |
| 23 | **The inspector beside the stack** (sheet 1 A17: "inline, non-modal element editing; no Properties dialog … beside the stack, never over it"). The board's library panel has a Scene side: the elements of the scene in the Preview, or of the scene on the air, top first, each with its eye. The one pressed opens in place, under its own row: how solid it is, seven places for a picture (full, the two halves, the four corners), and AS PLANNED, which puts it back the way the show has it. THIS SCENE, the default, changes it in that scene alone (row 22's `scope`); EVERY SCENE changes every element with the id. The two scenes are keys in the monitors' own colours, so a hand about to change what viewers see now sees red; a scene on both monitors is only ever offered as ON AIR. Each place keeps the frame's shape, because a picture is drawn stretched to its box; the halves sit high, clear of a lower third. The eye sends the value asked for, never a toggle, so a press that arrives twice does the same thing. A drag sends the latest value, one at a time, as a fader does. Nothing scrolls: a scene with more elements than fit turns pages. `show.getState`'s `scenes` carry each scene's `elements` as they air in it: `{ id, kind, source, visible, opacity, box, boxFixed, declared, changedHere, changedEverywhere }`, the values laid as row 22 lays them, the declaration beside them, and which fields each change holds. A board reads them again on any `stateChange` naming `elementPatches`, so it follows the deck. **Not in this row:** dragging a picture's box on the Preview itself, and adding an element to a scene | 16.1 (`show.getState`) | `state.ts` (`sceneElementsView`, `boxOf`); `scene-elements.test.ts` (4, new); `ElementInspector.swift`, `ScenePane.swift` (new); `ShellModel.swift` (`setElement`, `showChanged`); `ElementInspectorTests.swift` (15, new); `OperateLiveTests.swift` (the two-shot's guest moved, dimmed, hidden and put back through a real engine) |
| 24 | **Nothing on the board moves by itself, and it fits its smallest window** (principles 6 and 10; the goal's "every control where my hand expects it"). Each alert was a bar under the top strip that pushed every control down by 44 pt or more, with no limit on how many: SLATE went out from under a hand already on its way to it. What the board has to say now has one place, the foot of the OUT column, most urgent first: a stop armed on the deck, the slate, what is broken, the last press that was refused (without its machine words; a click clears it), then warnings. As many as fit are shown, and the rest are counted; the light at the window's edge says "something is broken" as before, and no longer covers the top strip. STREAM keeps one row for the delay whether it is off, live or behind, so STOP REC stays put when the stream starts. **The smallest window:** with the live show's six switches (since row 20) the transition bar ran past the Preview at 1280×800 and under, and the scenes' tiles lay over SLATE. The bar is now never taller than the Preview: where one column does not fit, it is wider, in two columns, with TO BLACK and SLATE side by side. At 1024×680 the IN column no longer runs off the window: a guest's name is always read, and its keys go under it where both do not fit | — | `OperateDesign.swift` (`BarPlan`, `OperateLayout.compute`, `fits`); `Notices.swift` (new); `OperateBoard.swift`, `OperateZones.swift` (`NoticeList`, the input rows), `BoardWindow.swift` (`EdgeRingsView`); `OperateDesignTests.swift` (every window size with every number of switches; one, new); `NoticesTests.swift` (4, new) |
| 25 | **The board is one sheet of black glass** (the operator's picture and words of 2026-12-21: "each button is a piece of glass, painted black behind it, the icon etched into the middle", its light coming "through a hole behind the bottom of the button"; then "the whole app together should look like one unified piece of glass, divided only by those gaps, not by edges"). Every window is one flat tone, cut into pieces by gaps two pixels wide, and the only light is a line at a piece's foot that glows up through it and spills into the gap round it. **A line of light always says something**, and one colour means one thing: red on air or recording, green next or present, blue going out to the audience, amber look or press again, cyan quietly in place, white chosen; a fault carries a mark as well as red. An input's line is its sound, split where a level starts to matter (−18, −6 and −1 dBFS); a camera's is its tally; the timing lane's is the whole rundown, a segment for each scene as long as its plan, red as far as the scene on air has run; the recording's is the room left, an hour a segment; the stream's runs outward while it goes out; an armed key's runs out with the time left to press again. **The top bar** is twelve pieces with no words on them: the name, ten marks and the globe. The microphone mutes, the guests mute or open together, the sound changes between its level and its spectrum, record and stream start and arm to stop (sharing their arming with the OUT column), the shield is the Preview's switch, and the rest hold open what they know; a hand over any of them reads its state and what a press does. The engine's line is its last two minutes, ten seconds a segment, dark while every frame was on time. The globe is this board's line to the show, and speaks only when something is wrong. The three columns stay as they were, now edge to edge: what the margins took is the View's (480 pt or more at 1024×680). **The board is redrawn for news alone:** the control plane ticks it ten times a second, most ticks repeating the one before, and its own clock moved four times a second to age the contact it had; each redrew every view. Now a tick that says nothing new, and a clock with nothing to count, redraw nothing, and an arming key counts only while it is armed (a live show, debug build: 81 % of a core before, 28 % now) | — | `Lamps.swift` (new: `Lamp`, `LampLine`, `SoundScale`, `SoundSpectrum`, `FrameLog`, `RecordRoom`, `RundownLine`, `TopBar`); `Glass.swift` (new: how light falls, painted and never blurred, since the board shares its GPU with the engine), `TopBarView.swift` (new); `BoardDesign.swift` (`BoardPalette`), `OperateDesign.swift` (`OperateLayout`, `BarPlan`, `ArmedStops.ticks`), `ShellModel.swift` (`now`, `contact`, `heard`, `frames`); every view of the operate board, the read-only board, the shell, the soundboard and the layouts window; `LampsTests.swift` (17, new), `OperateDesignTests.swift` (2, new), `ShellModelTests.swift` (3, new) |
| 26 | **The lines of light follow the sound** (row 25's lines, "a flat spectrograph, split into segments"). A level reached the board once a second, the loudest of the second behind it, so a line stepped after the voice it stood for and the spectrum stood still between. The render node now sends `audioLevels` ten times a second: every bus's peak since the last one, to a tenth of a dB, and while the analyzer is on the spectrum of the newest 171 ms. The audio thread hands each block's peaks over and never waits for the channel; what it cannot hand over goes with the next block. The control plane hands them on as `levels` to the clients that asked and keeps none of them: no state, no version, no audit row. On the board a line rises at once and falls 26 dB a second, as a meter does, and only the lines are redrawn. The tick is unchanged and its number stays the peak in words; where nothing faster is heard for a second (an older engine, a quiet one) the lines stand on it. A playing sound's line is how much of it has played | §5.4.1, §5.9.3, §16 (`system.telemetry.subscribe`) | `lib.rs` (`EngineFrame::AudioLevels`), `audio_driver.rs` (`hand_levels`), `channel.rs` (`levels_frame`), `telemetry.rs` (`master_spectrum_for_levels`); `protocol.ts`, `system.ts`, `server.ts`; `LiveLevels.swift` (new), `Lamps.swift` (`sound`, `spectrum`), `Glass.swift` (`Live`), `ReconnectingSession.swift`; `audio_levels.rs` (4, new), `channel.rs` (1, new), `mirror.rs` (1, new), `audio-levels.test.ts` (1, new), `LiveLevelsTests.swift` (7, new), `ReconnectTests.swift` (1, new) |
| 27 | **One window** (the operator's word of 2026-12-21: "once everything is ported to the new design, scrap the old designs. I want to work from one unified UI only. Keep it simple."). The shell opens one board, and the soundboard over it. The older windows are gone with everything only they used: the read-only board (`--board`, `scripts/nbe up --read-only-board`), the first operator window, the panel grid and its layouts, sizes, presets and health panel; `--operate` is gone too, being the only way. A session with the `monitor` role opens the same board and may press nothing on it (§16.0). What only the old window could do is on the board. **SOUND OUT** holds the program's sound: **Even out** (the master compressor: off, gentle, medium, strong, and the show's own where it has one) and **Auto level**; off keeps the setting, and the same choice again brings it back as the show set it. **OPEN SHOW** is what the View and SHOW offer while no show is loaded, and File > Open Show… (Command-O) opens another in its place, never while one runs. The gear's numbers name the graphics chip and the engine's share of the processor. **START STREAM** and **START REC** wait, dark, until the show runs, where they were refused: a key that can only fail is not offered. With no show the board says NO SHOW, and nothing on it is green but the next thing to do | §16.0, §16.1, §16.14 | `OperatorShellApp.swift`, `BoardParts.swift` (new), `SoundHold.swift` (new), `BoardStates.swift` (`ShowStep`, `BoardSignals`), `ShellModel.swift` (`openShow`, `mayOpenShow`), `Lamps.swift`, `OperateBoard.swift`, `OperateZones.swift`, `TopBarView.swift`, `ShellCommand.swift` (`showLoad`'s `reload`); removed: `BoardWindow.swift`, `Panels.swift`, `MonitorPanel.swift`, `BoardLayoutsWindow.swift`, `BoardLayouts.swift`, `BoardGrid.swift`, `BoardSize.swift`, `BoardSettings.swift`, `BoardHealth.swift`, `BoardIndication.swift`, `ShowStateTint.swift`; `scripts/nbe`; `SoundHoldTests.swift` (6, new), `BoardStatesTests.swift` (2, new), `BoardTests.swift` (3, new), `LampsTests.swift` (2, new), `launcher.test.ts` |
| 28 | **A web page on the air** (principle 12; the operator's words of 2026-12-21: "bringing up real news sites, streamed clips, and pages a guest asks me to show the viewers, full-frame … very lightweight"). A scene's `browser` element was refused at load; it now shows a real web page. The page runs in a small helper process (`nbe-page`, the system's own WebKit, so nothing is bundled) in a window parked off the screen, and its pictures reach the render node in shared surfaces, never copied through the pipe; a page on neither bus sends two pictures a second. Three commands, the operator's alone since the page may be on the air: `browser.open`, `browser.control`, `browser.close` (§16.9a). On the board a page is an input in IN: type an address, or words to search for, press GO, and take its scene. Its window opens for scrolling, clicking and typing in the page; FILL puts the page's clip over the whole picture and back. A helper that ends or goes silent *(for 5 s; one that is starting, for 30 s: a busy Mac takes seconds to start a program, and the next would be no faster, row 37)* is started again where the page was, its last picture held meanwhile: a page never takes the slate, since one nothing moves on sends no new picture and has lost nothing. "Runs" is said by the thread the page and its orders run on, and pictures alone do not count as an answer: the first real news site opened stopped that thread for good behind a question from macOS nobody could see (WebKit keeps the key it locks a site's own keys with in the login keychain), while its beat went on from another thread. That key is now the helper's own, in a file only this user reads, and no site's page asks the keychain anything. A page is ready once there is something to see: a news site's front page is seen after a second or so, its document is in after 6 to 15, and it goes on loading advertisements for as long as it is open. Only `http` and `https` addresses open, a page opens no file of this Mac, and no log carries more of an address than its site. The open pages survive a control-plane restart, a resync and a load of a show that still has them. ~~Viewers do not hear a page yet, and its row says so~~ *(they do since row 45)* | §5.9.4, §7.3, §10.1, §13.4.1, §16.0, §16.9a (new), Appendix A | `page.rs` (new), `live.rs`, `directive.rs`, `scene.rs`, `surface.rs` (new); `commands/browser.ts` (new), `protocol.ts`, `state.ts`, `package.ts`, `persistence.ts`; `NBEPage`, `NBEPageKit` (new), `WebPages.swift`, `WebAddress.swift`, `WebPageRow.swift` (new); `scripts/nbe`, `make-live-show.py` (the live show's Web page, B4); `web_page.rs` (7, new), `web_page_air.rs` (1, new), `browser.test.ts` (10, new), `launcher.test.ts` (1, new), `WebPageTests.swift` (18, new) |
| 29 | **A live picture never holds the render thread** (found with row 28's real sites; every camera and guest gains by it). A source's upload thread used `queue.write_texture`, which keeps the GPU queue's lock while it makes a staging buffer and copies the whole picture into it, and every queue call of the render thread waits on that lock: with a news site on the air the reference Mac dropped 137 frames in 20 s and put the slate up (a debug build). Each source now has three staging buffers of its own, used again and again; the copy is made with nothing locked, and only one short copy command goes to the queue. No thread polls the device for it: a buffer comes back with any thread's submission, and with all three on their way the picture waits rather than being dropped, since a page that stops moving sends no other. The slow-upload line's `write_texture_ms` is `write_ms` | §7.4 | `live.rs` (`LiveStaging`), `gpu.rs` (`UploadPool::take_returned`, `copy_rows_apart`); `live_upload_lock.rs` (2, new: the render thread's longest call while a picture goes up, against this machine's `write_texture`; a picture of any width lands whole), `web-page.check.ts` (new, a local check on real sites) |
| 30 | **The running order changes while the show runs** (sheet 1 A18: "drag from library into scene/rundown; drag-to-air: invent, library vs manifest made tactile"; sheet 3 A4: a floated item "stays in list, leaves the show; un-float to restore"; sheet 3 A5: "live reorder by drag, add/remove items while on air; missing media auto-skips with a visible note"; sheet 1 A16: undo and redo). The show package is never written: a **running-order plan** lies over it, `{ order, skipped, added }`, kept by the control plane per show id, journaled, and in force again when that show is loaded. Seven commands change it (§16.4a), each one step of `edit.undo`: **move** an item, **skip** it or put it back, **add** another airing of an item or of any of the show's scenes, **remove** an added one, **restore** the show as written. An item of the show as written is skipped, never removed; a skipped one keeps its place, is dimmed, and can still be played by hand. What plays by itself (`autoFollow`, the deck's and the board's next) passes over a skipped item and one known to be `MISSING` or in `ERROR`, and the board says what it passed over. An added item is an item like any other, with its own id, state, clock and captions; the render node, which resolves items by id and knows no order, is told of the added ones alone (`rundown.items`, §5.9.4 `addedItems`). **On the board:** a scene's tile is picked up and carried. Along the row the gap it would go into lights up; over the Preview or the View the monitor lights in its own colour and says what letting go will do, "Let go: ON AIR, WIPE 0.7 s"; what waited in the Preview goes on waiting there; Escape puts it back. A right-click has Skip, Add Again, Remove, Move Earlier and Move Later; the **+** at the row's end adds any of the show's scenes; **⌘Z** and **⇧⌘Z** name what they take back. The timing lane and its line count only what is in the show. Tiles share their rows evenly. **Not in this row:** an item made from a media file, and undo of anything but the running order | 5.9.4, 13.4.1, 16.0, 16.1 (`show.getState`), 16.4a (new) | `rundown.ts`, `commands/rundown.ts` (new), `state.ts` (`changeRundown`, `stepEdit`, `itemAfter`), `persistence.ts`; `scene.rs` (`set_added_items`), `directive.rs` (`rundown.items`), `captions.rs` (`set_items`); `rundown.test.ts` (11, new), `added_items.rs` (3, new); `RunningOrder.swift`, `SceneDragging.swift` (new), `RunningOrderTests.swift` (14, new), `BoardHandsTests.swift` (7, new: real mouse and key events on the real board, in a window never shown) |
| 31 | **A `stateChange` names what changed** (found building row 30). §5.4.1 has always said `changed` holds the changed top-level keys; the control plane sent the command's own name in it, and two tests held it to that. The board reads the show again only for a key it draws from, so an element changed on the deck (row 23: "it follows the deck") did not reach the board until something else did. `changed` now holds the keys that changed: the status snapshot's, and the on-air fields only `show.getState` draws from (`itemStates`, `elementPatches`, `rundown` …). A command that changed none of them has an empty list. `engine:adopted` stays: it names an event, and the whole state is read again | 5.4.1 | `state.ts` (`captureKeys`, `keysChangedSince`), `server.ts`; `companion.test.ts`, `render-channel.test.ts` (amended); `ShellModel.swift` (`showChanged`) |
| 32 | **A drag is never refused** (found reading the T-bar's path for the next piece of work). The control plane took 10 commands at once and 5 a second from each family, a guard meant for a flood of ticker items (§10.7). The board sent a fader's, an element's or the T-bar's next value as soon as the last was answered, so three seconds on the T-bar had 141 of 165 moves refused: a jerky bar, a red line at the foot, the value the hand stopped on sometimes lost, and the family's room used up for the CUT or SLATE that came next. What a hand holds (`view.tbar`, `audio.bus.set`, `audio.sceneLevel.set`, `element.set`) is now a family of its own each, at 60 a second, and the board sends each control at most one value a frame, 30 a second, always the last. Every other command keeps its limit | 10.7 | `server.ts` (`RateLimiter`, `HAND_HELD`), `dispatch.ts`; `render-channel.test.ts` (1, new); `OperateDesign.swift` (`HandSender`, `LatestQueue`), `ShellModel.swift` (one sender for the four); `HandSenderTests.swift` (2, new), `OperateLiveTests.swift` (the T-bar pulled for three seconds through a real engine, then a CUT) |
| 33 | **A picture is moved where it is** (sheet 1 A6: "drag/resize on the monitor"), and **⌘Z takes back a picture as it does the running order** (sheet 1 A16). On the Preview, a scene's pictures are under the hand: drag one to move it, drag a corner to size it. It keeps its shape, stays whole inside the frame, and comes to rest on the frame's edges, margins and middle and on the other pictures' lines, which show while it rests there; Command held lets it go free. A click opens its row in the Scene list; a double-click puts it back the way the show has it, as the faders' does; Escape puts back the one in the hand. An outline with the element's own name shows on what the pointer is on, there or in the Scene list, and on nothing else. A graphic keeps the place its template gives it, a picture behind others is left alone until it is picked in the Scene list, and what is dragged on a monitor changes in that monitor's scene alone. **The View's pictures are under the hand only while the Preview is off**, the level at which every click goes to air (principle 4). `edit.undo` and `edit.redo` now hold what `element.toggle` and `element.set` changed as well, in one list with the running order's, the last thing done first: a drag is one change (values of the same kind for the same element and scope, each within a second of the one before), and what a rule changed is not the hand's to take back. The Edit menu names it, "Undo Move Ana". The render node is sent every element's changes after such a step, the whole set (`element.patches`), since a single change cannot say that a scene's own is gone | 16.4a, 16.0 | `state.ts` (`changeElement`, `stepEdit`), `commands/element.ts`, `commands/rundown.ts`, `dispatch.ts` (`byRule`); `directive.rs` (`element.patches`); `ElementHands.swift`, `ElementHandsView.swift` (new), `ElementInspector.swift` (`underHand`, `put`), `ScenePane.swift`; `edit.test.ts` (6, new), `element_route.rs` (1, new), `ElementHandsTests.swift` (7, new), `BoardHandsTests.swift` (4, new: a real mouse on the monitors), `OperateLiveTests.swift` |
| 34 | **A graphic comes in with its scene, and one can go by itself** (sheet 3 B4, adopted: "graphic fires at item time or manually; out by duration, with background, at item end, or held"; sheet 1 A18: "drag from library into scene"). Until now a graphic was put up by hand over whatever was on, and stayed over every scene after it until it was taken down by hand. It can now be **given to a scene of the running order**: it is one of that scene's pictures, seen on the Preview before it airs, carried in and out by the scene's own transition, and gone with it. With a time (1 to 600 s; the board's key is 8) it goes by itself, whether it was given to a scene or put up over every one. On the board a kept graphic is taken in the hand: let go on the Preview or on a scene's tile and it is that scene's; let go on the View and it is up over every scene. The tile it would land on lights in the colour it would have, and says so before the hand lets go. A kept graphic wears green where it waits and red where it is up, a tile with graphics carries a mark, and the Scene list names them with a key that takes each off. It stands in the one Undo list. **Found on the way:** the board remembered by itself which words were up, so words put up elsewhere, or before it was opened, lit nothing: `graphics` and `breakingFields` now carry them. A restarted render node had none of the graphics that every board showed up: a resync now carries them. A command could hold words the render node's JSON reader refuses (half a surrogate pair; more than 128 levels), and every later resync with them was refused whole, leaving a restarted render node with no show: no command's payload may hold them (§5.4). And an item is on the air while a transition takes it off, for whoever may not change what is on the air | 5.4, 5.9.4, 16.4a, 16.5 | `rundown.ts` (`graphics`), `state.ts` (`sceneGraphics`, `heldGraphics`, `itemsOnAir`), `protocol.ts` (`unreadable`), `commands/rundown.ts`, `commands/element.ts`, `commands/view.ts`, `dispatch.ts`; `directive.rs`, `graphics.rs`, `scene.rs`, `render.rs`; `SceneGraphics.swift` (new), `SceneDragging.swift`, `OperateZones.swift`, `ScenePane.swift`; `scene-graphics.test.ts` (10, new), `scene_graphics.rs` (6, new: pixels), `SceneGraphicsTests.swift` (6, new), `BoardHandsTests.swift` (1, new) |
| 35 | **Breaking news is one gesture** (sheet 3 A8: "one action adds a breaking item next, banner ready, timing re-flows"; "invent — breaking is a first-class gesture"). **BREAKING**, at the end of the scenes' row or the B key, puts a headline to type where the scenes are; Return makes it the next scene, over a scene of the show (the one of the last time, else the first with a camera in it), with the breaking banner already on it, and does what a click on its tile does: into the Preview while that is on, else on the air by the picked transition. The key says which. Escape puts the scenes back and keeps the words. It is one `rundown.add` with a `graphic`, so there is nothing to clean up if it is refused, the running order and the times to the end take it in as they do any added scene, and Undo takes it back out | 16.4a | `rundown.add`'s `graphic`; `SceneGraphics.swift` (`Breaking`), `SceneDragging.swift` (`BreakingDesk`), `OperateBoard.swift`, `OperateDesign.swift` (`BoardKey.breaking`); `SceneGraphicsTests.swift`, `BoardHandsTests.swift` (3, new: typed with a keyboard's own events), `live-show.e2e.ts` (1, new: read off the recorded picture) |
| 36 | **A video or a picture goes into the running show by dropping it on the board** (sheet 1 A18: "drag from library into scene/rundown; drag-to-air … invent: library vs manifest made tactile"; row 30 did it for the show's own scenes). Until now what was not in the package when it was made could not be shown. A file dragged from the Finder lands where a scene's tile would: between two tiles it is in the show there, on the Preview it is next, on the View it goes on the air as soon as the show has it ready. What lights up says which before the hand lets go, and a file that cannot be shown says so in the hand. Several go in one after the other. **SCENE** has **Video or Picture…** for a hand that does not drag. The file is a scene of its own from that moment: it can be moved, skipped, played again, sized on the monitor, given a graphic, and taken back by Undo. The board makes the show's own copy (on one disk a clone: at once, and no room taken), turns a picture upright, into the show's colours and to no more than the View's size, and makes a video the View's size first when this Mac has no hardware to decode it larger; the package is not written to. The render node takes the clip as it is (any size, turned, at any or no steady rate, untagged colours read as BT.709), keeps its first second on the card in 4:2:0 at the size it is shown, and holds no decoder while it is on neither monitor. Its sound is there with its picture. **It is never late over something else:** a file dropped on the View that is not ready within 5 s, or after something else has gone on, waits for a click; and nothing takes one that is not ready, by hand (`E_FORBIDDEN_STATE`, "still getting ready") or by itself (it is passed over, and the board says so) | 5.4, 5.9.3, 5.9.4, 16.4a | `media.ts` (new), `rundown.ts` (`media`), `state.ts` (`layPlan`, `requireShowable`), `commands/rundown.ts`, `commands/view.ts`, `server.ts`; `media.rs` (new), `directive.rs` (`set_media`), `video.rs` (`load_dropped_clip`), `read_ahead.rs`, `render.rs`, `scene.rs`, `audio_driver.rs`; nbe-decode `open_normalized`; `MediaFiles.swift`, `FileDrag.swift`, `FileDropping.swift` (new), `OperateBoard.swift`; `dropped-media.test.ts` (11, new), `dropped_media.rs` (11, new: pixels), `normalized.rs` (6, new), `card_memory.rs` (1, new), `mirror.rs` (1, new), `MediaFilesTests.swift` (7, new: real files), `FileDragTests.swift` (7, new), `BoardHandsTests.swift` (5, new: a drag as the Mac hands it over), `live-show.e2e.ts` (1, new: read off the recorded picture), `OperateLiveTests.swift` |
| 37 | **Scenes are made and changed on the board** (sheet 1 A1: "one Add menu, plain names, device types first-class"; A5: "Element list order = draw order; drag to reorder"; B1: "Scene list: add, name, reorder"). Until now a scene was what the package said, and to put a camera beside a guest was to edit a file and load it again. **SCENE** by the scenes' row makes a scene of a camera, a guest, a web page, a video or a picture, by the names the operator has given them, or an empty one; **ADD** in the Scene list has the same list and puts it into that scene: over the whole picture when nothing is there, else in a free corner, so that what the scene shows stays in sight. A row of the list is dragged over or under another, and what is higher in the list is in front; a right-click has the four layer moves and **Take Out of the Scene**, and the open row a key for that. Files let go over the list go into that scene. A right-click on a scene's tile has **Rename…**, and the name is typed on the tile. All of it is taken back by Undo, by name. **The package is still not written to:** what a hand makes or changes is kept with the running order, scene by scene, and follows an edit of the package; the show opens the way it was left, the places and the opacity of its pictures with it, and **Put the Show Back as Written** puts all of it back. A camera, a guest or a page taken out of its last scene stays in the lists, to be put back or let go. A camera that a scene has gained is opened while the show runs, off the render thread, and has 5 s to start before it counts as lost; on the air it is awaited, elsewhere it is not | 5.9.4, 13.4.1, 16.0, 16.4a, 16.5 | `scenes.ts` (new), `rundown.ts` (`scenes`, `patches`), `state.ts`, `commands/rundown.ts` (`scene.set`), `commands/show.ts`; `scene.rs` (`lay_changed_scenes`), `directive.rs`, `live.rs` (`ensure_cameras`), `render.rs`, `page.rs`; `SceneMaking.swift` (new), `ScenePane.swift`, `SceneDragging.swift`, `OperateBoard.swift`; `scenes.test.ts` (20, new), `made_scenes.rs` (8, new: pixels), `live.rs` (1, new), `web_page.rs` (1, new), `SceneMakingTests.swift` (10, new), `BoardHandsTests.swift` (4, new), `live-show.e2e.ts` (1, new: read off the recorded picture) |
| 38 | **The microphone is the show's: it is heard in every scene until it is muted** (sheet 1 A3's first step; principle 10: "same gesture, same result"). Until now the microphone came with the camera in a scene. Over a guest filling the picture, a web page or a clip nobody heard the operator, not the viewers and not the guest, not even in talkback, while the board said the microphone was live. Now it is one input of the show's own, open from the show's load, on the air whatever is on the View, and MUTE is what closes it. A cut goes by without a gap in the voice, and **item.stop** stops the item, not the operator. **This Mac no longer plays the operator's own voice back:** its output is the anchor's IFB (§8.6.4, the program without the microphone); the recording, the stream and the guests have the voice. A show can still be written with an item that has it off (`audioPolicy: mute`, or `audio.muted` on the scene's camera): it is off while that item is on the air, the row says "off in this scene", and TALK still reaches the guest. The microphone is let go with its show, also when it was only being opened. **An engine that restarts comes back muted when the operator was muted**, with every fader where it was, and plays the item on the air from where it is: until now its buses were all open at unity, a note asked the operator to set them again, and the item on the air was silent until the next take | 5.9.4, 8.6.4, 8.7.4, 8.7.7, 8.11, 10.1, 10.1.1 | `audio.rs` (`set_mic`, `Ifb`), `audio_control.rs` (`SetMic`, `TakeItem`), `live.rs` (`run_mics`), `directive.rs` (`sync_cameras`, `on_resync`, `hear_view_item`), `scene.rs` (`items_without_mic`), `state.rs`, `audio_driver.rs`; `telemetry.ts` (`micClosed`), `state.ts` (`resyncSnapshot`), `server.ts`, `alerts.ts`; `OperateDesign.swift`, `Lamps.swift`; `own_mic.rs` (13, new), `live.rs` (1), `device_audio.rs` (1), `telemetry.test.ts` (1), `resync-snapshot.test.ts` (1), `reissue.test.ts` (1), `OperateDesignTests.swift` (1) |
| 39 | **The camera and the microphone are chosen on the board** (sheet 1 A2: "choose device (physical/virtual…), flip"; A3: "choose device incl. virtual (VB-Cable)"; A1: "device types first-class"). Until now that was an environment variable with a device's serial number, set before the show was started, and one camera was all a scene made on the board could have. Now each camera's and the microphone's row in the IN column says which device it has, by the name macOS gives it, and a click has the others: before the show, and in the middle of it, since what is on stays on until the chosen one has given its first picture or sound. A device that gives none is said on the row and changes nothing. One that is unplugged is waited for and is back by itself, and no other takes its place. **Automatic** is the one macOS would give, kept for as long as it is connected. A camera can be mirrored. **SCENE** and **ADD** have every camera connected to this Mac by its name, so that a second one, an iPhone's among them, is in a scene with one click. The choice is this Mac's: the next show has it, and a restart of either side. Only the operator is told the names, and neither a show's own rules nor its keys may choose one. The render node looks for devices from its main thread, where macOS brings its news, and renders on another | 5.9.3, 5.9.4, 13.4.1, 16.0, 16.9b (new), 16.13 | `devices.rs` (new), `live.rs` (`FrameMailbox`, `ensure_cameras`, `change_camera`, `change_mic`), `directive.rs` (`on_input_set`, `on_connected`), `gpu.rs` (`copy_rows_mirrored`), `render.rs`, `main.rs`; `capture.rs` (`cameras`, `serve_main_loop`); nbe-protocol (`EngineFrame::Devices`, `InputSetting`); nbe-preflight (`NOT_FOR_A_SHOW`); `commands/input.ts` (new), `companion-bridge.ts`, `state.ts`, `show.ts`, `persistence.ts`; `InputDevices.swift` (new), `OperateZones.swift`, `SceneMaking.swift`; `input_devices.rs` (11, new), `devices.rs` (10), `live.rs` (2), `mirror.rs` (1), `automation.rs` (1), `bindings.rs` (1), `companion-deck.test.ts` (1), `input-set.test.ts` (6, new), `InputDevicesTests.swift` (10, new), `live-show.e2e.ts` (1) |
| 40 | **What the board reads never costs the operator a command** (found by main's own run after row 37). The board reads the show again after each command and for each change of it, and `show.getState` drew on the ten at once and five a second that START and STOP SHOW have. Twelve frames into a drag its reading was refused: the board kept showing a show that was no more, with a red line, and a STOP SHOW pressed then would have been refused with it. It has room of its own now, and the board reads at most ten times a second while things change, one reading at a time and always the last change | 10.7 | `server.ts` (`RateLimiter`); `ShowReader.swift` (new), `ShellModel.swift`; `render-channel.test.ts` (1), `ShowReaderTests.swift` (5, new) |
| 41 | **An interface's microphone is heard as it is, and stays with the picture** (sheet 1 A3; sheet 2 A5). Three faults, found when the operator's microphone came to be plugged in through an interface. A microphone on one of two inputs was heard at half its level (6 dB down), because the inputs were averaged: the first two are now summed and turned down to the louder. An interface at 44.1 kHz was brought to 48 kHz by drawing straight lines between its samples, which adds tones that are not in the voice: a band-limited filter does it now. And a device was read by the show's clock as if it had the same one: a fast one was heard later and later behind the picture, a slow one had holes. It is read at the pace that keeps what is waiting at one length. A device that stops for a moment fades out and in rather than clicking. Two more faults came to light on the way. Before START the show's clock stands, and the engine took every block for the one before: the microphone's meter stood still, and a guest who was waiting did not hear the operator. And a camera's own microphone, back on the View after some seconds away, began with a fifth of a second of what was said meanwhile and stayed that late behind the picture. A live input is read by the block's number now, and one that nobody read begins with what is said now. Guests and the synthetic microphone are read as before | 8.7.7 | `voice.rs` (new), `live.rs` (`LiveAudio`, `takes_a_device`); `audio.rs` (the block's number); tests: `voice.rs` (10), `live.rs` (2), `own_mic.rs` (1), `device_audio_hw.rs` (1, on this Mac with a microphone); `docs/run-your-show.md` |
| 42 | **The stream goes to YouTube, to Twitch and to a server of the operator's own, any of them at once, and the board has the keys** (sheet 4 A1: "multi-destination"; the operator's word of 2026-12-19: "YouTube/Twitch/custom, keys out of the repo"). Until now a stream had one address, in a file written by hand in the Terminal. Now the STREAM panel has the three places: a key is pasted once, each is switched on or off, before the show or in the middle of it, and START STREAM goes to all that are on. One encoder makes the stream, at what the least of them takes (Twitch: 6 Mbps); each place has its own connection, so that one that is slow, away or refuses the key is that place's trouble, said beside its name in plain words, and costs the others nothing. A place switched on in the middle of a show begins with a keyframe while the others go on untouched. **A key is told to nobody:** it is in a file of its own that only the operator's account may read, goes to the render node with the start, and is in no log, no journal, no state and no reply; the board says that there is one. **This Mac's own server keeps the show beside the platforms**, so that the View on a phone does not go dark when the stream goes to YouTube; it has no say in whether the stream is live. The key file of v0.4.45 row 6 is the third place until one is set. A show, by its rules, its keys or its own address, may not say where the stream goes: to anyone else's server it goes only by a place the operator switched on, or an address they gave. An address that is refused is no longer repeated in the refusal: it had the key in it | 9.4, 10.1, 13.4.1, 16.0, 16.14 | `record/places.rs` (new), `record/stream.rs` (a line for each place), `record/rtmp.rs` (`Trouble`), `record/delay.rs`, `directive.rs` (`on_stream_places`), `nbe-decode` `encode.rs` (`set_bitrate`), `telemetry.rs`, `nbe-preflight`; `stream-places.ts` (new), `commands/output.ts`, `commands/show.ts`, `server.ts`, `stream-url.ts`; the board's STREAM panel; tests: `prompt10_rtmp.rs` (7), `encoder_drain.rs` (1), `stream_url_precedence.rs` (1), `places.rs` (2), `bindings.rs` (row 39's, with these), `stream-places.test.ts` (18), `stream-url.test.ts` (2), `reissue.test.ts` (2), `companion-deck.test.ts` (row 39's, with these), `launcher.test.ts` (1), `StreamPlacesTests.swift` (8); an address is read alike on both sides by one list (`fixtures/stream_targets.json`); `docs/run-your-show.md` |
| 43 | **A Mac that stands still for a moment does not cost the host their picture** (found by main's run after row 40: the slate was over the host's camera in the recording of the live show). A camera was lost when its newest picture was 500 ms old. When the whole machine stops for longer than that, the camera's own capture stops with it: the first thing the engine then saw was an old picture, and it put the fallback slate over the host, and held it for 250 ms or more after everything ran again. Now only the time counts in which the show went on and looked for a picture. A camera that gives nothing while the show runs is lost as soon as before, also when the machine stops again and again. The watchdog did the same when the machine stopped in the middle of a frame: it took all of that time for the frame's own work, and put its slate up for the second after it. It no longer counts the time in which the whole engine stood still | 11.5.3, 10.3 | `live.rs` (`Unseen`), `stood_still.rs`, `render.rs` (`check_live_loss`, the deadline); tests: `live.rs` (1), `stood_still.rs` (3), `tests/stood_still.rs` (1: the engine is stopped in the middle of a frame), `made_scenes.rs` (1: pixels), `live-show.e2e.ts` (1: the engine is stopped for 800 ms with the camera on the air, and read off the recorded picture) |
| 44 | **A show opens with some of its files missing, and one press finds them** (sheet 1 A15: "one-click re-point"). Until now one file that had been moved or renamed kept the whole show shut, with an error only the Terminal showed. Now it opens. A scene airs without the file that is not there; a scene that was that file alone has a red tile that says **MISSING**, is passed over by what plays by itself, and is refused by hand in words; so are the pad of a sound and a sting without its clip, which is a cut. Under START the board says which file it is, with **FIND** beside it; START can still be pressed, twice. FIND opens the Finder's window, or a file is dropped on the red tile, before the show or in the middle of it. What is picked has the missing file's place in every scene that shows it; the other missing files are taken by their names from the same folder, or from where the show has them if the whole show was moved, all as one change with one Undo. The show plays its own copy, and its package is not written to; when the file is back where the show has it, that is the one played at the next load. The fallback slate and a font are the two a show cannot open without, and a see-through video cannot be found on the board: it goes back in the show's folder | 5.4, 5.9.4, 6.6, 12.8.1, 16.1, 16.4, 16.4a, 16.8, 19.2, AC-2 | `nbe-core` `preflight.rs` and `nbe-preflight` (`missing`, `canOpen`); `package.ts` (`verdictOf`), `state.ts` (`missingFiles`, `startWarnings`, `airReady`), `rundown.ts` (`found`), `media.ts`, `commands/rundown.ts` (`asset.set`), `commands/show.ts`, `commands/view.ts`, `commands/audio.ts`; `scene.rs` (`load_without`), `media.rs`, `directive.rs`, `render.rs`; `MissingFiles.swift` (new), `MediaFiles.swift`, `FileDrag.swift`, `OperateDesign.swift`, `OperateBoard.swift`; tests: `missing-files.test.ts` (12, new), `missing_files.rs` (7, new: pixels), `integration.rs` (1), `model.rs`, `MissingFilesTests.swift` (8, new: real files), `live-show.e2e.ts` (1: the operator's show without two files, found while it runs, read off the recorded picture) |
| 45 | **A web page is heard on the air** (principle 12; the operator's words of 2026-12-21: "bringing up real news sites, streamed clips"). Until now viewers saw a page's clip and heard nothing. Now they hear what the page plays while it is on the View, and nothing else on this Mac: not another page, not another app, and not a page that is off the air. macOS asks once whether **NBE Web Page** may do that; until the operator allows it, the speaker on the page's row is amber and struck, and one press of it brings macOS's question. From then on that speaker is the page's mute, as a browser's own tab has one, with a fader beside it (a site can be far louder than a clip), and the row's light follows the sound. While the show plays the page this Mac does not play it as well, so it is not heard twice. A page's level and mute are the page's own: they last until it is closed, through a restart of either side. A show's rules and its deck keys may steer a page, and may not bring macOS's question | 5.4, 5.9.4, 8.11, 10.1, 13.4.1, 16.8, 16.9a | `PageSound.swift` (new), `PageHost.swift`, `PageWire.swift`, `NBEPage`; `page.rs` (`Sound`, `PageLevel`), `live.rs` (`page_audio_id`, `set_level`, `take_peak`), `voice.rs` (`Retimer::of_a_page`), `scene.rs` (`item_audio`), `directive.rs` (`hear_page`, `on_audio`), `audio_driver.rs`; `commands/audio.ts`, `commands/browser.ts`, `state.ts` (`browserLevels`), `protocol.ts`, `companion-bridge.ts`, `nbe-preflight`; `WebPages.swift`, `WebPageRow.swift`, `ShellCommand.swift`; tests: `live.rs` (1), `voice.rs` (1), `view_item_audio.rs` (1), `web_page.rs` (2, and the commands' own), `browser.test.ts` (3), `WebPageTests` (6), `OperateDesignTests` (1: the keys under the sounds stay when the sounds do not fit). That macOS gives the helper the page's real sound once it is allowed is for the operator's own press: no test may answer that question |
| 46 | **A graphic shows all its words** (found while reading how a viewer's message would look on the air). The letters of a graphic were sized for the lines that were typed. Words that ran over the width went on to a further line, and what did not fit the box was cut off: a headline well within its field's 120 characters aired without its end, and nothing on the board said so. Words that do not fit are now made smaller, as little as shows them all, down to 6 pixels. Words that fit are as large as they were, and a ticker is not touched | 6.5 | `text.rs` (`fit`); tests: `text_raster_limit.rs` (2: pixels) |
| 47 | **The Mac stays awake while a show runs** (Finding R14's first step, open since 2026-10-06; found again when a night's tests met a display that was off). An operator on a Stream Deck, or talking to the camera, does not touch the Mac. On battery it went to sleep with a show running. On mains it turned its display off, and the board went dark; a web page on the air stands still then, as macOS draws no window on a display that is off. The engine now tells macOS not to turn the display off, and so not to sleep, while a show runs, while its stream or recording is being finished, and while a page is open. No setting of the Mac is changed, and closing the lid still puts it to sleep | 11.7 (new) | `awake.rs` in `nbe-decode` and in the engine; tests: `awake.rs` (2: macOS's own list), `web_page.rs`, `live-show.e2e.ts` (1: the real engine, during the show and after it) |
| 48 | **The viewers' chat is on the board** (sheet 4 A7, unified chat: "in scope"). Until now the operator read it in a browser, and a viewer's words went on the air by typing them again. Now the library has a fifth side, **Chat**: the channels of YouTube and Twitch are given once, and what viewers write in both is one list there, the newest at the foot. **A press puts a message on the air** as the show's own headline with the writer's name under it, a press on the one that is up takes it down, and it is dragged onto a scene: what a kept graphic does. The list stands still while the hand is over it, so that no message moves away from under a press, and says how many wait below. What a moderator takes away on the platform goes from the list, and from the air. The bubble on the top bar is lit while something is written that was not read, and a press on it opens the chat. Emoji are left out on the air, as the show's fonts have none, and a message in letters they do not have is not offered: its words would be missing. A message that was paid for says how much. What people write is kept nowhere and is in no log, but for what the operator puts up or keeps. **Twitch's chat takes no account and no key.** YouTube has none for a reader without a key: it takes one of the operator's own from Google, free, pasted once and kept as a stream's key is (row 42), which can read a public chat and write nothing. The chat of a YouTube stream begins with the stream: the board says that it waits, and the control plane looks at once when the show goes live | 5.4.1, 13.4.1, 16.0, 16.14a (new), 16.15 | `chat.ts`, `twitch-chat.ts`, `youtube-chat.ts`, `commands/chat.ts` (new), `commands/system.ts`, `dispatch.ts`, `protocol.ts`, `server.ts` (`tellChat`), `index.ts`, `companion-bridge.ts`, `nbe-preflight` (`NOT_FOR_A_SHOW`); `Chat.swift`, `ChatPane.swift` (new), `Frames.swift`, `ShellModel.swift`, `Lamps.swift`, `TopBarView.swift`, `OperateZones.swift`; tests: `chat.test.ts` (15, new: Twitch is a server of the test's own), `youtube-chat.test.ts` (12, new), `ChatTests.swift` (16, new), `BoardHandsTests.swift` (1: a real mouse puts a message on the air and onto a scene), and one line each for a show's rules and deck keys, which may not choose a chat. Reading without an account is a convention of Twitch's chat and not in its documents: if it ends, the board says that the chat cannot be read. YouTube's reader was built to Google's documents and tested against a stand-in for its servers; with a key of the operator's it has not run yet |
| 49 | **nbe is an app** (the goal of 2026-12-19: operating by intuition alone). Until now a show began in the Terminal, with a command and a page of its output. Now `scripts/nbe app`, once, makes **nbe.app**: a click on its icon opens the board's window at once, which says in plain words what is being started, with a line that has a part for each step, and turns into the board when it is done. If nbe runs already it joins it. What a Mac that lost its power left behind is cleared away first. When something is in the way the window says what, and offers what helps: try again, turn off the nbe that was running before, or show the logs. Quitting while it starts stops the start, and what it had started. After an update the engine and the board build themselves, and the window opens again as the new board. macOS asks for the camera and the microphone once, with the reason, before the engine starts, and in nbe's own name: they are given to a small helper in the app that starts the session and stays as long as the engine does. The board and the engine change with every build, and would be asked about each time; the helper does not change, and `scripts/nbe app` leaves an app as it is when it would come out the same. The helper has the hardened runtime and drops the environment it is opened with, so whoever opens it does not say what runs with the camera. What it runs is the repository's, and a program that can write there as the operator can change that: the limit of a tool built where it is used. The terminal's `up` is as it was | launcher | `apps/nbe-macos/App/` (new: `launch.m`, two property lists, the entitlements); `scripts/nbe` (`app`, `up --app`, `$NBE_HOME/run/start` and `run/board.env`); `SessionStart.swift`, `StartView.swift`, `AppIcon.swift` (new), `OperatorShellApp.swift`, `QuitDelegate.swift`; tests: `SessionStartTests.swift` (9, new), `launcher.test.ts` (3: the app is made, starts the session and joins one that runs; a start that fails says why). The app is signed for this Mac alone and holds the path of the repository: it is not one to give to somebody else |
| 50 | **Screen share: a window, an app or the whole screen of this Mac in a scene** (sheet 1 A1: "Add element by type: … window/app capture, display capture … one Add menu, plain names, device types first-class"; principle 12's pages covered only what is on the web). **Screen share** is in the Add menu, by the name every call calls it: press it, and macOS's own list comes up at once to choose from. There is no permission to give beforehand: the choice is the permission, for that one thing, and nothing else of this Mac can be shown, by the show, by a rule or by NBE. It is an input in IN like a page: its row says what it shows, **CHANGE** picks something else while it is on the air, the cross stops it, and it moves, resizes and layers as a camera does. A window of any shape is shown whole, with nothing round it, so what is under it in the scene is seen beside it. Viewers hear an app that is shown, with a mute and a fader of its own; this Mac goes on playing it once, not twice. A whole screen is silent, since its sound has the show's own in it | 5.4, 8.6.4, 16.9a, Appendix A | `ScreenHost.swift` (new), `PageCapture.swift`, `SharedFrames.swift` (`give`), `nbe-decode`'s `handover.rs` (new), `PageWire.swift`, `NBEPage`; `page.rs` (`SCREEN`, `PageAct::Choose`, `begin`), `live.rs` (`heard_here`), `audio.rs` (`leaves_out_here`), `audio_driver.rs`; `protocol.ts` (`SCREEN`, `isPageAddress`), `scenes.ts`, `state.ts`, `commands/browser.ts`, `companion-bridge.ts`, `nbe-preflight`, `manifest.v0.4.json`; `SceneMaking.swift`, `WebPages.swift`, `WebPageRow.swift`; tests: `WebPageTests.swift` (8 new: an app's own sound, a window of any shape, the list asked for at once), `SceneMakingTests.swift` (1), `web_page.rs` (2), `own_mic.rs` (1), three of the engine's own, `browser.test.ts` (3), `scenes.test.ts` (1), and one line each for a show's rules and deck keys, which may not ask which window to show. That macOS's list comes up, and that what is chosen there is captured, is for the operator's own press: no test may choose for them |
| 51 | **The show is a camera in Zoom, Meet and every other program that takes one** (sheet 4 A5: "virtual camera … build it"). **CAMERA FOR ZOOM, MEET**, in the OUT column, is On or Off; the other program lists the show among its cameras, and has it as it is on the air: scenes, transitions, graphics and the slate, 1920x1080, full-frame. It costs the show nothing it would notice: the picture is drawn a second time in the same submission and handed over without a copy, and nothing waits for the other program. It is this Mac's and not the show's: it goes on through another show and a restart, until it is turned off. macOS lets a camera into other programs only from a developer Apple has given an identity to, so the show goes out through the camera of OBS, which this Mac has: that is the name to choose there, and OBS itself does not run. A camera of nbe's own name needs Apple's paid membership, the operator's to decide. The sound does not go with it: the other program has a microphone of its own choice | 5.9.3, 9.8 (new), 13.4.1, 16.9c (new) | `nbe-decode`'s `webcam.rs` (new), `zerocopy.rs` (`acquire_unshown`); `nbe-engine`'s `webcam.rs` (new), `render.rs`, `tick.rs`, `devices.rs`, `directive.rs`; `nbe-protocol`; `commands/input.ts`, `state.ts`, `persistence.ts`, `companion-bridge.ts`, `nbe-preflight`; `CameraOut.swift` (new), `OperateZones.swift`; tests: `webcam.rs` (6, new: the engine, with a stand-in for the camera), two of the engine's own, `webcam-set.test.ts` (3, new), `CameraOutTests.swift` (3, new) |
| 52 | **MUTE is held for a cough, and held open for a word** (sheet 2 A5: "Push-to-talk / push-to-mute per mic element, hotkey + deck"). A MUTE key has the hand of a TALK key (row 11): tapped, it switches and stays; held longer than 0.35 s, it goes back when it is let go. So an open microphone is held shut for a cough and a muted one is held open for a word, with one key and no setting. It switches as the key goes down, so that nothing is lost at either end. The microphone's key, each guest's, the microphone and the guests in the top bar, and **M** on the keyboard are all pressed that way; M is let go too when the board is no longer in front, and a key held down no longer makes the Mac beep. What a hand opens is sent with `held`, and the control plane mutes it again if that board's connection goes, or if it restarts itself: a lost release leaves no microphone open. A mute that was not accepted is sent again. A cough's mute stays when the board goes away, since nothing opens a microphone but a hand. On the deck a MUTE key is tapped only: a hold there waits for a key page with releases | 11, 16.8 | `MuteHold.swift` (new), `OperateDesign.swift` (`BoardKey.mute`), `ShellModel.swift` (`muteKey`), `OperateZones.swift` (`MuteKeyView`), `TopBarView.swift`, `OperateBoard.swift` (`KeyCatcher`), `state.ts` (`heldOpen`), `commands/audio.ts` (`holdOpen`), `server.ts` (`forget`), `persistence.ts`; tests: `held-open.test.ts` (13), `own_mic.rs` (1: a guest in a resync), `MuteHoldTests.swift` (5), `BoardHandsTests.swift` (3: real mouse and key events) |
| 53 | **Somebody who talks into a muted microphone is told** (the goal of 2026-12-19). The most ordinary silence there is: the microphone was muted for a clip, the clip is over, and the host talks to nobody. While the show runs, the microphone is muted and viewers hear nothing, two seconds of a voice bring up **NOBODY HEARS YOU** among the notices, with what to press, and an amber microphone at the top of the board; both go when it is opened, or after three quiet seconds. Never over a clip, a guest or music, when it is muted on purpose, nor while it talks to a guest off the air. The microphone is not opened by itself: that is the operator's | 10.1 | `audio.rs` (`MIC_IN`); `MutedTalk.swift` (new), `Notices.swift`, `Lamps.swift` (`host`), `ShellModel.swift`; tests: `own_mic.rs` (1), `MutedTalkTests.swift` (3) |
| 54 | **Any element is called what the operator calls it** (sheet 1 A4: "name is the operator's, type is the system's … display name separate from id"). Cameras and guests had their names in the IN column and scenes on their tiles; an element in a scene's list was called after its id. A right-click on its row says **Rename…**, as a scene's tile does; Return keeps the name, Escape or a click elsewhere leaves the old one, and **Call It … Again** brings the plain one back. A camera's row there renames the camera, so one thing has one name everywhere. The names are kept on this Mac by show, and nothing in the show's files is changed | 11 | `OperateDesign.swift` (`InputNames.element`), `ElementInspector.swift` (`Naming`), `ScenePane.swift`, `OperateBoard.swift` (`NameField`), `RunningOrder.swift`; tests: `ElementInspectorTests.swift` (1) |
| 55 | **Music goes down by itself while somebody speaks** (sheet 2 A4: "ducking is the news move (bed under voice)"). Until now a bed under a voice was a hand on a fader for as long as the voice lasted. Now the music goes under within a fraction of a second of the first word and comes back a breath after the last, whoever speaks: the operator, or a guest. It is on, and a row **Music** in SOUND OUT, beside what holds the program's sound together, says how far: **Off**, **Some** (8 dB) or **Low** (14 dB, as it begins); while it is down the row says by how much. What goes under is the music bus and what is long in the sound library, 15 s or more, as that is where a bed is played from; a sting, a hit and a whoosh over a voice are heard in full, and so are clips, films and pages, and the voices. Speech is told from hiss, a fan and keys by a small trained network on this Mac, not by a level; nothing is sent anywhere. **A microphone in a room with loudspeakers does not take the show's own music for a voice:** the engine learns how loud each microphone hears what the show plays, and only what is well above that is somebody speaking. A muted microphone, or one that speaks to the guests alone, moves nothing. The choice holds for the next show, and through a restart of either side. The hand's own `audio.duck` is as it was, moves the long sounds too now, and survives an engine's restart | 8.3, 10.1, 10.1.1, 16.8 | `under_voice.rs` (new), `audio.rs`, `audio_control.rs`, `audio_driver.rs`, `directive.rs`, `telemetry.rs`; `commands/audio.ts`, `protocol.ts`, `state.ts`, `persistence.ts`, `alerts.ts`, `telemetry.ts`; `SoundHold.swift`, `OperateZones.swift`, `ShellCommand.swift`, `Telemetry.swift`; tests: `tests/under_voice.rs` (5, new: a made-up voice, heard on the graph's own buses), `under_voice.rs` (5: how a room is learnt, and what the music does), `prompt06.rs` (1: nothing is allocated), `under-voice.test.ts` (3, new), `SoundHoldTests.swift` (1). The network is RNNoise in the crate `nnnoiseless` (BSD-3-Clause), with its weights in it |
| 56 | **The microphone sounds as it should** (sheet 2 A4: "audio effects chain per element: gate, suppression, EQ, compressor … **adopt**"). A microphone was heard as it came: with the hiss of its amplifier, the room and the fan, and as loud or as quiet as each word was said. Now the menu on its row, under the microphones to choose from, has how it sounds. **Take the Hiss Out** takes hiss, a fan and the like away, between the words and under them. **Tone** is as it is, clear (less of the box it is in, more of the words) or warm (a voice close by). **Level** is as you speak, or evened a little or a lot: quiet words come up, loud ones down, and an ordinary voice stays as loud as it was. Each is one press, also on the air, with no click and no gap. With none of them chosen the microphone is heard bit for bit as before. It is the operator's choice for their microphone, not the show's: it holds for every show, through a restart and for a microphone that takes its place, and a show can neither set it nor change it. Viewers, guests and the recording hear it so, and the meter reads it so. The hiss taken out makes the voice 20 ms later. A guest's voice comes treated by their own browser (§8.5) | 5.4, 8.3a (new), 16.9b | `voice_sound.rs` (new), `live.rs` (`LiveAudio::sounds`), `devices.rs`; `protocol.ts` (`InputSettingSchema`), `state.ts`; `InputDevices.swift`, `ShellCommand.swift`, `ShowStateView.swift`, `OperateZones.swift`; tests: `voice_sound.rs` (5, new), `live.rs` (1), `prompt06.rs` (1: nothing is allocated), `input-set.test.ts` (1), `InputDevicesTests.swift` (1). The numbers of the tones and the levels are starting points, not tuned on a voice |
| 57 | **The colour behind somebody is taken out of the picture** (sheet 1 A7: "chroma/luma key … order by news usefulness"). A guest or a host in front of a green or a blue screen, a logo on black: the open row of a picture in the Scene list has a line **Remove** with three keys, the colour on each. A press takes that colour out and what is lower in the scene shows through; a press on the lit one leaves it in again. While one is out, a fader beside the keys says how much of it goes, from what is only just that colour to what is near it, and a double-click puts it at the usual. It works on a camera, a guest, a web page, a screen share, a video and a still, in this scene or in every one, on the air or before; ⌘Z takes it back and AS PLANNED has it as the show does. A wall is told by its hue and not by its light, so the shade in its corners goes with it; black is told by its brightness. An edge is let through in part, and the light the wall throws on whoever is in front of it is taken back. A show's file can say all of §7.11 itself: a colour of its own, softness, spill, feather and a garbage matte. A graphic, a ticker and a clock have no picture to take one out of: preflight says so, and the change is refused | 7.11, 16.5, 16.4a, 19.2.2 | `key.rs` (new), `render.rs`, `scene.rs`, `directive.rs`, `live.rs`; `nbe-core` `unbuilt.rs`; `commands/element.ts`, `protocol.ts`, `state.ts`; `ElementInspector.swift`, `ScenePane.swift`, `ShellCommand.swift`, `ShowStateView.swift`; tests: `key.rs` (4), `element_route.rs` (1: the pixels of a wall, a face and what is behind them), `unbuilt.rs`, `element-route.test.ts`, `ElementInspectorTests.swift`, `BoardHandsTests.swift` |
| 58 | **A picture is cropped by its edge** (sheet 1 A7: "crop"; principle 1: it is where the hand expects it). On the Preview, an edge of a picture is pulled over it: what the edge passes is gone, and the rest stays where it was and as large. Pulled back, it is there again, as far as there is picture. A corner sizes it as before, its shape kept, and the middle moves it. An edge comes to rest on the lines a picture does (row 33), Command lets it go free, Escape puts it back, ⌘Z takes it back ("Undo Crop Ana"), and a double-click has the picture as the show does. A place from the Scene list ("left", "top right") holds a cropped picture in its middle, in its own shape: nothing is stretched. `transform.crop` is the part that is shown, in parts of the picture, and is drawn from a show's file too; until now it was refused | 7.3, 7.12, 16.5, 16.4a | `scene.rs`, `render.rs`, `directive.rs`; `state.ts`, `commands/element.ts`, `protocol.ts`; `ElementHands.swift`, `ElementHandsView.swift`, `ElementInspector.swift`; tests: `element_route.rs` (1), `element-route.test.ts`, `ElementHandsTests.swift` (2), `ElementInspectorTests.swift` (1), `BoardHandsTests.swift` (1: a real mouse on an edge) |
| 59 | **With many inputs each is a line, and one opens** (principles 6 and 10: "no scrolling in main windows", "same gesture, same result"). Two guests, a web page and a bed left the library under IN so little room that its open scene was cut off at the window's foot. When everything the inputs have does not fit above the library's least, each input is a line: its name, how it is, its light and what a hand may need at any moment, which is TALK and MUTE for a voice, the page's sound, STOP for a sound; where the column is narrow, TALK waits inside. A click on the arrow at its end opens it, with its fader and all else, and shuts the one that was open, as in the Scene list; a camera or a sound, whose line is all it has, has no arrow. They are lines all together or not at all, room for one sound is always kept, so a bed that begins moves no key, and nothing folds while somebody types in the column | 19.2 | `OperateDesign.swift` (`InputFold`), `OperateZones.swift` (`InColumn`, `InputRowView`), `WebPageRow.swift`; tests: `InputFoldTests.swift` (3, new), `BoardHandsTests.swift` (1) |
| 60 | **A scene in a scene, and things that are one group** (sheet 1 A13: "nested scene as element … groups with care"; principles 7 and 10). ADD in the Scene list offers the show's other scenes: one is put in as a picture is, over the whole View or in a corner nothing is in, and what is changed in it is changed wherever it is shown. A right-click on a thing, **Group With**, makes it one with another: they stand in the list under their group, and a press on either on the Preview takes the group, which is moved, sized, faded and hidden as one thing. A thing dragged in the list among a group's is in the group, dragged out it is out, and it stays where it is seen both ways; a group whose last thing goes is gone; **Ungroup** makes them single again, in their places. ⌘Z takes any of it back. A group and a scene are drawn as one picture first and then shown, so half there is half there, with nothing seen through between the things in it. What a scene in a scene plays is heard, once however often it is shown. A scene cannot be in itself, nor more than four deep, and a scene has at most eight scenes and groups in it with those in them: the board does not offer it, the control plane refuses it, and preflight and the render node refuse a package that has it, by name. A box may lie as far as a hundred frames off and be as large, since a small thing in a group is a large part of it | 7.3, 7.6, 7.7, 16.4a, 16.5, 19.2.2, AC-29 | `scene_graph.rs` (new), `unbuilt.rs`; `scene.rs`, `render.rs`, `directive.rs`; `manifest.v0.4.json`; `scenes.ts`, `state.ts`, `rundown.ts`, `commands/rundown.ts`, `package.ts`, `protocol.ts`; `SceneMaking.swift`, `ElementInspector.swift`, `ElementHands.swift`, `ScenePane.swift`, `SceneDragging.swift`, `ShellCommand.swift`, `ShowStateView.swift`; tests: `scene_graph.rs` (5), `made_scenes.rs` (6: the pixels), `unbuilt.rs` (1), `nested-scenes.test.ts` (9, new), `GroupTests.swift` (13, new), `BoardHandsTests.swift` (1) |
| 61 | **A wipe has a shape, a scene is brought in whole, and how a transition goes is set on its key** (sheet 1 C3: "mix, wipe, slide/swipe, fade-to-colour, luma wipe, sting … adopt full set over time"; principles 1, 5 and 10). A right-click on a key under TO AIR says how it goes. WIPE: a straight edge, corner to corner, a circle, a clock's hand, doors, blinds, or a picture, the show's own or one of this Mac, whose dark parts come first; from which side, or whether it opens or closes; its edge hard, soft or very soft. SLIDE: from which side. DIP: to which colour. All of them: how long. The key's drawing and its words in the help say the same, a click on it does what it did, and nothing on the air changes by the menu. It is kept with the show, ⌘Z takes it back, and **As the Show Was Written** puts one key back. **The keys are the same in every show, in the same places**: CUT, MIX, WIPE, MOVE, SLIDE, DIP, each as the show's first preset of its kind says, or as long as its kind usually is; SWIPE and STING are there when the show has one. A deck's key and a rule that name a kind and no more go the way the board's key does. **A mix, a wipe, a swipe and a dip bring in the whole scene**: where the new scene has nothing it is black from the start, as it is on the air alone; until now a picture smaller than the frame came in over the old scene, which stayed beside it until the last frame and then was gone. A track-matte sting is not built: a sting whose clip is see-through does what it is for (v0.4.43 row 2) | 7.9, 13.4.1, 16.2, 16.4a, 19.2.4 | `scene.rs`, `render.rs`, `directive.rs`; `manifest.rs`, `manifest.v0.4.json`, `nbe-protocol` `lib.rs`; `nbe-preflight` `main.rs`; `transitions.ts` (new), `commands/view.ts`, `commands/rundown.ts`, `rundown.ts`, `state.ts`, `package.ts`, `protocol.ts`; `TransitionMenu.swift` (new), `OperateDesign.swift`, `OperateBoard.swift`, `FileDropping.swift`, `ShellCommand.swift`, `ShowStateView.swift`; tests: `wipe_shapes.rs` (7, new: the pixels), `unbuilt.rs` (1), `transition-keys.test.ts` (6, new), `TransitionMenuTests.swift` (5, new), `OperateDesignTests.swift` (1), `BoardHandsTests.swift` (2), both live rehearsals |
| 62 | **A slideshow** (sheet 1 A10: "auto/manual advance, transition, loop, hide-when-done"; principles 1, 2, 7 and 10). Several pictures dropped together on the View, on the Preview or in the Scene list are one element, one picture after the other in one box; **Slideshow…** in both ADD menus makes one of files picked. Its row in the Scene list says **2 of 7** between a key back and a key on, for the hand, on the air as in the Preview. Open, the row has its pictures, small, in their order: a press shows one, a drag moves it, a right-click takes it out, the key at the end adds more, and pictures dropped on the row go into it. Under them four keys say how it goes: how long each stays, or BY HAND; CUT, MIX or SLIDE; what comes after the last one; and whether a picture of another shape is whole or fills the box. A slideshow begins with its first picture each time its scene comes on, unless a hand chose one in the Preview: then it goes on the air as it was seen there. A picture put in, taken out or still loading never makes the one on the air jump, and a render node that starts anew goes on where it was. ~~40 files~~ 40 videos and 150 pictures can be put into a show | 5.4.1, 5.9.3, 5.9.4, 7.3, 7.17 (new), 13.4.1, 16.4a, 16.5, 19.2.2 | `slides.rs` (new), `scene.rs`, `render.rs`, `directive.rs`, `channel.rs`, `state.rs`; `manifest.rs`, `manifest.v0.4.json`, `unbuilt.rs`, `automation_effects`, `nbe-protocol` `lib.rs`; `nbe-preflight` `main.rs`; `scenes.ts`, `rundown.ts`, `state.ts`, `package.ts`, `protocol.ts`, `server.ts`, `commands/element.ts`, `commands/rundown.ts`; `Slideshow.swift` (new), `SlideStrip.swift` (new), `ScenePane.swift`, `FileDrag.swift`, `MediaFiles.swift`, `SceneMaking.swift`, `ShellCommand.swift`, `ShowStateView.swift`; tests: `slides.rs` (12), `slideshow.rs` (9, new: the pixels), `unbuilt.rs` (2), `mirror.rs` (1), `slideshow.test.ts` (10, new), `dropped-media.test.ts`, `SlideshowTests.swift` (10, new), `BoardHandsTests.swift` (2), the live show |
| 63 | **The board is dark glass, lit from within in amber** (the operator's picture and words of 2026-12-24: "the material and the light are the point: dark glass, warm amber from within, gold active, green next, red only for danger … the word is View, not Program"; it takes the place of row 25's one black sheet with a line of white light at each foot). Panels are a slightly paler dark glass with round corners and a thin lit rim; a key is a piece of it with a bevel, and **how much light is in it is its state**: none for a key that waits for nothing, amber low inside for a key the show is run with, full bright gold with dark words for what is active, full green for what is next. One colour means one thing in every window: **gold** active (the scene on air and everything in it, the open tab, a switch that is on), **green** next, or here and well, **red** danger alone (the View itself, a live stream, a recording, the keys that end them, a fault, which carries a mark as well), **orange** look here soon, **blue** the slate and what goes out elsewhere, **purple** Twitch's own, **white** there and nothing to say. What is a state lights the glass; what is measured (a level, a length, the engine's frames) is a meter of segments, and leaves the glass dark. In the IN column a row is lit for what is *seen* of it (gold on the air, green next), whatever its meter says is heard. Letters are at their plain width, so that words fit their keys whole; a scene's tile has its name, its length and its state, and its item's id only in its help. The layout stays: the bar, the timing lane, three columns, nothing that scrolls or moves. Each monitor stands in a frame of its own light, red round the View and green round the Preview. **The word is View**: no window, notice or alert says "program" of what is on the air. The light is painted, never computed: the board shares its GPU with the engine | — | `Lamps.swift` (`Lamp`, `GlassLight`, `LampLine`), `BoardDesign.swift` (`BoardRole.live`, `BoardPalette`), `Glass.swift` (`GlassTile`, `RowGlass`, `Cut`, `Ground`), `BoardControls.swift`, `AlertMeaning.swift`; every view of the board, the soundboard, the start window and the app's icon; `LampsTests.swift`, `BoardStatesTests.swift`, `BoardDesignTests.swift`, `BoardHandsTests.swift` |
| 64 | **What is in IN is carried to where it is wanted** (sheet 1 A18: "Drag from library into scene/rundown; drag-to-air … invent: library vs manifest made tactile"; principles 1, 3 and 10). A camera, a guest, a web page or a screen share is taken by its name in the IN column and let go on a place, and the place says first what that does. The middle of a monitor: a scene of its own there, by the name it has in IN; one the show has already that shows only that, whole, is taken instead of a second. **A corner of a monitor**: into that corner of the scene that is there; the box that lights up is as large as it will be. The middle of a scene's tile: into that scene, all of the picture where nothing is, else a corner nothing is in. The quarter at each end of a tile is the gap beside it: a new scene there. The open Scene list: into its scene. **Nothing is there twice**: what a scene has already is moved to the corner, or shown again where it was hidden. Green is where nobody sees it yet; red, with ON AIR in the words, is where viewers would at once, whichever monitor or tile it is over. Escape puts it back. Files carried from the Finder go by the same places and the same light (row 36). A microphone and a sound are not carried: they are heard in every scene. A scene whose contents the control plane does not tell takes nothing: what is in it is sent along with what goes into it. **The library has a Media side**: every video and picture of the show and every file put into it, each a small picture with its name and length. A press does what letting go on the Preview does (on the View with the Preview off), and it is carried like a camera. Gold is on the air, green is next, seen through a slideshow and a scene in a scene too; one that is missing is red, is not carried, and a press on it offers FIND. As many as there is room for, then pages: nothing scrolls. **The show's own media goes into a scene like a file put into it** (`scene.set`, `rundown.add`): any video or picture of the package but the slate and what a transition uses; a loop runs on, a scene made of a clip lasts as long as the clip, a picture is whole in its box; one that is missing is refused with `E_ASSET_MISSING`. `show.getState` lists them all: `media: [{ id, name, kind, state, path, durationFrames }]`, `name` null for one of the package's own | §16.4a | `scenes.ts`, `state.ts` (`ownMedia`, `mediaView`), `package.ts` (`ownMedia`), `library-media.test.ts`; `SourceDrag.swift` (`Loose`, `SourceDrag`), `MediaLibrary.swift`, `MediaPane.swift`, `RunningOrder.swift` (`SceneDrag.Target`), `FileDrag.swift`, `SceneMaking.swift` (`AddMenu.put(at:)`), `SceneDragging.swift` (`SourceDragView`, `LooseLight`, `MonitorLight`), `FileDropping.swift`, `OperateZones.swift`, `OperateBoard.swift`, `ScenePane.swift`; `SourceDragTests.swift`, `MediaLibraryTests.swift`, `FileDragTests.swift`, `BoardHandsTests.swift` |
| 65 | **What comes or goes does it softly** (sheet 1 A14: "per-element show/hide transitions"; principle 10). The eye, + and the cross on a row of the Scene list, a file that becomes ready, and an undo made a picture jump into the frame and out of it, on the air as well. Each element has an `entrance` now: `cut`, `fade`, `slide` or `grow`, and how long; it goes the way it came. One that says nothing fades for 0.3 s; so do shows made before this. A **slide** is over the edge of the frame that is nearest, from the right for what fills it; one that **grows** does so out of its own middle, but words, which are not drawn again at every size, fade. **A right-click on an element's row, Comes and Goes, sets it**, as a right-click sets a transition key: in this scene, or in every scene when that is what the row says. AS PLANNED puts it back, and an undo takes it back. **A press that sends a picture somewhere glides there** in 0.3 s (the seven places, a corner it is carried to, AS PLANNED, an undo); a hand that drags one has it where the hand is. The sound follows the press, not the picture. What is taken out of a scene leaves under what was over it, and its camera runs until it has left. A group comes and goes as one thing, and putting things in a group or out of it moves nothing. A take neither waits for what is on its way nor stops it; after a load, a resync or a clock that stops everything is where it is to be. **What a hand carries to a corner of a scene that has it hidden comes there in one step** | §7.4, §16.5, §20 | `entrance.rs` (new), `scene.rs`, `render.rs`, `directive.rs`, `manifest.v0.4.json`, `nbe-core` `manifest.rs`; `protocol.ts`, `state.ts`, `commands/element.ts`; `ElementInspector.swift`, `ScenePane.swift`, `ShellCommand.swift`, `ShowStateView.swift`, `SourceDrag.swift`, `RunningOrder.swift`, `TransitionMenu.swift`; tests: `entrance.rs` (16, new), `made_scenes.rs` (3 new), `missing_files.rs`, `element-route.test.ts` (2 new), `scene-elements.test.ts`, `ElementInspectorTests.swift` (1 new), `SourceDragTests.swift`, `BoardHandsTests.swift` (1 new), `live-show.e2e.ts` |
| 66 | **How a picture looks is set on its row** (sheet 1 A7: "colour correction … sharpen, blur", mask and crop beside them; principles 7 and 10). A guest who is too dark, two cameras of two colours, a face or a number plate nobody may see: each element with a picture has `effects` now: light, contrast, colour, warmth, sharpness, blur and round corners, each one number that does nothing at 0. **The word beside the fader of the open row is the key to them:** pressed, it says what the one fader is for, how solid the picture is or one of the seven, and which of them do something and how much. A right-click on a row, Colors and Edges, goes straight to one. It is for this scene or for every one, on the air or before; a double-click on the fader puts one back, AS PLANNED all of them as the show has them, and an undo takes the last one back. A camera, a guest, a web page, a screen share, a video, a still, a group and a scene in a scene have them; words have no picture and a slideshow shows its own as they are: preflight says so, and the change is refused. They go with the picture in a Move and over the frames of a change that glides. **What is to be blurred is never shown as it is**: when a frame has no room left to blur one in, it is not drawn. Not in it: a blur of a part of a picture, such as one face in a street, a colour table from a file (LUT), and A7's "scroll" | §7.18 (new), §16.5, §19.2.2, §20, 3.2 | `effects.rs` (new), `render.rs`, `scene.rs`, `entrance.rs`, `graphics.rs`; `nbe-core` `manifest.rs`, `unbuilt.rs`; `manifest.v0.4.json`; `protocol.ts`, `state.ts`, `commands/element.ts`; `ElementInspector.swift`, `ScenePane.swift`, `ElementHandsView.swift`, `Glass.swift`, `ShellCommand.swift`, `ShowStateView.swift`, `RunningOrder.swift`; tests: `effects.rs` (7, new), `element_route.rs` (3 new: the pixels against the same sum), `made_scenes.rs` (1 new), `unbuilt.rs`, `element-route.test.ts` (3 new), `scene-elements.test.ts`, `slideshow.test.ts`, `ElementInspectorTests.swift` (2 new), `BoardHandsTests.swift` (1 new), `live-show.e2e.ts` |
| 67 | **A video is heard in a scene, or it is not, and as loud as it is put** (sheet 3 A7: "each pre-wires scene/audio/graphics"; sheet 1 A17 and principles 7, 9 and 10). A story is read over a video, and what the people in it say is played in the next one: whether a video was heard was written in the show and could not be changed. **A video's row in the Scene list has a speaker now: a press turns its sound off, and another on again**, as loud as it was. How loud it is is one of the things the fader of the open row is for (Sound): from nothing, which is off, to as it came. For this scene or for every one, on the air or before, with AS PLANNED and an undo, as whatever else is on the row. The level under a hand moves in 30 ms steps that run into one another, and the video plays on; it used to begin its sound anew with every change of what an item plays, through 10 ms of silence, and what does not change goes on now. **It is a video's sound and nobody else's:** a camera, a guest and a page of the same name keep theirs as declared, so that no change to a clip opens a microphone; the control plane refuses one that would reach them. A picture has none, and no speaker | §7.4, §8.11, §16.5 | `scene.rs`, `audio.rs`, `audio_control.rs`; `protocol.ts`, `state.ts`, `commands/element.ts`; `ElementInspector.swift`, `ScenePane.swift`, `ShellCommand.swift`, `ShowStateView.swift`, `RunningOrder.swift`; tests: `element_route.rs` (1 new), `view_item_audio.rs` (1 new), `prompt06.rs` (1 new: neither a step nor a hole), `element-route.test.ts` (1 new), `ElementInspectorTests.swift` (1 new), `BoardHandsTests.swift` (1 new), `live-show.e2e.ts` |
| 68 | **A whole story goes into the show in one step** (sheet 3 A7: "reader, voice-over, voice-over+soundbite, package, live toss — each pre-wires scene/audio/graphics"; principles 1, 6 and 10). To read a story over its pictures and then let somebody in them speak took three scenes made one by one, a sound turned off, two graphics typed and three places found in the running order. **S, or a right-click on + SCENE, opens the story's desk** in the scenes' own place, as breaking news does: nothing on the air or next is covered. It says in the order viewers see them what the story shows, a headline is typed, a video or a picture is dropped on its part from the library or from the Finder, and NEXT or AT END (Return) puts all of it in. Five kinds to begin with, in plain words: you reading, you over a video, a video and then they speak, a report, a guest. **A kind is only where it begins:** a click on a part adds another after it or takes it out, up to eight places on the desk, so two people can speak in one story with you between them. **You are seen in the scene you read from**, dressed as it is, and a guest in the scenes the show has for them; only what the show has not is made. What you talk over has its sound off (row 67), who speaks has their name under them, and the headline is up once, where you are first seen. It is one change: one undo takes the whole story back. A part something is missing in keeps the story out, and says what. For it `rundown.add` takes `scenes`, one to twelve of them, all in or none, and a `source` or a `file` of a video may say how it is heard | §16.4 (15) | `protocol.ts`, `state.ts`, `scenes.ts`, `commands/rundown.ts`; `Story.swift` (new), `StoryDesk.swift` (new), `OperateBoard.swift`, `SceneDragging.swift`, `FileDropping.swift`, `RunningOrder.swift`, `SourceDrag.swift`, `FileDrag.swift`, `OperateDesign.swift`, `ShellCommand.swift`, `ShowStateView.swift`; tests: `story.test.ts` (4, new), `StoryTests.swift` (11, new), `BoardHandsTests.swift` (4 new), `live-show.e2e.ts` |
| 69 | **A picture over your shoulder, in a frame that can say something** (the operator, 2026-12-27: "an over-the-shoulder graphics box that can display text and media … needs a fullscreen look too, the same elements at a different position and transform in the scene, so we can move between over-the-shoulder and fullscreen, and a customizable border/frame that can match the show's aesthetic"; sheet 3 B2; principles 7, 9 and 10). There was no such box: a picture could be put in a corner, bare, and a headline was a graphic somewhere else. **Any picture can wear a `frame` now**: an edge, round corners, a panel behind it, a band under its headline, a shadow, a headline and a text, each a part of its own. So it is not one more kind of thing to learn: a camera, a guest, a video, a still, a page and a slideshow wear it alike, and two guests in frames with their names are the double box. Words with no picture are a `card`. **+ on the Scene list has Over the Shoulder**, which puts words, or any picture or video, where nothing else is, to the left or the right of a face; a file from the Finder too. The first key of an open row puts a frame on and takes it off, and the words are typed there. **On the air a line half typed stays on the board** until Return; for what is next, leaving the line is enough. **The place keys take the box to the full screen and back:** picture, band, edge and words each glide to where they will be, laid out for the place they go to, so it is the same element in both. A MOVE from a scene where it is over the shoulder to one where it is the screen does the same. A hand on the monitor gives the box any shape, and the picture keeps its own. A new frame looks as the show's others do, and one press makes them all look like this one. Its letters are the house's own (Inter, in the render node) or the show's. A box with nothing in it is never on the air | §7.19 (new), assumption 11, §16.4, §16.4a (9), §16.5, §19.2.2, §20 | `frame.rs` (new), `render.rs`, `scene.rs`, `entrance.rs`, `text.rs`, `text_prep.rs`, `directive.rs`; `nbe-core` `manifest.rs`, `unbuilt.rs`; `manifest.v0.4.json`; `protocol.ts`, `state.ts`, `scenes.ts`, `commands/element.ts`, `commands/rundown.ts`; `FrameLook.swift` (new), `FrameControls.swift` (new), `ElementInspector.swift`, `ElementHands.swift`, `ScenePane.swift`, `ElementHandsView.swift`, `OperateBoard.swift`, `SceneMaking.swift`, `ShellModel.swift` (two changes let go of at once are both sent), `ShellCommand.swift`, `ShowStateView.swift`; tests: `frame.rs` (10, new), `tests/frames.rs` (7, new: the pixels), `entrance.rs` (1 new), `unbuilt.rs`, `frames.test.ts` (5, new), `FrameLookTests.swift` (11, new), `BoardHandsTests.swift` (4 new), `live-show.e2e.ts` |
| 70 | **A chart of a file of numbers** (the operator, 2026-12-27: "Build both looks: four panels with real units, and one combined chart — the same graphic at two transforms, panels in the OTS box, combined fullscreen, Move between them. Label it a model scenario, not a forecast"; sheet 3 B7; principles 7, 9 and 10). Numbers had to be drawn elsewhere and brought in as a picture, which cannot be read in a small box and full screen both. **A table or a `.json` is a thing of the show now**, like a video: dropped on the board, or taken from the Media side, it is an element of kind `chart`, drawn by the render node for the box it is in. **In panels**, each line has an axis of its own in its own unit; **together**, they are on one, each as a part of its own highest where their units differ, and the chart says so. What the file says must stand under it, and where it is from, is always there, and a line the file keeps off the air is nowhere on the board. **On its row** each line is a key: a press takes it out or puts it back, and the last one stays; under them PANELS and TOGETHER. The colour of a line is its own whatever is beside it. Two cases of a thing ("as usual", "with twice as much") are two colours in panels and a broken and a whole line together. **A MOVE from over the shoulder to the full screen** carries it there: box, axes, letters and lines go on together, and the lines of the one look become those of the other. A chart that comes anew draws its lines from the left. It wears a frame (row 69) like any picture | §7.3, §7.20 (new), §16.4, §16.4a (8, 11), §16.5, §19.2.2, §20 | `nbe-core` `chart.rs` (new: the reader), `unbuilt.rs`, `preflight.rs`; `nbe-engine` `chart.rs` (new: the drawing), `render.rs`, `scene.rs`, `media.rs`, `text_prep.rs`, `entrance.rs`, `frame.rs`, `directive.rs`; `nbe-protocol`, `nbe-preflight`, `manifest.v0.4.json`; `protocol.ts`, `state.ts`, `media.ts`, `package.ts`, `rundown.ts`, `scenes.ts`, `commands/element.ts`, `commands/rundown.ts`; `ChartLook.swift` (new), `ChartKeys.swift` (new), `ElementInspector.swift`, `ScenePane.swift`, `MediaFiles.swift`, `MediaLibrary.swift`, `Story.swift`, `FileDrag.swift`; tests: `chart.rs` in `nbe-core` and in `nbe-engine` (new), `tests/charts.rs` in `nbe-engine` (7, new: the pixels) and in `nbe-preflight` (3, new), `charts.test.ts` (7, new), `ChartLookTests.swift` (new), `BoardHandsTests.swift`, `StoryTests.swift`, `MediaFilesTests.swift`, `live-show.e2e.ts` |
| 71 | **The ticker reads the news** (the operator, 2026-12-27: "I'm going to build my own feed later. For now it just needs to work with RSS generally"; sheet 3 B6: "feed is a source, ticker is element", speed, pause, breaking override; principles 7 and 10). `ticker.setSource` had a source `rss` with nothing behind it, and the ticker was one picture of all its words, twice: a dozen headlines did not fit into it, and any change of them began it anew in the middle of a word. **The operator gives the address of a feed on the board, and its headlines go by.** RSS, Atom and JSON Feed are read, well made or not; what is taken is one line of plain words for each story, never markup. Up to six feeds take turns, are asked again every two minutes for what has changed, and keep their last headlines when a server is down; the board says which, and why. **MY LINES, NEWS and BOTH are three keys** over the list of what goes by, in its order; a line is typed above it, and goes on with Return. Each line has a key that takes it out: a headline that was left out stays out until it is put back, and one's own is in the field again, to be changed. **What comes in waits its turn:** the words a viewer is reading never move or go, unless the operator took that very line out. **BREAKING** goes alone, a red word before it, until it is taken off. A fader says how fast it goes, PAUSE stops it, and it goes by in a row or one headline at a time. A control plane or a render node that starts again has all of it as it was. A show does not say what this Mac reads: a rule, a deck key or a package that names a feed is refused, and no feed leads this Mac into its own network unless the operator typed that very address. | §6.5, §13.2, §13.4.1, §16.7, §16.7a | `belt.rs`, `tests/ticker.rs`; `ticker.ts`, `news.ts`, `feed-reader.ts`, `feed-reach.ts` |
| 72 | **A routine: one key that does several things** (sheet 3 C3: "one button, multi-step sequence (scene+graphic+sound+guest)", "both record-by-doing and build-from-list"; C4: time, an item's start and end, a guest joins, "small set first"; C1: "hold/kill switch always visible, one press stops it"; principles 1, 7 and 10). Going to a break took five presses in the right order, live, and what began by itself was written into the show's file beforehand (§13). **A routine is a list of steps with a number and a name, and it may have a WHEN.** It is made in two ways, and one goes on from the other: WATCH ME, and what the operator does is its steps, with their pauses; or steps are added from a list and taken out. A press runs it, another stops it where it is, and its key says which step it is at. **A WHEN lets it begin by itself:** at a time of day, a while after START, with a scene, after its video, when a guest joins. It is one thing for macros and for triggers: what a hand can start is what can start by itself, to be tried by hand first. **BY THEMSELVES** is one key for all of them, in sight on the board while there is one that could begin: off, none begins and each that began by itself stops where it is. Every step is a command the operator could give, with the same refusals and the same line in the audit log; one that is refused ends the routine, which says at which step and why, for what comes after was meant for the show as that step would have left it. What a routine does begins no routine. No step stops the show, a stream or a take, opens a camera or a page, or says where the show goes: those stay under the operator's hand, and a show may not make a routine, though a key of its may run one. They are kept with the show and are no change to it. A sound that gets loud and a file that appears begin none yet. | §13.4.1, §13.6, §16.10a | `routines.ts`, `commands/routine.ts`, `automation.ts`, `routines.test.ts`; `RoutineDesk.swift` |
| 73 | **The slate stays out of a healthy show, says why it is up, and comes off again** (the operator's fresh-eyes run of 2026-12-28: "the slate can interrupt a healthy show by itself — the Mac falling briefly behind, an on-air camera losing its picture for half a second, taking Guest with nobody connected — and after pressing SLATE I can't return straight to the scene I was on"; principles 1, 4 and 10). **It goes up by itself only when there is nothing else to show.** Three late frames were enough for the watchdog; now the View must have all but stopped for 3 s, moving less than five times a second. A camera or a guest that fills the picture is lost after 3 s without a new one, not 0.5 s, and its last picture stays until then; a camera in a box no longer takes the show down at all, as a guest there already did not. A View that could not be drawn is tried again by itself after a second, and then ever more seldom, instead of waiting for a hand. **SLATE is a switch.** `view.fallback` takes `on: false`: the slate goes, and the scene it was over is there as it was, its clip further on and its microphone never gone. The same key, the scene's own tile, the shield, the key **S** or **BACK TO** on the View do it; a double click counts once. A take still clears it. **It says why.** The tick carries `fallbackBy`, and the board says on the View, by the scenes and at the right what it is for and whether it goes by itself; a slate that goes by itself cannot be pressed away, and says so. The render node reports a change at once, not at its next second. **It is not taken by accident.** A scene that is all one guest who has not joined, or all one camera that gives nothing, says **NO GUEST** or **NO CAMERA** on its tile, and `view.take`, `view.cut` and the T-bar's first move refuse it with the reason; `anyway: true` puts it on all the same, which the board sends at a second press within 5 s. The Stream Deck's FALLBACK key is as it was. The board's key S was the story's, which is **T** now; SLATE stands apart from TO BLACK | 7.14, 10.1, 10.3, 11.5.3, 13.4.1, 16.2, AC-7 | `watchdog.rs`, `render.rs` (`draw_again`, `check_live_loss`), `live.rs`, `state.rs` (`fallback_by`), `directive.rs` (`on_fallback`), `channel.rs`; `state.ts` (`liftSlate`, `notThere`, `requireLiveThere`), `commands/view.ts`, `telemetry.ts`; `Slate.swift`, `OperateBoard.swift`, `OperateDesign.swift`, `Lamps.swift`; tests: `watchdog.rs` (4), `live.rs` (changed), `prompt11_watchdog.rs`, `prompt11_slate.rs`, `prompt04.rs`, `prompt07_spine.rs` (1), `made_scenes.rs`, `slate.test.ts` (7), `SlateTests` (7), `BoardHandsTests` (4), `live-show.e2e.ts` (2, read off the recorded picture), `camera-capture.e2e.ts` |
| 74 | **No press is lost** (the operator's fresh-eyes run of 2026-12-28: "the board loses clicks. A second scene click while the board is still answering the first is dropped silently; a click that slides slightly counts as a drag"; "I think I finally got it by right-clicking the camera's caret icon"; principles 1 and 10). The board sent one command of a kind at a time and threw a second away until the first was answered and the show read again. **What goes to the monitors goes in a lane now**, one press after the other in the order of the hand: a switch pressed right behind a scene takes that scene; of scenes clicked in a row only the last is wanted, and the ones waiting between are left out; the same press again while it is unanswered, or within 0.5 s, is one press. A press refused drops what waits behind it, one that has waited 2 s is not done, and either says so over the scenes, by the scenes' names. The slate waits for nothing and empties the lane. The board shows a press at once: the scene is green when it is clicked, gold when the show says that it is on air. Every other command is sent when it is pressed; only the same one, unanswered, is the same press (a sound, a slide, a page's key and undo count each time). **What is on the monitors is the newest word of the two that say it**, the state change or the tick: the older tick had put a scene back for a moment, and a scene just off the air was still "on air already". **A press that slides is a press**: only what leaves its tile by more than a hair, or is thrown well past it, is carried. The camera's and the microphone's device is a field of its own beside what carries the input, and any click opens it. The board's keys work with the soundboard's window in front, and a click from another window does what it is on (macOS 15) | — | `PressLane.swift` (`PressLane`, `Slip`, `Refusal`), `ShellModel.swift` (`press`, `monitors`, `ahead`, `refused`), `OperateBoard.swift`, `SceneDragging.swift` (`Draggable`, `FirstClick`), `OperateZones.swift` (`DeviceField`), `Soundboard.swift`; tests: `LostClicksTests` (11), `BoardHandsTests` (4), `StreamPlacesTests` (1, changed), `InputFoldTests` (changed) |
| 75 | **The switches are never dead** (the operator's fresh-eyes run of 2026-12-28: "Every take empties the Preview and the transition switches stay dead until another scene is picked, with nothing saying so"; "any show change, transition or manipulation should be 1–3 clicks away — 1–2 preferable"; principles 1, 3, 4 and 10). **After a take the next scene is in the Preview.** `view.take`, `view.cut` and `view.tbar` take `ready: "next"`: in the same change of state the control plane stages the next item of the order that can be shown, or after the last one the item that went off, and the render node has it with the take (`thenPreview`). It is never one that is skipped, missing, failed, waiting for its file, or whose guest or camera is not there, and never puts out a scene that waits there already. A take that does not say (a rule, the deck) does as the last one that did. The board says it on every take, so a show in its order is one press a scene. **A hasty second press airs nothing**: while a scene is still coming on, another take counts only if the hand has put a scene in the Preview since. **The Preview has its own key**, PUT ON AIR, with the transition that the space bar uses written on it. With nothing in the Preview the bar says PICK A SCENE, its keys are faint, and a press says what to do. **What a click does is said for as long as it is so**: with the Preview off the scenes are framed in red under A CLICK GOES ON AIR; the shield turns the Preview on and never off, and the app starts with it on. A scene's menu begins with Preview and Put on Air | 16.2 | `state.ts` (`nextUp`, `keepNext`, `stage`), `commands/view.ts`, `protocol.ts`; `nbe-protocol` (`TakePayload.then_preview`), `directive.rs` (`stage`); `ShellCommand.swift`, `PressLane.swift`, `RunningOrder.swift` (`follows`), `OperateBoard.swift`, `Lamps.swift`; tests: `next-up.test.ts` (7), `tbar.rs` (1), `LostClicksTests` (3), `BoardHandsTests` (4), `LampsTests`, `OperateDesignTests`, `SlateTests` (changed) |
| 76 | **Panels that stay where they are** (the operator's fresh-eyes run of 2026-12-28: "the panels … aren't well thought out yet: the left still says IN at the top, from the old inputs-left/outputs-right plan … Weigh both; the mockup is still closer to what I want in many ways"; principles 1, 6, 9 and 10). **The scenes have the whole foot of the window**, 78 to 124 points high, and are the one place that puts a scene in the Preview: a scene is 120 to 230 points wide, with its number (its key), its name, its state, and a small picture of it, as a monitor last showed it or, until one has, its elements where they are by their symbols. The operator's thought of scenes at the bottom left was weighed against it: there they are the farthest from the Preview and the switches, in a column a third as wide, and every take would be two journeys of the hand. **Each side is two panels.** Left: INPUTS, in a share of its own, and under it what the scene in the hand is made of, which was one tab of seven in the library. Right: the show, the stream and the recording, each in a place that no state changes the size of, SOUND and ZOOM, MEET as two keys that open what is set up before a show, one line for what needs the operator ("Nothing needs you" when nothing does), and the library (Sounds, Media, Graphics, Overlays, Routines, Chat). The microphone never folds. **A whole story is put together in the scene's panel**, one part under the other, and breaking news in the library's, each with a cross to close it: the scenes stay in sight, where both had stood over them, and so does the Media that a story takes its videos from. The show starts by its key, not by a click anywhere on the View | — | `OperateDesign.swift` (`OperateLayout`, `OutPlan`, `SceneGrid`, `InputFold`), `ScenePlan.swift`, `Story.swift` (`StoryDeskPlan`), `OperateBoard.swift` (`SceneStrip`), `ScenePictures.swift`, `OperateZones.swift` (`LeftColumn`, `OutColumn`, `NoticePlace`, `LibraryPanel`), `StoryDesk.swift`, `SceneDragging.swift` (`BreakingDesk`); tests: `OperateDesignTests`, `InputFoldTests`, `StoryTests`, `RunningOrderTests`, `ScenePlanTests` (3), `BoardHandsTests` (changed) |
| 77 | **Fast recall: G, eight slots and C** (the operator's word of 2026-12-29, from the research into how broadcast newsrooms recall things: "recall shouldn't be a list or a search box … G shows the current scene's graphic and takes it down again; eight fixed slots — Q W E R and U I O P — always in view, filled before the show; C clears every graphic put up by hand"; sheet 3 B9; principles 1, 6 and 10). A strip along the foot of the board, under the scenes, 34 to 46 points high, whose ten keys lie as they lie under the hands: Q W E R, G, C, U I O P. **One rule**: what covers the whole picture (a video, a picture, a scene) goes to the Preview; what goes over the picture (a graphic, an overlay), a sound and a routine go at once, and the same key takes them off. **G** is the first graphic of the scene on air (`rundown.graphic`), up and down; what it took down it knows, and brings back with that scene, so that it leaves with it. A graphic whose seconds are over comes back for as long (`graphic.show`). A scene without one and with a guest has the guest's name; a guest without a name has it said. A graphic of the same template that is up by hand is taken down first: never two names. **C** hides every graphic up over the scenes, breaking news, and what G gave to the scene; the scene's own, the logo and the clock stay. **A slot** shows its key, its symbol and its words, gold on air, green in the Preview, dark when its thing has left the show or its file is missing (a press then looks for the file). It is filled by a click on it, by carrying (from the library, the scenes, another slot, which then change places) and by Put in Slot in the library's menus; kept on this Mac by the show's folder; empty for a new show; and ordered by nobody but the operator. A key pressed twice within 0.7 s is one press. **Typing is no press**: while a field has the keys the strip says KEYS ARE TYPING; a letter within 0.15 s of another, or within 0.7 s of a field that went away without Return, Tab or Escape, does nothing. The first letter of such a run acts still: there is no telling it from a press that is meant. No page numbers, no search on the air, no voice. The strip is under the scenes and not over the library because its keys are under the number keys on the keyboard as it is under the scenes with those numbers. **The smallest window is 1180×760** (it was 1024×680): every side of the library is whole there | — | `Slots.swift` (`RecallSlot`, `SceneGraphic`, `ClearGraphics`, `SlotStore`, `SlotStrip`, `TypingGuard`), `SlotRow.swift`, `OperateDesign.swift` (`OperateLayout`, `OutPlan`, `BoardKey`), `SceneGraphics.swift` (`GraphicsPlan`), `OperateBoard.swift`, `OperateZones.swift`, `SceneDragging.swift`; tests: `SlotsTests` (15), `BoardHandsTests` (6), `OperateDesignTests`, `RunningOrderTests` |
| 78 | **Nothing reaches the air by a hand that strays** (the operator's fresh-eyes findings of 2026-12-28, and the review with them: "The Preview protects scene changes and nothing else"; the word of 2026-12-29: "viewer messages in two presses"; principles 4 and 10). With the Preview on, **what the scene on the air is made of is locked**: its list is dim and takes no press and no drop until **UNLOCK**, where ADD is for a scene that is not on the air, is pressed; a press on the list lights that key. Unlocked, the list has a red edge and the scene's own key says so; a press on that locks it again, and it locks itself when another item comes on the View. A scene that is in the one on the air is locked with it, and so is EVERY SCENE for an element the viewers see. With the Preview off nothing is locked: the board says in red that every click goes to the air. **One red edge** is on every key, wherever it is, that puts something into the picture on the air at once: a graphic's SHOW, a kept graphic, an overlay, G, a slot that is one of these, a message that is lined up; the switches beside the Preview are for nothing else and wear none, and neither do the sounds. **A viewer's message takes two presses**: the first lines it up (green, the list stands still, "PRESS AGAIN: ON AIR"), the second puts it on the air; two within 0.4 s are one, and Escape, another message or another side of the library lets go. **THIS SCENE and EVERY SCENE** are two keys of which one is lit. **An added scene leaves the show from the Preview**: until now ⌘Z right after ADD was refused, because ADD had put the scene there; what was in the Preview before it is back (§16.2, rule 2). | §16.2 | `LiveLock.swift`, `ScenePane.swift`, `ChatPane.swift`, `Chat.swift`, `BoardControls.swift`, `Slots.swift`, `state.ts`, `commands/rundown.ts`, `directive.rs`; tests `LiveLockTests.swift`, `ChatTests.swift`, `BoardHandsTests.swift`, `rundown.test.ts`, `added_items.rs` |
| 79 | **What a hand looks for is in sight** (the operator's fresh-eyes findings of 2026-12-28, and the review with them; principles 1, 6 and 10). **The bar along the top tells and changes nothing**: a press on a mark says where its keys are, and no press there mutes, stops or ends anything any more. Its lights are drawn, not letters. **What was behind a right click is a key**: the show's LENGTH, the VOICE of the microphone (its gate, its evenness), what the space bar does (a field beside SPACE), a fader's number, and every setting of an element, each in one list with RESET. **A key that can be held says so** ("HOLD: COUGH"). **Going live takes two presses**, as ending it does. **A guest is invited by one press**: INVITE makes the engine wait for them, mints the link and copies it; COPY INVITE gives the same link while it is good for five minutes more, or a new one; CANCEL and DROP end the wait or the call **and every link minted for that guest** (§9.6.1, §16.9: until now an invite went on being good after the guest was dropped). A guest who may be heard has MUTE and a fader, seen or not. A live input that never gave a picture (`ageMs` −1) was read as one that just had: it is not. | §9.6.1, §16.9 | `Lamps.swift`, `TopBarView.swift`, `OperateBoard.swift`, `OperateZones.swift`, `OperateDesign.swift`, `OperateControls.swift`, `BoardControls.swift`, `ElementInspector.swift`, `ScenePane.swift`, `Telemetry.swift`, `guest-links.ts`, `commands/guest.ts`; tests `BoardHandsTests.swift`, `InputFoldTests.swift`, `OperateDesignTests.swift`, `OperateControlsTests.swift`, `guest-links.test.ts`, `guest-whip.e2e.ts` |
| 80 | **The T-bar comes back** (the operator's fresh-eyes findings of 2026-12-28, G16 of the review: "Drag it partway, change their mind, let go … Intuitive: let go early and it returns"). The bar went one way and stayed where it was let go, with two pictures half over each other on the air. Now it goes both ways with the hand, and the hand that leaves it ends the matter: **let go before half, the picture goes back by itself; from half on, it is finished**, each in the time its switch takes for the way that is left, a second at most. A mark stands at half, and while the hand is on the bar the words over the switches say which it will be ("LET GO: BACK", "LET GO: ON AIR"). What comes back is on the View as if it had never left: since the frame it went on air, with its sound, its captions and its end, and what was coming waits in the Preview again. It is as it is now: a stopped item comes back stopped and silent, under the slate it says nothing until the slate goes, and one that has failed or gone missing since does not come back: then letting go finishes. With the slate up the bar is refused: there is one picture. **Found with it:** a stopped item put to another by a mix jumped ahead to where it would have been, since the take dropped its hold first: it goes out as the picture it holds. And a clip given up on in the scene that goes off the View was reported as the failure of the one coming on, and silenced it. | §13.4.1, §16.2 | `scene.rs`, `directive.rs`, `render.rs`, `protocol.ts`, `state.ts`, `commands/view.ts`, `automation.ts`, `server.ts`, `OperateDesign.swift`, `OperateBoard.swift`, `ShellModel.swift`, `ShellCommand.swift`; tests `tbar.rs`, `clip_retry.rs`, `record_captions.rs`, `scene_graphics.rs`, `tbar.test.ts`, `automation.test.ts`, `BoardHandsTests.swift`, `OperateDesignTests.swift` |
| 81 | **A dropped guest's call ends where it is held** (found by the review of row 79's change). `guest.disconnect` ended the engine's reading of the guest and their invites, and left the call at the media server: the guest's page still said they were connected, their camera still arrived on this Mac, and whoever was next waited for under the same name found the last caller in the show. Now the control plane ends it, by one rule: **a call stays only while the invite it came in with does.** The media server names each call when it asks for admission, and lists its calls by the same name; after `guest.disconnect` those of the guest are ended, tried again until they are, and at `guest.connect` whatever was left behind, never a guest who came in early on the new invite; an invite withdrawn by `guest.revokeLink` takes its calls with it. A guest is read only from the place of their own name (`whipUrl` is `/<guestId>/whip` at the media server, else `E_BAD_PAYLOAD`), so that DROP ends the call that is seen; and a name that is another's place (a path below, the program's own, or another guest's return) is nobody's. While the media server cannot say that they have ended, nobody is let in by that name (`E_FORBIDDEN_STATE`). Its API is turned on for this by `scripts/nbe up`, on this machine alone (`NBE_MEDIA_API_PORT`, 9997), and its admission hook lets in only the control plane, by a secret made at each start and written nowhere. The guest's page says that the call is over. | §9.6.1, §16.9 | `guest-calls.ts`, `guest-links.ts`, `commands/guest.ts`, `server.ts`, `index.ts`, `portal.js`, `scripts/nbe`, `scripts/nbe-build`, `scripts/mediamtx-first-show.yml`; tests `guest-calls.test.ts`, `launcher.test.ts`, `mediamtx-config.test.ts`, `guest-whip.e2e.ts` |
| 82 | **Something of the show, by its name** (the operator's word of 2026-12-29: "search only fills slots and the Preview, never goes straight to air"; sheet 3 B9). The key / or Command-F opens a field in the library's place: a few letters of a name, or a scene's or a routine's number, and the nearest are listed with their pictures. **Each line says where it goes, and Return and a click do that**: what covers the whole picture goes to the Preview; everything else, and all of it while the Preview is off, goes on the first of the eight keys that is empty, and never throws one out. A slot's own menu opens it for that key. A line can be carried, as from the library. Nothing found here can go on the air from here, whatever the board is set to. What is typed in the first moment after / is a name already, though its field may not have the keyboard yet: "/sam" is no slate and no mute. Escape puts the library back, and the next key is a key. | — | `Finding.swift`, `FindDesk.swift`, `Slots.swift`, `OperateDesign.swift`, `OperateBoard.swift`, `OperateZones.swift`, `SlotRow.swift`; tests `FindingTests`, `BoardHandsTests` |
| 83 | **Captions go out in the stream** (sheet 3 B8: "both script and speech-to-text, switchable"; the operator, 2026-12-27: "one output serves both platforms — CEA-608 embedded in every frame", "keep a time for each word, and DUMP must drop captions too"). NBE wrote captions beside the take and served them beside the stream; no viewer of YouTube or Twitch ever saw one. **`captions.set` puts them inside the stream's own pictures:** channel CC1 of CEA-608, in each picture's SEI user data (ATSC A/53) before its first slice, the one form both read. What receivers are strict about is kept: caption data with every picture, in silence too; one pair of characters each 1/30 s, never a sentence at once; every code twice; a caption is loaded where nobody sees it, shown whole, and erased at its end, at a DUMP, when they are switched off, and before the stream's last picture. Rows are of 32 letters whatever the source's own breaks, a letter the set has not is a plain one, and they stand at the foot or, clear of a lower third and a ticker, at the top. **They go in as a picture leaves,** after the stream's delay: with a delay a caption that was written late is on the picture it belongs to; with none it is late by the time it takes to send. Each place the stream goes to has its own, and a picture that is shed for one place loses it no letter. The show's own captions are known ahead and are on time without a delay. **A caption may carry when each of its words was said** (`caption.cue` `words`). DUMP takes every caption with a word said in what was held, half a second on each side, also one that is heard of only after it; of one without word times, its time on the screen counts. The take keeps its sound and so its captions. The recording and the Preview carry none, and nothing is drawn into the picture. Off until the operator says so: a stream marked as captioned with none in it takes a viewer's automatic ones away. | §10.6, §16.0, §16.11, §13.4.1, §13.11 | `crates/nbe-engine/src/record/{cea608,captions,stream}.rs`, `packages/control-plane/src/captions.ts`, `apps/nbe-macos` |
| 84 | **A video plays from its first picture each time you show it** (sheet 3 C7: "Auto behaviours per element: restart on active, hide on end, deactivate when hidden … adopt in inspector"; principles 8 and 10). A clip began with its scene, whatever the hand did: one that waited in a scene, hidden, and was shown when the talk came to it was seen where it would have been by then, and past its length as its last picture, frozen, without a sound. **Now a video begins when it is shown**, picture and sound, however it was: with its scene, by its eye, with its group, or by a new file in its place; in the Preview, and in a scene that is stopped, it waits on its first picture. Nothing is to be set for that, and what is hidden is neither read nor heard. **What it does after its last picture is one key** on its open row: THEN STOPS, THEN HIDES or THEN REPEATS (`atEnd`, §12.8.2). HIDES goes as the element leaves, and its frame with it; REPEATS goes round with its sound, and a scene made of such a clip has no end by itself. **Its row says how much is left** while it is on the air ("0:12 left"), and then has a key of its own that plays it once more. The render node says since when each clip plays (`clips`, §5.4.1), and one that starts anew goes on where each was. | 5.4.1, 5.9.4, 7.4, 12.8.1, 12.8.2, 16.4a, 16.5, 20 | `crates/nbe-engine/src/clips.rs`, `src/entrance.rs`, `src/scene.rs`, `src/render.rs`, `src/audio.rs`, `src/directive.rs`, `src/channel.rs`; `crates/nbe-protocol/src/lib.rs`; `packages/control-plane/src/protocol.ts`, `src/state.ts`, `src/server.ts`, `src/commands/element.ts`; `schemas/manifest.v0.4.json`; `apps/nbe-macos/Sources/NBEShell/ClipPlay.swift`, `NBEOperatorShell/ScenePane.swift`; `docs/run-your-show.md`; tests: `crates/nbe-engine/tests/clips.rs`, `crates/nbe-protocol/tests/mirror.rs`, `packages/control-plane/src/clips.test.ts`, `apps/nbe-macos/Tests/NBEProtocolTests/ClipPlayTests.swift`, `BoardHandsTests.swift` |
| 85 | **What you say becomes captions** (sheet 3 B8: "both script and speech-to-text, switchable"; the operator, 2026-12-27: "run it on the show Mac, but keep it off until it passes the benchmark"; "cloud is out for live, because it hears my words before DUMP can remove them"). A show's captions had to be written before it. **`captions.set { hear: true }` has the operator's microphone written down while the show runs,** and what was said goes the way of `caption.cue`: into the take, the live document and the stream, with the time of each word, so a DUMP takes it too. A program of its own writes it, on this Mac (`NBE_SCRIBE_BIN`; `scripts/nbe fetch-scribe` puts it there: sherpa-onnx with a small streaming model for English, one thread, behind everything the show does). It gets the microphone's bus as the audience has it: what is said into a muted microphone or to a guest alone is never in it, nor what the show plays. Slow, stuck or gone, it costs the show nothing: only its captions wait, and it is started again. **Off until the operator turns it on**, from the menu of CC, where the last words stand once it hears, and how it is with it. | 5.4.1, 10.6, 10.6.1, 16.11 | `crates/nbe-engine/src/hear.rs`, `src/audio.rs`, `src/audio_driver.rs`, `src/channel.rs`, `src/directive.rs`; `crates/nbe-protocol/src/lib.rs`; `packages/control-plane/src/heard.ts`, `src/protocol.ts`, `src/state.ts`, `src/server.ts`; `scripts/nbe`, `scripts/nbe-scribe`, `scripts/nbe-scribe.py`, `scripts/nbe-scribe.txt`; `apps/nbe-macos`; `docs/run-your-show.md`; tests: `crates/nbe-engine/tests/hear.rs`, `crates/nbe-protocol/tests/mirror.rs`, `packages/control-plane/src/heard.test.ts`, `apps/nbe-macos/Tests/NBEProtocolTests` |
| 86 | **Something behind somebody, where the wall was** (the operator, 2026-12-27: "Background: when the camera is chroma-keyed, the layer behind it displaying images, videos, loops"; principles 7 and 10). A wall came out with one press, and what then showed was black: to put a picture there was to add it, which put it in a corner in front, send it to the back, make it full, and, of a video, turn its sound off and have it repeat. **BEHIND**, at the end of the line the wall is taken out on, lists the show's pictures and videos, and a file of the operator's: one press opens it and one more puts it there. **It covers the whole View**, whatever its shape: `fill` on a new element of `scene.set` and `rundown.add`, the picture as large as nothing of the View is left, in the middle. **A video goes round without a sound**: `atEnd`, which a new video may now come with, and `audio`. Another takes the place of the one that is there; **Nothing** takes it out; each is one step back with ⌘Z. It goes in front of the first thing that covers the View already, else behind everything; two people whose walls are both out have one thing behind them, and somebody in a group has it behind the group. `atEnd` is refused of what is no video, and `fill` of a chart, of what is no file, and beside a `box` or a `frame` (`E_BAD_PAYLOAD`). | §16.4a | `scenes.ts`, `protocol.ts`, `state.ts` (`placedIn`), `scene.rs` (`placed_in`), `Behind.swift`, `ScenePane.swift`; `behind.test.ts`, `entrance.rs` (`a_picture_that_fills_covers_its_place`), `BehindTests`, `BoardHandsTests` |
| 87 | **What is see-through in a file is see-through in the show** (the operator, 2026-12-27: "alpha'd videos and DJ items" in the foreground). A video dropped onto the board was decoded to 4:2:0, which has no transparency: an animated lower third came up on black. And of the show's own see-through clips only one kind was right: macOS hands ProRes 4444 over with colours as if nothing were seen through them, and HEVC with alpha with the transparency in them already, which was drawn as if it were not and came out dark. **A dropped see-through video is decoded to RGBA**, any other to 4:2:0 as before. **Which kind it is, its file says** (`AlphaChannelMode`), and the pictures of files, still ones too, lie on the graphics card with their transparency in their colours: an edge that is enlarged or made smaller goes from its colour to nothing and not by way of black. One too large for this Mac to decode as it is is made the View's size as HEVC with alpha. | §12.8.1 | `nbe-decode/src/lib.rs` (`SeeThrough`, `premultiply`), `scene.rs`, `render.rs` (`COMPOSED`), `MediaFiles.swift`; `normalized.rs`, `made_scenes.rs` (`what_is_seen_through_in_a_file_is_seen_through_in_the_show`), `MediaFilesTests` |
| 88 | **A web page is laid over the picture** (the operator, 2026-12-27: "Foreground: … alpha'd videos and DJ items"; principles 7, 10 and 11). Alert boxes, what a DJ plays, a chat, a counter: streamers put them on the air as web pages with nothing behind them, and in NBE each came with a sheet of white, which a browser lays under every page. **One key on the page's row takes the page's background away, and gives it back**: what is on the page stays, what is behind it in the scene shows. The page is then drawn at the picture's own size, as those pages are made to be. **NBE keeps that for the address**: opened again, on another day or in another show, it comes as it was left, and any other address comes with its background; what is kept is a digest, since such an address holds a private key. A window or a screen of this Mac is shown as it is. Until its first page is there a web page is nothing at all, where it was a black picture; and a window with round corners has no dark line along them. | 5.9.4, 10.1, 16.9a | `page.rs`, `live.rs`, `directive.rs`, `render.rs`, `commands/browser.ts`, `state.ts`, `persistence.ts`, `PageHost.swift`, `Fill.swift`, `WebPageRow.swift` |
| 89 | **What the presenter reads is under the camera** (sheet 3 A9: "editable in panel … a mini slide-down window top-centre below the built-in camera"; the operator, 2026-12-27: "One file, txt or md"; principles 1 and 10). There was nothing to read from. **PROMPTER**, over the microphone, and ⇧⌘P let a small window down under the built-in camera with the text of one file. **A line with `#` and a scene's name begins that scene's words**: when the scene goes on air the text is there, and a scene that comes twice has its own words each time. **It goes on while the presenter talks and waits while they do not**, at a pace they set, by the level of the microphone in the mix, so there is nothing to press; HOLD stops it, and a hand on the trackpad moves it. EDIT types in it, saved as it is typed; what another program writes into the file is there within a second, the line being read stays where it is, and where both have changed it both are kept. A new script has the name of every scene in it. The window takes the keyboard only while something is typed in it. It is the board's alone: nothing of it is in the show. | — | `Prompter.swift`, `PrompterWindow.swift`; `PrompterTests` |
| 90 | **A guest without a camera is a guest** (sheet 2 B10: "same portal, camera optional"; principles 1 and 10). The guest's page asked for a camera and a microphone at once, so who had no camera, or did not let the page have it, could not join at all; and one who sent sound alone was a lost picture: the slate came down over the show while they spoke. Now the page joins with the microphone alone when no camera can be opened, says so, and has **No camera, only my voice** beside the cameras for who would rather not be seen. In the show they have a picture all the same: **their name, and bars that go with their voice**, in the box, the frame and the scenes that a guest's picture has. It is there as long as their sound comes, and gives way to their camera when that comes; they are looked at for one every 30 s. The name is the one the operator gave them on the board (the invite takes it along), and **a guest renamed is renamed for the viewers at once**; one without a name has the bars alone, never "Guest 1" or an id. `guest.placeholder` is built for this, with `name`; a picture of the show's in a guest's place is refused as before. An engine that starts again has the name they have then. | §16.9, §9.6 | `voice_card.rs`, `guest.rs` (`voice_alone`, `sounding`, `LOOK_AGAIN`), `live.rs` (`guest_names`), `directive.rs`; `commands/guest.ts`, `protocol.ts`, `server.ts`; `guest-portal/`; `ShellCommand.swift`, `OperateDesign.swift` (`InputNames.told`), `OperateZones.swift`, `OperateBoard.swift`; tests `voice_card.rs` (5), `guest_children.rs`, `truthful-commands.test.ts` (+1), `guest-whip.e2e.ts` (+1), `OperateDesignTests` (+1) |
| 91 | **A recording has every voice of the show on a track of its own** (sheet 2 A8, sheet 4 B2: stems; principle 11). A take had the finished mix alone: a sound that was too loud over a guest, or a cough, was in it for good. Now each take has, beside the whole show's sound, **a track for the microphone, one for videos and web pages, one for music, one for the show's sounds, and one for each guest by their name**, in the one file. The whole is the first and the only one that is turned on, and the others are its alternates, so a player and an upload have the show as it was and an editor finds the parts, named. **A part is what it gave the show**: after its fader, its mute and the music's ducking, before the master's level, compressor and limiter; so what was muted on the air, by itself or with the whole show, is in no track, and the parts add up to the show before its master. (The captions that are written from the microphone, row 85, heard it through a mute of the whole show; they no longer do.) All are as long as the picture, silent where a part gave nothing. The tracks are fixed as the take begins: a guest the show has no place for, who comes later, is on the last one, with any other such guest. There is nothing to turn on. The stream is as it was. | §9.3 | `record/writer.rs` (`create_with_parts`, `push_sound`), `record/audio_tap.rs` (`Part`, `PartOf`), `record/thread.rs`, `record/align.rs` (`take_exactly`), `audio.rs`, `directive.rs` (`take_parts`), `scene.rs` (`guest_ids`); tests `record_parts.rs` (4), `align.rs` (+1) |
| 92 | **A guest who joins is backstage, and nobody hears them until they are in the show** (sheet 2 A6: "element audible when its scene/element is on View", adopted; B2: lobby, one click to stage; B3: approve to join; principle 10: a dangerous thing is never an accident). A guest's voice was open to the viewers and to the other guests from the moment their browser connected, whatever was on the air: somebody who greeted the room, or was still finding their microphone, was heard over the show, while their own page said that the operator puts them on air. Now a guest who joins hears the show, can be talked to, and is heard by nobody. **What puts them in the show is what the operator does anyway: the first time the viewers see them, they are heard**, with a take, a cut, the T-bar, or by joining a scene that is on the View already. From then on they stay in the show, over a clip or another scene, as a voice does. **LET IN**, on their row where MUTE is afterwards, lets them in by voice alone; **Send Backstage** in the row's menu puts them out again, and not from under the viewers' eyes. Their row says where they are, and its line shows their voice arriving while nobody hears it. MUTE is a thing of its own and stays as it was set. A take that is given back at the T-bar, or that the render node refuses, puts back who was in with it. **Held or tapped, TALK is now a word aside that goes both ways**: the operator hears whom they talk to in this Mac's own sound, backstage or muted, and nobody else does. A routine that a hand begins may let a guest in, and any routine may send one backstage; a show's own rules and deck keys may do neither | §5.9.4, §8.5.1, §8.6.4, §10.1, §16.9, §16.10a, §13.4.1, Appendix A | `audio.rs` (`Bus::door`, `let_guest_in`, `GUEST_IN`), `audio_control.rs` (`LetGuestIn`), `directive.rs` (`letIn` of any directive, `on_resync`); `state.ts` (`openDoors`, `whoIsSeenIn`), `dispatch.ts`, `commands/guest.ts` (`guest.backstage`), `server.ts` (the re-issue), `routines.ts` (`wellBegun`), `companion-bridge.ts`, `nbe-preflight`; `OperateDesign.swift` (`Inputs`), `OperateZones.swift` (`LetInKey`), `RoutineDesk.swift`; tests `backstage.test.ts` (7), `routines.test.ts` (1), `own_mic.rs` (4), `guest-whip.e2e.ts` (+1), `OperateDesignTests.swift` (+2), `BoardHandsTests.swift` (+1), and one line each for a show's rules and deck keys |
| 93 | **A guest can see where they stand** (sheet 2 B2: lobby; B3: "text message"; principles 1 and 10). Once they had pressed JOIN, a guest's page said "You are connected. The operator puts you on air", and nothing after that: they could not know that they were seen, that they were next, or that nobody heard them, and their own picture was gone from the page. Now it says, as large as a phone allows, **BACKSTAGE**, **STAND BY** in green when the scene in the Preview shows them, and **YOU ARE ON THE AIR** in gold; whether the viewers hear them, whether the show or they themselves have muted them, and, while the operator talks to them, whether the viewers hear their answer. It changes with the show, not half a minute later: the page's question is held until the answer is another (§9.6.1). It is told of them alone: nothing of the show's order, of other guests or of what is said about them. **The operator can write to them**: a right-click on the guest's name has the cards a floor manager holds up ("Please wrap up"), two presses to their screen; the opened row has them too, with a line of one's own; and the row says what the guest reads until it is taken away (`guest.message`, §16.9); a routine may do it, a show's own rule or deck key may not. Their picture and their level stay on the page, and another camera or microphone can be chosen in the middle of the show without a new call. A phone's screen stays on, since one that goes dark stops its camera. A dropped guest is told so at once | §9.6.1; §13.4.1; §13.6 item 2; §16.9 | `guest-stand.ts` (new), `guest-portal.ts`, `guest-links.ts` (`holds`), `state.ts` (`guestStand`), `commands/guest.ts`, `server.ts`, `guest-portal/` (the page), `companion-bridge.ts`, `nbe-preflight`; `GuestWords.swift` (new), `OperateZones.swift` (`GuestWordsField`), `RoutineDesk.swift`; tests `guest-stand.test.ts` (6), `guest-portal.e2e.ts` (1), `GuestWordsTests` (2), `InputFoldTests`, `BoardHandsTests` (1) |
| 94 | **Every guest is recorded in a file of their own** (sheet 2 B12: "guest ISO recording (clean feed per guest)"; sheet 4 B2: "ISO recording per element/guest", both adopted; principle 11). A take had the guests in the show's picture and nowhere else: under a lower third, in a corner, or not at all while the View showed something else, and a cut could not be mended afterwards. Now **REC writes, beside the show's file, one for each guest who is there**, named after them: their picture whole, 1280x720, as it arrived, and their voice as it arrived, before the fader, the mute and the door that keeps them backstage. Each is exactly as long as the show's, so that an editor lays one over the other and they are in step: black and silent until the guest came, while no picture of theirs came, and after they went; who comes back goes on in the same file. **The show's own recording comes first**: with less than 4 GiB free a guest's file is not begun and under 2 GiB it ends, a file that cannot be written ends alone, and none of it holds up the render node or the take. The board says how many are being written and, if one is not, whose and why (`record.guest`). **A guest is told**: before JOIN that the show may record them, and by a red dot on their page for as long as it does, backstage too. A recording is never written over: a second file of one name has a number. The minutes of room left count these files, and the tracks of row 91, which they had left out | §9.3, §9.3.3 (new); §9.6.1; §10.1.1; §10.1.2 | `record/own.rs` (new), `record/writer.rs` (`create_titled`, `create_new`), `record/session.rs`, `record/thread.rs` (`Span`), `live.rs` (`copy_to`), `audio.rs` (`tap_guest`), `state.rs` (`detach_take`), `directive.rs` (`record_guest`), `encode.rs` (`encode_bgra_at`), `nbe-protocol` (`RecordGuestLine`); `alerts.ts`, `state.ts` (`isRecorded`), `guest-stand.ts`, `guest-portal/`; `Lamps.swift` (`RecordRoom.guests`), `AlertMeaning.swift`; tests `guest_files.rs` (5), `prompt09_review.rs` (+1), `guest-whip.e2e.ts` (+1), `guest-stand.test.ts` (+1), `alerts.test.ts` (+1), `LampsTests.swift` (+1) |

v0.4.45 — **drafted by engineering under the operator's goal of 2026-12-18
("enable me to run my show": assemble everything needed to operate a real
live show in the Swift app, build what is missing, merge as you go); each row
ratified by the merge of the PR that built it. The rows are what running the
operator's own show package, `shows/live_show`, turned up.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **A guest with no frames keeps the program unless it fills the frame** (§11.5 as the render node draws it). Every live source on the View with no frame for 500 ms put the whole View on the fallback slate, wherever it sat: taking a two-shot before the guest joined, or a guest dropping out of one, slated the host's camera, the background and every overlay. §11.5 asks for a placeholder in the guest's place, and the slate only when the guest is the only meaningful source. **The rule now:** a camera with no frames takes the slate, as before (§10's live-item failure). A guest with no frames takes it only when one of its layers on the View fills the frame (within a hundredth on each edge): then the guest is the picture. A guest in a box draws nothing until frames arrive, and the rest of the View stays on air. No placeholder picture is drawn yet; the box shows what is beneath it. | 11.5 | `live.rs` `loss_takes_the_slate`; unit tests `a_boxed_guest_with_no_frames_keeps_the_program`, `a_lost_full_frame_guest_takes_the_slate`; `live-show.e2e.ts` |
| 2 | **The wall clock reads the host's local time.** A `wall` clock drew seconds since the Unix epoch modulo a day, which is UTC: the live show's first run aired 05:52 at 21:52 in California. The face now adds the host's offset from UTC at the moment drawn (`localtime_r`: the system's time zone, daylight saving by date). A declared `timezone` is still accepted and not applied. | 7.3, 16.13 | `nbe-decode::local_time`; `tests/wall_clock_local.rs` |
| 3 | **The operator runs the show from the board window (`--operate`).** The board (Board v2) was read-only beside the deck (the ruling of 2026-12-04); the goal of 2026-12-18 puts the operator at the Swift app. With `--operate` the same board's controls are live: a rundown click sets NEXT (`preview.set`), a double click cuts (`view.cut`); CUT, MIX and WIPE take, TO BLACK and SLATE act on the View; START and STOP the show; REC and STREAM; a pad per sound; each graphic template's fields with SHOW and HIDE (a breaking banner through `breaking.*`); each overlay on or off; the ticker's items typed (the manual ticker); each guest's CONNECT, MUTE and a NEW LINK. No key without a modifier sends a command (the panels take typing). It connects as **admin**: §16.0 gives `show.start` to admin alone and `guest.connect`/`guest.link` to the producer, and one person runs this show, holding every role. `--board` is unchanged: read-only, monitor. `scripts/nbe up` opens the operating board and loads `shows/live_show`; `--read-only-board` opens the monitor's window. | 5.6, 16.0, 17.1 | `BoardControls.swift`, `OperateControls.swift`; `OperateControlsTests`; `OperateLiveTests` (every control, as admin, against a real control plane and engine with `shows/live_show`: the take, the overlays, the typed ticker, each graphic and the banner, TO BLACK, SLATE cleared by the next take, a pad, the guest's link, connect and mute); `launcher.test.ts` |
| 4 | **`show.getState` names what an operator surface offers** (the PROPOSAL command, additive): `sounds`, the package's audio assets in manifest order; `guestIds`, each guest a scene names, once (read off the scenes' own elements, as the item's live sources are); each template's declared `fields` (`name`, `label`); `visibleOverlays` and `ftbActive` as before. | 16 (proposal) | `show-get-state.test.ts`; `live-show.e2e.ts` (the real loader on the real package) |
| 5 | **A guest's browser signs in with the link as its password.** The media server's own publish page has no Bearer header: it asks for a user name and a password. The admission hook now takes the guest link from the password when no token is sent (any user name), verified exactly as a Bearer link (its own path only, its uses, its expiry, revocation). Every load of the publish page is an admission and spends a use, as the offer does (measured: a five-use link admits five page loads and refuses the sixth), so the operating board mints its links with the most uses §9.6.1 allows (20). A browser grants the camera to plain http only on loopback, so the page works for a guest on this Mac; a guest elsewhere needs TLS on the media server, which is not built. | 9.6.1 | `guest-links.test.ts`; `guest-whip.e2e.ts` (the page refused with no credentials, served with the link, a use per load); `OperateControlsTests` |
| 6 | **START STREAM's target from a key file, outside the repository** (§9.5's `url` override, given a source). The control plane, started with `NBE_STREAM_URL_FILE` (the launcher's `--stream-url-file`, default `~/.nbe/stream-url` when it exists), gives a `stream.start` that names no `url` the file's one line: the platform's complete `rtmp://` or `rtmps://` target with its key. A `stream.start` with its own `url` keeps it. The file is read at each start (a new key needs no restart) and refused, with the package's `outputs.stream.url` used instead and a warning that never shows the contents, when anyone but its owner may read or write it or its line is not an `rtmp(s)://` target. The key is in neither the package nor a command; the deck's START STREAM takes it too. | 9.5 | `stream-url.test.ts`; `command-outcome.test.ts` (what the engine is sent); `launcher.test.ts` |
| 7 | **A show's dropped-frame record (AC-5).** From `show.start` to `show.stop` the control plane keeps what the engine reported: `droppedFramesTotal` at the start and at the end, every engine instance that reported (a restarted engine counts from 0, so its drops are added, never read as end minus start), and the longest silence between reports. The record is a file in the run folder (`<run>/shows/<start>.json`, rewritten every 5 s while the show runs and written atomically at the end) with a telemetry line a second beside it. It is **proven** only when one engine reported throughout, no silence was longer than 2 s, and the show ended with `show.stop` (the operator's rulings of 2026-12-18 01:05); otherwise `notProven` says why (`engine-restarted`, `telemetry-gap <ms>`, `cp-shutdown`, `adopted-after-cp-restart`, `no-engine-reports`), and the count is kept either way. The record file is AC-5's evidence. `scripts/nbe status` prints the running show's line and `down` the last show's, e.g. `show 30m02s: 0 dropped View frames (proven: one engine, max gap 1.0 s)`. View frames only; encoder, stream and audio counts are not in it. | AC-5, 10.2 | `show-record.test.ts`; `command-outcome.test.ts` (the server opens, counts and closes it); `live-show.e2e.ts` (a real engine frozen 400 ms: its drops are in the record) |
| 8 | **Guest links hardened before a public show** (§9.6.1, §10.7.1). (a) A link binds to the first address it admits a publish from: the media server lets a second publisher on a path replace the first, so a leaked link could take a guest off the air and put someone else on it. Once bound, the link admits only that address (the guest's reconnects still replace a stale session); anyone else is refused with `the link is in use from another address` and spends no use. A guest who moves networks gets a new link. (b) A path a link was issued for (a guest's own camera) is never read over WebRTC, even from this machine: the engine pulls it over RTSP, and behind a local tunnel every reader looks like this machine. The guest's `-return` and the program stay readable from this machine. (c) An address's refused admissions are audited one by one up to 30 in a minute; the 30th says the rest of the minute is not. Every request is still decided the same way: refusing an address's requests unread would let a flood through a local tunnel have the engine's own pulls refused. | 9.6.1, 10.7.1 | `guest-links.test.ts` (binding; the guest path's read; the bound, per address and per window; through the server, with the engine's pull admitted during a loopback flood) |

v0.4.44 — **drafted by engineering under the operator's split-brain brief of
2026-12-14 (the independent review's core findings C1–C6: "the control
plane's belief can silently diverge from what is actually on air"); each row
ratified by the merge of the PR that built it.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **A command the engine has no route for is refused, or forwards nothing** (review finding C1). Fifteen commands were forwarded to a render node that had no route for them: it logged each at debug and acknowledged it as applied, and the operator was told ok while nothing aired. Each is now one of three things. **Refused `E_UNSUPPORTED_FEATURE`, changing nothing** (an unknown id stays `E_NOT_FOUND` first, as `plugin.reload`'s does): `element.toggle`, `element.set` (and its `patch.chromaKey`: there is no keyer), `scene.arm`, `scene.apply`, `guest.setLayout`, `guest.placeholder`. Each changes when its route is built. **Kept in the control plane, forwarding nothing:** `item.arm`, `item.unarm`, `item.reset` (§17.3's item states are the control plane's) and `automation.enable`, `automation.disable`, `automation.hold` (the rules run in the control plane, §13). `plugin.reload`, already refused, no longer forwards either. **Narrowed to what airs:** `guest.configureReturn` keeps the one return the render node renders (the program without the guest, other guests in, at unity, unmuted: §8.6) and refuses any other mode, `includeOtherGuests: false`, a `gainDb` other than 0 or `muted: true`, naming each. `scene.arm` no longer writes `previewItem`, so §13.4.1's scene row loses its conditional edge. **The render node's half:** a directive it has no route for is refused (`directiveRefused`, `E_UNSUPPORTED`, "no engine route for … : nothing was applied") and never acknowledged. `show.unload` is the one command still forwarded with no route: §10.3's stated gap, so the render node now refuses it in the open. A test reads the render node's router and fails when the control plane sends a directive it does not route | 5.9.3, 13.4.1 (the scene row), 16.3, 16.4, 16.5, 16.9, 16.10 | `truthful-commands.test.ts` +12 (each refusal, with no bump, no directive and no state moved; the CP-only six; `guest.configureReturn`; the route guard); `directive_refused.rs` +1 (through the real channel: refused, never acknowledged); `automation.test.ts`, `effects-static.test.ts`, `nbe-preflight` `automation.rs` (the scene row's edge) |
| 2 | **A directive that reaches no render node is refused, or said; never a silent ok** (review finding C2). Two ways a directive went nowhere after the operator was told ok. **No render node connected:** the bridge dropped it (§5.9.4 rule 4: never replayed), and the next connection's resync aired it later, unasked. A command that sends the render node a directive is now refused before it changes anything, `E_ENGINE` with `details.reason: "noRenderNode"` ("no render node is connected: … would reach nothing on air"). Seven are still accepted, because the control plane's belief is what the next render node is given: `show.load` and `show.unload` (the resync names the package, or none), and the stops, `show.stop`, `item.stop`, `record.stop`, `stream.stop` and `guest.disconnect`. A stop must hold while the engine is gone: a restarted render node is re-sent the starts and connects the control plane believes in (§5.9.4, v0.4.9 row 10), so a refused stop would let the re-issue undo it. A command that sends its directive as the handler's resolution (`view.take`, `view.cut`, `overlay.show`, `overlay.hide`, `snapshot.recall`, `ticker.override`) declares it, so it is refused the same way; an undeclared one is a control-plane fault (`E_ENGINE`). **A connected render node whose socket is backed up:** the directive was dropped with one stderr line. It is now counted (`directivesDropped` on the tick and in `system.status`, since the control plane started), audited (`render.directiveDropped`, with the command, its `stateVersion` and `seq`), and raised (`render.directiveDropped`, `warning`). The control plane resyncs that render node as soon as its socket drains (checked every 100 ms), through the path an engine's `resyncRequest` takes; the node would ask by itself at its next directive's seq gap (§5.9.4 rule 5), but a quiet show may have no next directive. The alert clears when a render node applies a resync at or past the highest dropped `stateVersion` | 5.9.4 (rule 4; a paragraph), 10.1 (the field block), 10.1.2 (the alert table), 16 (`E_ENGINE`'s causes) | `render-bridge.ts` (`renderNodeCount`, `onDrop`, `backpressureDroppedCount`); `dispatch.ts` (step 5b, `NODE_OPTIONAL`, `sends`); `server.ts` (`noteDropped`, the drop's resync, `renderBackpressured`, `acceptCommandsWithoutRenderNode`); `directive-delivery.test.ts` (new, 8: the no-node refusal and what it spares; the gate follows the node count; a drop counted, audited, raised, resynced with no further command and cleared on the resync's acknowledgement; no resync into a socket still backed up; the bridge's `onDrop`; the declaration rule; the registry guard; production sets neither seam); `output-starting.test.ts` (the no-engine start, rewritten, §2c); nine server test files of other features opt out of the gate |
| 3 | **`show.unload` reaches the render node: an unloaded show goes off air** (the operator's ruling of 2026-12-14 on the split-brain brief's decision 3: fixed this round). The control plane's `unloadPackage` dropped its package, View, preview, overlays, `fallbackActive` and `ftbActive`, and forwarded `show.unload` to a render node that had no route for it (§10.3's stated gap; refused since row 1). The old View stayed on air, the operator's slate with it, under a control plane that said nothing was loaded. The render node now routes it. The package goes as a failed reload's does (§5.9.4 rule 4's "nothing of any previous package stays renderable"), with its decode sessions and its path; the View clears as a recall of an empty View does, so the clip bus goes silent; the preview and the overlays clear; the operator's slate is released (§10.3's fourth release point; never the watchdog's); the fade to black lifts; the clock stops. Outputs are not touched: they have their own stops. The acknowledgement waits, as a load's does, for the render loop to drop what it uploaded. **A resync that names no package unloads.** A snapshot whose `packagePath` is present and null (the control plane holds no package) makes a render node that still holds one unload it, first, as `show.unload` does. That heals an unload the render node missed: it was away (row 2 accepts `show.unload` with no node), or the directive was dropped (row 2 resyncs). A render node holding nothing moves no package generation. A path with no generation (an older control plane) still reconciles nothing, and an absent key says nothing, as everywhere in the snapshot. One consequence is deliberate: a control plane restarted with no adoptable show (case D, §5.9.4) is `UNLOADED`, and the render node it resyncs now unloads to match, where before it kept a package nothing could take from | 5.9.4 (rule 4's package bullet), 5.9.3 (the routing line), 10.3 (release parity: four release points; the gap closed) | `directive.rs` (`show.unload`'s route, `on_show_unload`, `unload_package`, `holds_a_package`; `on_resync`'s no-package branch); `package_reconcile.rs` (u1–u7, new: the unload takes the show off air and a new load airs; it releases the operator's slate; it lifts the fade; a resync naming no package unloads; one to an engine holding none moves nothing, and a failed load's path goes; a path with no generation, and an absent key, leave the package alone. The test that a no-package resync left the package alone is replaced, §2c); `directive_refused.rs` (its unrouted example is now `scene.apply`); `truthful-commands.test.ts` (no known unrouted command remains) |
| 4 | **The render node checks a package at load, by preflight's own table and words** (review finding C4: "the engine re-checks the unbuilt table at load and refuses by name, using the same names preflight uses"). The engine's load ran no check: it trusted that the control plane's preflight had passed the package (§5.9.4 rule 4: "the content is trusted as-is"). That held only for a `show.load` the control plane had just checked. A resync's reload reads the package from disk again, after the check, so a package changed since (or a control plane that skipped preflight) reached the render node unchecked, and its unbuilt parts aired as nothing. Now the load reads the manifest first, before anything of the previous show moves, and runs the load check: the schema (`validate_manifest`), then §19.2.2's errors. The table, the order and the words are one source, `nbe-core` `unbuilt`, which preflight now reads too, so the two cannot drift. A package that does not pass is refused `E_PREFLIGHT_FAILED`, its reason preflight's error lines joined by `; `, word for word, and the render node is left holding no package: the control plane believes in the one it named, so nothing of the previous show may stay on air in its place (rule 4's "nothing of any previous package stays renderable"), and the next resync naming it retries (rule 4's retry rule; a package put right on disk heals). By resync, the load failing is reported as every failed load is: the on-air item `missing`, the slate on air. §19.2.2's warnings never refuse a load; the render node logs them. **Not in this row:** a `show.load` the render node refuses leaves the control plane `LOADING` until a later directive applies, as every load the render node failed already did; the control plane's half is finding C3's (an acknowledgement means applied). The house-rate check (§7.15) stays the control plane's, which knows the running engine. One fixture changed meaning: the limiter's default-ceiling case loaded a show with no `truePeakDbtp`, which the schema requires; it is now the load check's refusal, and the engine's default ceiling stays for a ceiling with no show behind it (§2c) | 5.9.4 (rule 4's load bullet: "trusted as-is" struck), 19.2.2 (a paragraph) | `nbe-core` `unbuilt.rs` (new: the table, `unbuilt_findings`, `validation_message`, `load_refusals`; 3 tests); `nbe-preflight` (reads it: the same strings, the same order); `directive.rs` (`load_package` reads and checks first: `read_manifest`, `check_load`); `package_reconcile.rs` (c4a–c4d, new: a `show.load` of a package preflight refuses is refused by its names and the previous show leaves the air, a package that then passes airs; a manifest the schema refuses is refused by the schema's words; a warning never refuses; a resync reload of a package changed on disk is refused, reported `missing` with the slate on air, and heals when it is put back); `crates/nbe-preflight/tests/unbuilt.rs` (+1: the load check's refusals are preflight's error lines, word for word, and none of its warnings); twelve engine test files' packages made schema-valid (a scene and a rundown item, `control`, `network`, `show.audio`, `show.video`'s fields, a rundown `id`, a graphic's `templateId`); `limiter.rs` (the default-ceiling case, §2c) |
| 5 | **`element.toggle` and `element.set` change what airs** (the operator's ruling of 2026-12-14: build the route, before C3; chroma waits for the keyer). Row 1 refused both: the render node had no route, and before that it acknowledged each and drew nothing new. Now each changes a declared element from the next frame until the next load or unload: its visibility, its opacity, and, for a picture element (a clip, a loop, a camera, a guest), its box (`transform`: the whole box, its absent keys at the manifest's defaults, in the schema's ranges). Every element with the id changes, in every scene and overlay that declares one, as the control plane's element index is by id. The render node patches its index of the package, so the picture, the overlays and the audio read one changed element (§2c's one walk, `drawn_elements`): a hidden or fully transparent clip is not heard, and when what the View item plays changes, its audio is re-issued at its own start through the take's path, a 10 ms swap through silence (a held or failed item stays silent; mid-transition the re-issue lands as a cut). A toggle is sent resolved, carrying the `visible` the control plane decided, so a replay or a resync can never flip it twice. `show.resync` carries the whole set as `elementPatches` (§5.9.4: present, even empty, replaces; absent leaves), and the journal keeps it, so a restarted render node and an adopting control plane air the same picture. **Found and fixed with it:** the overlay walk never read `visible`, so an overlay element declared `visible: false` was drawn; overlays now pass through the same filter as scenes. **Still refused, changing nothing** (row 1's refusal, `E_UNSUPPORTED_FEATURE`): a `scope` (§5.7.1's item scoping is not built: toggle by id); `chromaKey` (no keyer); `transform.crop` (nothing draws a crop, declared or patched); the box of a graphic, a ticker or a clock (drawn as text shaped to the declared box, or a fill beside it, and nothing re-shapes them). An undeclared element is `E_NOT_FOUND` first; a value out of range is `E_BAD_PAYLOAD`; none keeps any part of a refused patch. **Not in this row:** a snapshot (`snapshot.save`/`recall`) does not save or restore element changes; a runtime graphic shown on a declared element (`graphic.show`) keeps the box it was shown in | 5.9.4 (a paragraph), 16.5 (`element.toggle` and `element.set` rows) | `scene.rs` (`ElementPatch`, `PackageIndex.element_patches`; `shown`, `layer_for` and `resolve_overlay` read it; `ElementSpec::box_fixed_on_air`); `directive.rs` (`on_element`, `refresh_item_audio`; the resync's `elementPatches`); `tests/element_route.rs` (e1–e7, new: a toggle hides and shows in pixels; opacity and a picture's box; every refusal changes nothing and is never acknowledged; the resync carries the set whole, absent leaves it, a restarted engine reloads then patches; a load starts from the manifest; an overlay element hides, and one declared hidden is never drawn; a hidden clip is not heard and its audio comes back); `directive_refused.rs` (the unrouted examples: `scene.arm` for `element.toggle`); `commands/element.ts`, `state.ts` (`elementPatches`, `elementVisible`, `patchElement`; the resync snapshot; load, unload and adoption), `persistence.ts` (the journal), `package.ts` (`visible`, `boxFixed`), `protocol.ts` (`ElementPatchSchema`); `element-route.test.ts` (new); `truthful-commands.test.ts` (the element rows leave the unbuilt list) |
| 6 | **The engine's refusal codes are registry codes; an unknown one is mapped, never dropped** (hardening N10, the registry audit's hybrid shape, ratified by engineering on 2026-12-14; ahead of C3, whose acks make the engine's refusal codes client-visible). The render node's `directiveRefused` carried six codes the registry did not have, and an `Invalid` refusal with no leading token went out as `E_INVALID`, which no registry names; the control plane took any string. The six are registered (`E_NO_PACKAGE`, `E_FALLBACK_MISSING`, `E_IO`, `E_RECORD_TIMEOUT`, and the in-tree `E_AAC_UNAVAILABLE` and `E_RECORD_INPUT`, promoted), in Rust, TypeScript and this table, which the mirror tests hold together. The engine honours a leading token only when it is registered: any other `Invalid` refusal is `E_BAD_PAYLOAD`, its words kept whole in the reason. The control plane's receiver passes a registered code through, typed, and maps any other to `E_ENGINE` with the original word at the head of the reason, which is redacted and bounded as every refusal reason is; the frame still parses and the refusal still lands. `details.reason` values get a normative table. | 16 (the registry table +6, the paragraph after it, the `details.reason` table) | `nbe-protocol` (`ErrorCode` +6; `FromStr`, the registry membership test; `mirror.rs` +1); `directive.rs` (`leading_registered_token`; `err_mapping_tests`, new, 1: each mapped record, session and stream error keeps its registered code); `directive_refused.rs` +1 (each variant's code registered, an unknown token not honoured, `E_INVALID` never emitted); `channel.rs` (its refusal example reads `E_BAD_PAYLOAD`); `protocol.ts` (`ErrorCodeSchema` +6; the refusal frame's transform; `EngineFrameSchema` a union); `protocol.test.ts` +2; `state.ts`, `telemetry.ts` (the refusal's code typed); `output-starting.test.ts` (its other-command refusal reads `E_BAD_PAYLOAD`) |
| 7 | **"ok" means applied: a command's reply waits, bounded, for what the render node did with its directive** (review finding C3; the operator's ruling of 2026-12-14: a bounded wait of 250 ms, the control plane's on-air state restored on a refusal, the engine's code passed through). A command's reply went out once its directive was on the wire. "ok" said the control plane had accepted it, never that anything aired, and a directive the render node refused (`directiveRefused`, v0.4.41 row 4) left the control plane believing in a change that never happened, with only an audit row and §10.1's `engineRefusal` to say so. Now a session's command that sends the render node a directive waits, after the send, up to 250 ms for the outcome of exactly its own `stateVersion`. **Applied** (`appliedStateVersion` at that version): `ok`, `data.applied: true`. **Neither in time**, or no render node to answer (a command accepted without one, row 2): `ok`, `data.applied: false`, accepted and not yet confirmed; the change stands. **Refused:** the command's change is undone, and the reply is an error with the engine's code passed through (registered since row 6; `E_ENGINE` only for an unregistered word), the message "the render node refused `<command>`: `<reason>`" (redacted, as every refusal reason is), and `details` `{ reason: "engineRefused", engineCode, engineReason, stateVersion, restored, conflicted }`. The undo is three-way, field by field, and key by key for a map or a set (`itemStates[A1]`). What the command changed goes back when nothing has changed it since (`restored`). What something later changed to a third value inside the wait (another connection's command, an automation action, an engine event) stands and is named (`conflicted`); the render nodes are then resynced from the control plane's state as it stands, audited (`directive.refusalNotUndone`) and warned. What is already back is neither. The undo is one bump and one `stateChange`; the command's audit row is a rejection with the engine's code. **Exempt**, replying as before because each has its own lane: `show.load` (LOADING, #262), `show.unload` (acknowledged once the render loop drops the package; the engine cannot refuse it), `show.stop` (its own acknowledgement, §5.9.5), and the outputs' starts and stops (STARTING and FAILED, v0.4.41; `command.unacknowledged`; the engine's report corrects the belief). The engine refuses a `record.stop` with nothing recording (CI's real-engine runs show it), and there is nothing to undo. A command that sends nothing (a control-plane-only command, or a `view.cut` of the item already on air) carries no `applied`. **A rule's action does not wait:** no operator waits on it. **A rule hears only the command's own change:** what a command changed is read for automation when its change is complete (after its send, and `show.stop`'s acknowledgement), before its reply waits. Read after the wait, it held whatever another connection's command changed inside it, and that command's rules fired twice. **Not here** (C3b): a refusal that lands after the wait, which still only audits and shows `engineRefusal`; a pushed late outcome. A connection's commands queue behind a waiting reply for at most the bound; C5's single queue must hold its lock outside the wait. | 5.4 (the response: `applied`, the refusal), 5.9.3 (`directiveRefused`'s paragraph), 16 (the `details.reason` table) | `dispatch.ts` (step 11; `DirectiveOutcome`, `OUTCOME_EXEMPT`, `awaitOutcome`, `onRefusalNotUndone`, `beforeOutcome`); `state.ts` (`captureOnAir`, `restoreOnAir`, the on-air field table); `server.ts` (`awaitOutcome`, `COMMAND_OUTCOME_WAIT_MS`, `commandOutcomeWaitMs`, the refusal settling its waiter, the render session's `resync` hook, a refused command's `stateChange`, automation's after-snapshot read at `beforeOutcome`); `command-outcome.test.ts` (new, 14: the bound and the exempt set; applied waits for the acknowledgement; unconfirmed at the bound; a refusal by its code, undone, one bump, a `stateChange` and a rejected audit row; a refused take undone whole; a later command's field left, named and resynced; one field undone and another left; the reason redacted; the exempt lanes do not wait; no render node, no wait; what is already back is neither, with no resync, a whole field or a set's key; a command that ends up sending nothing carries no `applied`; a command run in the handler's yield is never read as the waiting command's change); `automation.test.ts` (+2: a rule's action does not wait, and a refusal neither answers nor undoes it; a command another connection runs inside a command's wait fires its rule once; the recall tests' render node acknowledges, as the engine does) |
| 8 | **One command at a time** (review finding C5; the operator's order of 2026-12-14: C3, then C5/C6). A connection's commands ran in arrival order, but two connections' commands, and an automation rule's action, interleaved at every await inside a command: `show.load`'s preflight, `show.stop`'s wait for its acknowledgement. A check read before the await no longer held after it: two `show.load`s at once each found no package loaded and both loaded, the second over the first, and a command another connection sent while a load's preflight ran found no show. Now every command takes a turn, first come first served, across every connection and every rule's action. A command holds its turn from its checks until its change is complete (its send, and `show.stop`'s acknowledgement), and gives it up before its reply waits on the render node (row 7), or as it fails. No operator waits behind another's acknowledgement; one can wait behind a load's preflight (no show runs then) or a stop's grace. The control plane's own changes that are no command (the ticker's expiry, the outputs' re-issue, a guest's connect, the belief's correction, an item event) take no turn: each is synchronous, and runs between turns or inside a command's await as before. **Not here:** a command's reply, audit row and `stateChange` still go out after its wait on the render node, so two commands' can arrive out of `stateVersion` order (each `stateChange` carries the state as it then stands); sending the `stateChange` before the wait would show subscribers, for up to 250 ms, a change the render node may refuse. | 5.4 (one command at a time) | `command-queue.ts` (new: `CommandQueue`); `server.ts` (`runCommand` takes a turn; `runInTurn`; the turn given up at `beforeOutcome` and in `finally`); `command-queue.test.ts` (new, 4: turns in order, a second release opens no later turn; two `show.load`s at once, one refused, and the refusal gives up its turn; a command sent during a load's preflight runs after it, on the loaded show; a command's wait on the render node holds no other connection's turn); `render-channel.test.ts` (+1: `show.stop` holds its turn through its wait, so another connection's command sent inside it runs after the stop replies; and "a later command's acknowledgement does not stand in for the stop's own" becomes a later directive's: a command can no longer land inside the window, the control plane's own directives still can, so the ticker's expiry, acknowledged inside it, is the witness) |
| 9 | **An outcome after the reply** (C3b: row 7's **Not here**). A command that replied `applied: false` (no outcome within 250 ms) was never told what became of it: a refusal that came later was audited and shown (`engineRefusal`), and the control plane kept believing in a change that never aired. Now the control plane keeps the last 64 such commands, with what row 7 needs to undo them, until their directive's outcome comes. **Applied late:** the sender gets a `commandOutcome` push (§5.4.1), `outcome: "applied"`; nothing moves. **Refused late:** the change is undone exactly as a refusal in time is (three-way: `restored`, `conflicted`, the render nodes resynced when something later changed it again), one bump and one `stateChange`, audited `directive.refusedLate`; the sender gets `outcome: "refused"` with the engine's `code`, the redacted `reason`, `restored` and `conflicted`. A sender that has gone is told nothing; the undo stands. The push carries `forRequest`, not `requestId`: a frame with a `requestId` is a response (§5.4.1), and the shell and the Companion bridge read it so. Like the control plane's other changes that are no command, the undo takes no turn (row 8) and fires no automation rule (as a refusal in time fires none). **Not here:** the shell shows the late outcome only through `engineRefusal` and the `stateChange`; a rule's action is still never kept (it does not wait). | 5.4 (the late outcome), 5.4.1 (`commandOutcome`) | `dispatch.ts` (`onUnconfirmed`, `UnconfirmedCommand`); `server.ts` (`LATE_OUTCOMES_KEPT`, `lateOutcomesKept`, `keepUnconfirmed`, `lateApplied`, `lateRefused`, `pushOutcome`); `protocol.ts` `CommandOutcomeFrame`; `nbe-protocol` `PushFrame::CommandOutcome`; `command-outcome.test.ts` (+5: a late refusal undone, one bump and one `stateChange`, audited, its sender told, no `requestId`; a late acknowledgement told, nothing moves; a late refusal of a field changed since, named and resynced; a sender gone, still undone; only the last kept, an older refusal audited only); `mirror.rs` (+1: the wire names, refused and applied) |
| 10 | **A panic on one engine thread does not take the others with it** (review finding C6; the operator's order of 2026-12-15: build it now, in tonight's soak if it is green in time). Each of the engine's 311 lock calls was `.lock().unwrap()`, so a panic while any lock was held poisoned it and every later taker panicked in turn: a panic on the audio or telemetry thread could reach the render thread, and the show went black. Now every lock in the engine's own code is taken with `LockExt::locked`: a poisoned lock is taken as the panicking thread left it, its poison cleared, the recovery counted and logged at `error` with its caller. And record's CPU readback of the View no longer `expect`s its mapping: a copy not mapped within its bounded waits skips the frame at a new skip path, `readback`, its wait charged to the take. **Not here:** the recoveries are logged and counted in the process, not reported in telemetry; tests still unwrap their locks (a test's panic is its failure). | 10.3 (a panic on one thread) | `lock.rs` (new: `LockExt`, `poisoned_locks_recovered`); every `.lock().unwrap()` in `crates/nbe-engine/src` is now `.locked()` (14 files); `gpu.rs` `try_readback_rgba`, `ReadbackError`; `render.rs` `try_readback_view`, `try_readback_clean`; `tick.rs` (record's readback); `record/feed.rs` `end_tap_frame` (a failed readback is a skip); `record/skip.rs` `SkipPath::Readback`; `lock.rs` tests (+2: a poisoned lock taken, its data kept and its poison cleared; a clean one as `lock` takes it); `c6_poisoned_lock.rs` (new, 2: after a panic while `view_item` was held, the engine still answers `hello`; no `.lock().unwrap()` in the engine's own code); `record/feed.rs` tests (+1: a readback that could not be mapped is a skip, never a panic) |

v0.4.43 — **drafted by engineering under the operator's directive of
2026-12-08 ("build NBE out to its full spec"; build order phase C, the
transitions); each row ratified by the merge of the PR that built it.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The wipe (§7.9's "mask tween"; build order C1).** A `wipe` take aired as a cut (v0.4.40 row 2), and preflight warned that it would. The engine now draws it: the incoming item, whole and at full opacity, revealed by a hard edge that crosses the frame over the take's `durationFrames` (15 when absent, as a mix; 0 is a cut), linear, quantized to frame boundaries like every transition. The outgoing item shows where the edge has not reached. **Direction:** a take's `direction` (`right`, `left`, `down`, `up`: the way the edge travels; `right` reveals from the left edge), the payload's over its preset's (`TransitionPreset.direction`, new in the schema), `right` when neither names one; only a wipe carries one, and the engine refuses an unknown word. The edge lands on whole pixels: at progress `p` a rightward wipe covers exactly the pixels whose centres lie left of `p` × width. **Interrupts:** a wipe is timed as a mix is, and the mid-mix rule (`prompt04_midmix.rs`) holds across the two: a mix or a wipe landing while a mix or a wipe is in flight starts from the displayed state (an interrupted wipe's incoming item freezes over the part of the frame it had revealed, as an interrupted mix's freezes at its alpha); a cut snaps. **Audio:** follows as a mix's does, crossfading over the wipe's length (§8.7.5). The wipe leaves §19.2.2's table and `UNBUILT_TRANSITIONS`; `sting`, `move` and `dve` still air as a cut and say so. Not yet: a soft edge, an angle other than the four, a shaped mask, easing (a wipe, like a mix, is linear). | 7.9, 16.2, 19.2.2; the schema's `TransitionPreset` | `scene.rs` (`TransitionKind::Wipe`, `WipeDirection`, `Transition::incoming_at`, `FrozenLayer.clip`), `directive.rs` (`apply_take`: the kind, the direction, the frozen clip, the crossfade), `render.rs` (`BusScene.clip`, the layer uniform's `clip` and the shader's discard; every other layer `NO_CLIP`), `nbe-protocol` (`TakePayload.direction`), `nbe-core` `manifest.rs` (`WipeDirection`), `nbe-preflight` (the wipe leaves `UNBUILT_TRANSITION_KINDS`); `commands/view.ts` (`resolveTransition`), `protocol.ts` (`WipeDirectionSchema`), `package.ts`; `tests/c1_wipe.rs` (9: the edge on whole pixels across the wipe, each direction, the 15-frame default, an unknown direction refused, the audio crossfade, a mix, a wipe and a cut landing mid-wipe and a wipe landing mid-mix, each continuous with the frame before); `truthful-commands.test.ts` +1; `unbuilt.rs`; `mirror.rs` and the take fixture (+2) |
| 2 | **The sting (§7.9's "alpha overlay + audio with a defined cut point"; build order C2).** A `sting` take aired as a cut (v0.4.40 row 2). The engine now plays it: the take names a clip of the package (`stingAssetId`: a `video` or `alphaVideo` asset with no `loop`) and a cut point (`cutPointFrame`: house frames from the sting's first frame), each the payload's over its preset's (`TransitionPreset.stingAssetId`, `.cutPointFrame`, new in the schema); both are required, and a sting naming no clip, an unknown one, one that is not a plain clip, or no cut point is refused before anything changes (the control plane: `E_BAD_PAYLOAD`, `E_NOT_FOUND` for an unknown asset; the engine refuses the same). **Picture:** from the take's boundary `S` the clip plays once, full frame, over the View: above the transition, below the overlays, in the clean feed; where it is transparent the View shows through, and it holds no last frame. Under it the View cuts to the incoming item at `S + cutPointFrame`; a cut point past the clip's end cuts on its last frame (the engine clamps and logs it; the control plane cannot see a clip's length, so it does not refuse). **On air:** the incoming item goes on air at the cut: its start frame, its airing (the package's captions, §10.6), its audio's `t0` and a timed item's duration all count from there, in the engine and the control plane alike. **Audio:** the sting's own audio starts on its first frame, sample-aligned to `S` (a voice asked late starts where it would be by now, in step with its picture); the outgoing item's audio leaves at the take and the incoming item's starts on the cut. **One-shot:** a sting is not interrupted by a later take: a take landing before the cut point starts from the displayed item (the outgoing one; the sting's incoming item never aired) and the clip plays on over it; another sting replaces it; load, a failed start, stop and resync end it. A sting carries no `durationFrames` (its length is its clip's). The sting leaves §19.2.2's table and `UNBUILT_TRANSITIONS`; preflight checks a sting preset's clip and cut point (§19.2.3). Not yet: a sting whose cut point is set by a marker in the clip, a sting on the Preview bus. | 7.9, 16.2, 19.2.2, 19.2.3 (new); the schema's `TransitionPreset` | `scene.rs` (`TransitionKind::Sting`, `StingPlay`), `state.rs` (`sting`), `directive.rs` (`apply_take`: the clip, the cut point and its clamp, the on-air frame, the take before the cut; `sting_length_frames`; the sting cleared at load, start failure, stop and resync), `render.rs` (`scene_for` appends the sting's `BusScene` to the View's), `audio.rs` (`AudioGraph::trigger_at`, `Voice.start_sample`), `audio_control.rs` (`AudioCommand::StingAudio`), `nbe-protocol` (`TakePayload.stingAssetId`, `.cutPointFrame`), `nbe-core` `manifest.rs`, `nbe-preflight` (`sting_presets`); `commands/view.ts` (`resolveTransition`, the take's air delay), `state.ts` (`take(itemRef, airDelayFrames)`, `PackageInfo.videoClips`), `protocol.ts`, `package.ts`; `tests/c2_sting.rs` (10: the clip over the View on its own clock, with the cut under it at the cut point, a cut point past the end, the sting's length in house frames at 60 fps, the refusals, the sting's audio on its first frame and the item's on the cut, a take before the cut, a timed item's end counted from the cut, a load, a stop and a resync each ending the sting, a voice's start frame block by block and a late start in step, the sting's audio command applied on its first frame); `truthful-commands.test.ts` +4; `unbuilt.rs` +2; `mirror.rs` and the take fixture (+2); fixture `tests/fixtures/media/sting_alpha.mov` (ProRes 4444, 64x36, 30 frames, its left half clear and its right half magenta then yellow: the first alpha-video fixture) |

v0.4.42 — **drafted by engineering under the operator's directive of
2026-12-08 ("build NBE out to its full spec"; build order phase B, getting a
show out); each row ratified by the merge of the PR that built it.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **RTMPS (build order B1).** Platforms that take only RTMPS had no way in: the engine's RTMP client spoke plain TCP and refused any scheme but `rtmp://`. `rtmps://host[:port]/app/key` (port 443 when absent) now runs the same RTMP session inside TLS 1.2/1.3, the server's certificate verified against the system trust store and the URL's host, with no switch to skip it. A certificate that fails is a failed dial: redialled, never shown live. `outputs.stream.protocol` stays `"rtmp"`. Each RTMP message is now written whole (one TLS record, not one per chunk header) and flushed. | 9.4 | `record/rtmp.rs` (`parse_rtmp_url`, `dial`, `system_tls`, `chunk_message`); `directive.rs` (the refusal names `rtmp[s]://`); `tests/prompt10_rtmp.rs` +4 (the session and byte-exact media cross a TLS front; an untrusted and a misnamed certificate are refused with no RTMP byte sent; a stop lands while the TLS handshake hangs; the URL forms) |
| 2 | **Captions: `caption.cue`, written beside the take (§10.6; build order B2a; the operator's ruling 8 of 2026-12-08, "captions yes; caption.cue is a SPEC addition").** §10.6 required "WebVTT-class sidecar output alongside the stream" and no command or file carried a caption. `caption.cue { text, durationMs? }` puts one caption up: one or two lines (split at `\n`), each 1 to 42 characters once trimmed, no other control character; on screen 500 to 15000 ms, 4000 when absent. The engine stamps it on the next frame boundary, as a marker, and at the take's finish writes the take's cues as WebVTT to `<take>.vtt` beside `<take>.mp4`, timed from the take's first frame; a cue ends at its duration or at the next cue, whichever is first; a take with no cue writes no file. It requires a running show and a recording take, and is refused `E_FORBIDDEN_STATE` otherwise, by the control plane and by the engine: with no take the cue would be kept nowhere. Roles as `marker.add`. Not yet: cues served live alongside the stream (B2b; row 3), and cues from the package (B2c). | 3.7, 10.6, 13.4.1, 16.0, 16.11 | `record/captions.rs` (`render`, `write_sidecar`), `record/thread.rs` (`write_captions`), `directive.rs` (`on_caption_cue`; cleared wherever markers are); `protocol.ts` (`captionText`), `commands/state.ts`, `dispatch.ts`; `captions.test.ts` +4; `captions.rs` unit tests +6; `tests/record_captions.rs` +3 |
| 3 | **Captions served alongside the stream (§10.6; build order B2b).** Row 2 wrote cues beside the take only; §10.6 asks for them "alongside the stream". The engine now reports `streamBaseFrame` on the §10.1 tick: the master frame its live stream's video PTS count from (its first video frame), absent with no stream session and before its first frame. The control plane keeps each `caption.cue` it accepts while a stream is active (`live` or `held`), stamped with its estimate of the master frame (the last report, advanced at the house rate), and serves `GET /nbe/v0.3/captions.vtt`: the show's cues as WebVTT timed from that base frame (a cue at frame F reads `(F − base) / houseRate`), each ending at its duration or at the next cue, whichever is first; the bare `WEBVTT` header with no cue; **404** while no fresh engine report names a base frame. As open as `/status` (the control plane listens on loopback). Row 2's refusal narrows: a cue is refused only with neither a take recording nor a stream active; the engine accepts one while its stream is live and keeps it for the take only. Per show (a load or unload empties it), not journaled: a restarted control plane serves the cues since its start (known limit). The stamp is the control plane's estimate, within a telemetry interval's extrapolation of the engine's clock; the platform's own timeline may differ from the stream's PTS by its ingest delay. | 10.1, 10.1.1, 10.6, 16.11 | `record/stream.rs` (`StreamStats::base_frame`), `telemetry.rs`, `nbe-protocol` (`stream_base_frame`); `captions.ts` (`renderVtt`), `state.ts` (`liveCaptions`, `liveCaptionsVtt`), `server.ts` (the route), `commands/state.ts`; `captions.test.ts` +3 (the store, the document, the route against a fake engine); `tests/prompt10_rtmp.rs` (`streamBaseFrame` is the first surface handed to the stream, absent before and after); `tests/record_captions.rs` (a stream alone is accepted and keeps nothing for the take); `mirror.rs` |
| 4 | **Captions from the package (§10.6; build order B2c).** An item may carry `captions: [{ atFrame, text, durationFrames? }]` (the schema's `Item.captions`, at most 512; `ItemCaption`): captions the item puts up while it is on the View, `atFrame` frames from its start, each on screen for `durationFrames` (four seconds when absent). **Each side keeps a per-show airing log** of what is on the View: a take; a recall that changes the item; a resync (the engine); an adoption (the control plane starts its log with the engine's item, on the engine's timeline); the operator's `view.fallback`; `item.stop` (a stopped item's captions stop with it). A load or unload starts it over. An item's cue at `atFrame` becomes a cue at `start + atFrame` for each airing that reached it. It ends at its own length, at the next cue, where the airing ended, or where a timed item ends, whichever is first: **a cue never outlives its item on air.** Re-airing an item runs its captions again from its new start; an item a resync puts back keeps its own timeline and skips what it missed. The take's `<take>.vtt` (row 2) and the live document (row 3) carry them beside the operator's cues: the engine's from its own clock and log, up to the take's last frame; the control plane's from its estimate, up to now. **Preflight** refuses caption text a caption cannot show, in `caption.cue`'s words (`badCaption`, an error), and warns a cue at or past a timed item's end, which never airs (`captionAfterEnd`). **Known limits:** an automatic slate (the watchdog, a lost camera, a render fault) does not end an item's captions, since the item is still the View's and resumes under it; a cue that began before the take's or the stream's first frame is left out, not clipped to start at zero, as row 2's operator cues are. | 10.6; the schema's `Item.captions` | `record/captions.rs` (`package_cues`, `note_airing`; unit tests +3), `scene.rs` (`item_captions`), `directive.rs` (the airing hooks), `record/thread.rs`; `nbe-core` `manifest.rs` (`ItemCaption`), `tests/model.rs` +1; `nbe-preflight` `tests/captions.rs` (2); `tests/record_captions.rs` (+1: the hooks; a take writes the package's cues, cut at the next airing and a timed item's end); `captions.ts` (`packageCues`, `pushAiring`), `state.ts` (`airings`), `commands/view.ts`, `package.ts`; `captions.test.ts` +4 (the derivation, the hooks, the live document, the package index) |
| 5 | **The program over WHEP, behind a controller token (§9.6.4, AC-20; build order B3a; the operator's ruling 9 of 2026-12-08, "remote WHEP on the LAN behind a token").** No `/nbe/v0.3/whep/*` endpoint existed: the board played the program straight from the local MediaMTX's reader page, on loopback, and nothing off this machine could watch. The control plane now answers `POST /nbe/v0.3/whep/program` (an SDP offer, `Content-Type: application/sdp`, at most 64 KiB) for any controller token (`monitor`, `operator`, `producer`, `admin`; the render node's token is not a viewer's) and hands the offer to the media server's own WHEP endpoint for the stream's path (`NBE_WHEP_MEDIA`, default `http://127.0.0.1:8889`; `NBE_WHEP_PROGRAM_PATH`, `live/first-show` under `scripts/nbe`). The media server sees a WebRTC read from this machine and admits it (§9.6.1's table); the client's token is never forwarded. The answer comes back `201` with its session at `Location: /nbe/v0.3/whep/program/<session>`, where the session's `PATCH` (trickle ICE) and `DELETE` pass through under the same check. Refusals: no token, an unknown one or the render node's, **401** (`WWW-Authenticate: Bearer`), nothing forwarded; the program not publishing, **503**; no feed configured, **503**; the media server not answering or refusing otherwise, **502**; `POST /nbe/v0.3/whep/preview`, **503** "no Preview feed": the engine publishes no Preview video yet (the board's Preview is §5.8's thumbnail exception), build order B3b. Each session opened, closed or refused is an audit row (`kind: auth`, `event: whep.session`, the role and a token id, never the token). CORS is open: the credential is a bearer token, never a cookie. **The LAN (opt-in).** `NBE_WHEP_LISTEN=host:port` starts a second listener that serves the WHEP routes and nothing else (no control socket, no `/status`, no media auth hook: 404); `scripts/nbe up --lan` sets it to `0.0.0.0:8463` (`NBE_WHEP_PORT`), checks that port is free, and opens MediaMTX's WebRTC media port (UDP 8189) to every interface; MediaMTX's HTTP side stays on loopback. Without `--lan` nothing listens beyond loopback. **The LAN listener is plain HTTP, and the launcher says so** (the operator's flag of 2026-12-14): `scripts/nbe check` and `up` with `--lan` warn, every time and never as a failure, that each viewer's controller token crosses the network in cleartext, that anyone on it can read and use it, and that a remote viewer should be given the monitor token, which can watch and not command; TLS for `--lan` is parked. The firewall step (macOS asking to allow incoming connections for node and MediaMTX) is the operator's, at the first `--lan` run. Known limits: the program is served only while the stream publishes to the local MediaMTX (a stream to a platform has no local feed: B3b's monitor publish); the AC's "within 2 s on a local network" is measured on the LAN by the operator (physical batch 1); in CI a viewer's start to its first frames is reported as `WHEP_STARTUP_MS` (2114 ms locally, including the viewer's own process start). | 9.6.1, 9.6.4, AC-20 | `whep.ts` (`handleWhep`, `whepTokenRole`, `whepConfig`, `parseListen`), `server.ts` (the routes on both listeners; `whepListen`), `index.ts`, `scripts/nbe` (`--lan`, the feed's env); `whep.test.ts` (6: a fake media server's WHEP endpoint, the session's trickle and teardown, every refusal, the LAN listener serving WHEP only, the environment, a session id checked both ways); `whep-program.e2e.ts` (2, CI: MediaMTX on the launcher's config with a test pattern; a second MediaMTX as the remote viewer, its WHEP source on the WHEP-only listener with a monitor's token; frames decoded from the viewer; an unknown token opens nothing); `launcher.test.ts` +4 (one: the cleartext warning under `--lan`, and none without) |
| 6 | **The Preview over WHEP (§9.6.4, AC-20; build order B3b).** Row 5 answered `POST /nbe/v0.3/whep/preview` 503: the engine published no Preview video (the board's Preview is §5.8's loopback thumbnail exception). With `NBE_PREVIEW_PUBLISH` naming an `rtmp://` target on this machine, the engine now opens one video-only stream session at start and holds it for its lifetime: the Preview bus is drawn into that session's own zero-copy surfaces (960x540, the Preview's size; BGRA, the encoder's), encoded on the stream thread with the hardware H.264 encoder at a monitor's 2.5 Mbps at the house rate, and published over RTMP, with no audio track (no AAC converter is opened). The render loop's share is the stream's: a surface loan and a retarget before the draw, one bounded `try_send` after it; a frame with no free surface, no Preview draw (the ladder's rung 1 and up draw the Preview every other frame) or a full queue is skipped and counted on the publish's own paths, never `droppedFramesTotal`, and an undrawn Preview is never encoded again. The board's thumbnail, when on, copies from the publish surface and swaps it back to RGBA. `stream.start`, `stream.stop` and `show.stop` never touch it; its publisher redials like the stream's (at worst once a second). Refused at start, by name, and the engine runs on without it: a target that is not `rtmp://` on loopback (the Preview leaves this machine only through the control plane's token check), no zero-copy chain, no hardware encoder. The control plane serves it at `POST /nbe/v0.3/whep/preview` exactly as row 5 serves the program, on the path `NBE_WHEP_PREVIEW_PATH` names, its sessions at `/nbe/v0.3/whep/preview/<session>`; no Preview path configured is **503** "no Preview feed" naming the variable; the Preview not publishing is **503**. `scripts/nbe up --lan` sets both (`rtmp://127.0.0.1:<RTMP port>/nbe/preview`, `nbe/preview`); MediaMTX takes the publish under its `all_others` path, its hook admitting an RTMP publish from this machine. Off without `--lan`. Known limits: not yet run under the dress rehearsal (a second hardware encode beside the take's and the stream's), so it stays opt-in until a dress run with it on reads clean; at rung 1 and up the Preview is published at half rate; the AC's 2 s on a local network is the operator's measurement (physical batch 1). | 9.6.4, AC-20 | `record/preview_publish.rs` (`open`, `check_target`), `record/stream.rs` (`StreamParams::preview`, `video_only`, `probe_preview_pool`), `record/mod.rs` (`preview_zerocopy_pool`), `render.rs` (`set_preview_surface`, `preview_target`; the `preview_clear` test seam), `record/feed.rs` (`DrawDone::of_preview`), `tick.rs` (the loan and the handoff; `TickReport.preview_sent`), `thumbs.rs` (the BGRA copy), `state.rs`, `main.rs`; `whep.ts` (the feeds, `NBE_WHEP_PREVIEW_PATH`), `scripts/nbe`; `prompt10_rtmp.rs` (the publish carries the Preview video only, at its size and bitrate, on the show's timeline; every tick a handoff or a counted skip; an undrawn Preview counted `NoDraw`), `preview_thumbs.rs` +1 (a BGRA publish surface's thumbnail is the RGBA Preview), `preview_publish.rs` (the target), `whep.test.ts` +1 (7), `launcher.test.ts` (the engine's and the control plane's environment under `--lan`); `whep-preview.e2e.ts` (1, CI: the real engine publishing its Preview to MediaMTX on the launcher's config, started before MediaMTX; a second MediaMTX as the remote viewer on the WHEP-only listener with a monitor's token; H.264 frames at 960x540 decoded from the viewer, no audio track; `PREVIEW_WHEP_STARTUP_MS` reported) |

v0.4.41 — **drafted by engineering under the user's rulings of 2026-12-01
and 2026-12-02 (opened as draft PR #273, not merged at the user's word), and
folded in under the operator's directive of 2026-12-08 ("fold #273's content
in"); ratified by its merge.** Every row describes code already on main
(#267, #271, #272); the spec catches up with it here.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The operator sees an output's state as the engine reports it** (the user's ruling of 2026-12-01: "STREAM and REC must not show live until the engine reports it is actually publishing or writing. Use STARTING, then LIVE, and FAILED with a reason on timeout or error, as with LOADING"). The tick's and `system.status`'s `streamState` and `recordState` are no longer the control plane's belief *as commanded*: they are derived from it and the render node's fresh report. Stream: `starting` until the render node has applied this `stream.start` and its `streamTransportState` reads `live`; then `live`; `reconnecting` when a stream that was live redials; `failed`, with `streamFailure` saying why, when the start timeout (10 s) passes first or the render node refuses the start; `held` and `idle` as before. Record: `starting` until the render node reports its take `recording`; then `recording`; `failed` with `recordFailure` when its take ends on its own, the timeout passes, or it refuses the start. The belief itself is unchanged and is carried beside them as `commandedStreamState` / `commandedRecordState`: it is what §13.2's `stateChange` triggers, the journal and adoption read | 10.1 (field block; the `streamState` note, struck and rewritten, §2c), 10.1.1 (ownership) | #267 (`state.publicStream` / `publicRecord`; `output-starting.test.ts`) |
| 2 | **`engineRefusal`** (the user's ruling of 2026-12-02): the render node's last refused directive — `{ command, stateVersion, code, reason, at }` — from its new `directiveRefused` frame (§5.9.3, row 4), or `null`. A refused `record.start` / `stream.start` is `failed` at once with the render node's own reason | 10.1 (field block), 10.1.1 | #271 |
| 3 | **Low space mid-take** (the user's ruling of 2026-12-02): `recordMinutesLeft`, the rough minutes of take left on the record volume at the take's rate before the render node's stop floor, or `null` with no fresh measurement; a `record.lowSpace` warning under 1024 MiB free while recording. The render node stops and finalises a take itself under 256 MiB free, and that take's `recordTake` reads `failed` with the reason (so `record.failed` raises, as for any take that ended on its own) | 10.1 (field block), 10.1.2 (the alert table) | #272 |
| 4 | **`directiveRefused`, render node → control plane** (the user's ruling of 2026-12-02: "add the refusal reason to the engine's response, logged and shown in the shell; keep it compatible with older clients"). A directive the render node refuses is answered with `{ v, kind: "directiveRefused", stateVersion, command, code, reason }` instead of nothing; no `appliedStateVersion` follows it. The control plane audits it (`directive.refused`), holds it as §10.1's `engineRefusal`, and a refused `record.start` / `stream.start` is shown `failed` at once (row 1). A control plane that predates the frame answers it `E_BAD_PAYLOAD` ("invalid envelope"), which the render node logs and ignores: the connection stands | 5.9.3 (the frame table; a paragraph) | #271 (`channel::refusal_frame`, the mirror's `directiveRefused` audit, `output-starting.test.ts`) |
| 5 | **The record directory and free space** (the user's rulings of 2026-12-01 and 2026-12-02). At `record.start` the render node creates the record directory itself and never a parent, refuses (`E_DISK`) a missing parent, a `/Volumes/<name>` that is a plain folder rather than a mounted volume, an unwritable target, or under 2048 MiB free. During a take it measures the volume once a second: under 1024 MiB it warns once; under 256 MiB it stops the take itself and finalises the file, and the take reads `failed` with the reason | 9.3.2 (new) | #268, #272 |
| 6 | **The output commands' state cells name the belief** (follows row 1). `record.start` / `stream.start` set the commanded belief (`commandedRecordState` / `commandedStreamState`); what the operator is shown follows the render node (§10.1). `record.start`'s preconditions gain §9.3.2's admission, and both starts' failure modes gain the render node's refusal after acceptance (row 4) | 16.14 (the table's cells, §2c; a paragraph) | #267, #268, #271 |

Rows 1-6 add telemetry and status fields, one alert, one render-node frame and one subsection; no command and no error code is added (`E_DISK` gains causes). Row 1 changes what two existing fields mean on the tick and in status: a consumer that read `streamState: "live"` as "the operator asked for a stream" now reads `commandedStreamState`.

v0.4.40 — **drafted by engineering under the operator's directive of
2026-12-08 ("build NBE out to its full spec"; quick wins first: "preflight
that refuses or warns on anything not yet built"); each row ratified by the
merge of the PR that built it.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **Preflight names what this build does not draw.** The schema accepts groups, sub-scene elements, plugin elements, chroma keys, scene extension, and wipe/sting/move/DVE transitions; the engine draws none of them, and nothing said so: a wipe aired as a cut and a group as nothing. Preflight now refuses what would draw nothing (`unbuiltElement`, `unbuiltChromaKey`, `unbuiltSceneBase`) and warns where something plainer airs (`unbuiltTransition`, `unbuiltPlugin`). Each row leaves §19.2.2's table when its feature is built. | 19.2.2 (new) | `nbe-preflight` `unbuilt_features`; `crates/nbe-preflight/tests/unbuilt.rs` |
| 2 | **A take airs its preset's kind, and an unbuilt transition says it aired as a cut.** `view.take`'s payload defaulted `transition` to `cut` before the handler ran, so `payload.transition ?? preset.kind` always read `cut`: a `mix` preset took as a cut. The default now applies only when neither the payload nor the preset names a kind. A `wipe`, `sting`, `move` or `dve` take resolves as a `cut` with no transition length, which is what the engine already drew (it crossfades audio only under a mix), so the directive and the audit now say what aired; the result's `data.transition` carries `{ requested, aired, reason }`. | 16.2 | `commands/view.ts` `resolveTransition`; `protocol.ts` (`view.take`); `truthful-commands.test.ts` |
| 3 | **`plugin.reload` and `ticker.refreshRss` answer what they did.** `plugin.reload` answered ok with no plugin runtime; it is refused `E_UNSUPPORTED_FEATURE` (an undeclared id stays `E_NOT_FOUND`). `ticker.refreshRss` answered `refreshed: true` and fetched nothing; it answers `refreshed: false` with the reason, still accepted and mutating nothing (§13.4.1's row). Each changes again when its feature is built. | 16.7, 16.12, 13.4.1 | `commands/state.ts`, `commands/ticker.ts`; `truthful-commands.test.ts` |
| 4 | **Preflight reports every loop, and refuses loops over the total budget (U1, U9).** §12.10 has required a per-loop report since v0.4; preflight computed the plan the engine holds and printed none of it. `PreflightReport.loops` now carries, per looped asset, the §12.10 fields from the engine's own plan (`assetId`, `periodFrames`, `selectedTextureFormat` — `rgba8`, the format the engine holds — `frameCostMib`, `effectiveBudgetMib`, `maxFramesByBudget`, `cachePolicySelected`, `vramResident`, `reason`) plus `seamless`; a frozen loop's reason starts `refused:`. §12.4's total short-loop budget (512 MiB) was never checked: the resident loops' frames are summed at RGBA8 and a package over it is refused `loopTotalBudget`, naming the loops. A loop already refused (R23 freeze) is not charged to the total. This engine does not stream loops (§12.8), so over-budget is a refusal, not a demotion to `stream`. | 12.4, 12.10 | `nbe-preflight` (`report.loops`, `loopTotalBudget`); `crates/nbe-preflight/tests/v04.rs` +4 |
| 5 | **START on a FAILED output is a fresh start** (the operator's ruling of 2026-12-08; known limit 3). An output the operator is shown FAILED could not be started again: the control plane's commanded belief stayed `recording`/`live`, so `record.start` and `stream.start` were refused "already recording" / "stream already live", and the engine refused them too (a take that ended on its own leaves it `Recording`; a publisher that never connected leaves the stream `Live`). Now the control plane accepts a start whose output is shown FAILED, measuring STARTING from the new command; the engine clears a take that ended on its own (its file kept as it is) and closes a stream session whose publisher is not live before starting the new one, so §9.1's one live stream holds. A start while the output is starting, live, reconnecting or recording is refused by name as before, in both places; a publishing stream is never replaced. §16.14's rows now list these refusals (ruling 5). | 16.14 | `commands/output.ts`; `record::feed::clear_ended_take`; `directive.rs` (`stream.start` replaces a stream that is not publishing); `output-starting.test.ts` +2; `record_take_failed.rs` +1; `prompt09_record.rs` +1 (through the directive); `prompt10_rtmp.rs` +1; `prompt10_stream_cmds.rs` (the ceiling test: refused while publishing, replaced while not) |
| 6 | **Preflight names an explicit pulldown and NDI turned on (the inventory addendum's §18.4 and §9.6.3 items).** Both are accepted by the schema and built by nothing. An asset's `pulldown` (§18.4) is parsed into the manifest's enum and nothing consumes it: the asset plays on the house rate's ordinary cadence, so preflight warns `unbuiltPulldown`. `features.ndi.enabled` true (§9.6.3) would send no NDI feed where the package expects one, so preflight refuses it, `unbuiltNdi`. NDI with `enabled` false is not reported. Two rows join §19.2.2's table; each leaves it in the change that builds its feature. | 19.2.2, 18.4, 9.6.3 | `nbe-preflight` (`unbuilt_features`); `crates/nbe-preflight/tests/unbuilt.rs` +2 |
| 7 | **Guest links admit a guest's WHIP publish (§9.6.1, §10.7 item 1; build order B0).** §9.6.1 required bearer authentication on WHIP ingest and signed, expiring, limited-use, revocable links; the shipped media server config admitted any publish. `guest.link` issues an HS256 link for a guest's path (default an hour and three uses: a browser re-publishes after a drop) and `guest.revokeLink` revokes it by `jti`. The media server asks the control plane about every publish and read at `POST /nbe/v0.3/media/auth`; a guest's WHIP needs its link, and the engine's and the board's loopback connections pass. The secret is per run, the token is returned once and is in no log or audit row, and a link's expiry governs admission, not the call. The launcher's MediaMTX config delegates its auth to the control plane, and `scripts/nbe up` points the hook at the control plane's port and checks the RTSP (8554) and WebRTC (8889) ports are free. | 9.6.1, 16.0, 16.9, §16's effect table | `guest-links.ts`; `server.ts` (`/media/auth`); `commands/guest.ts`; `scripts/mediamtx-first-show.yml`; `guest-links.test.ts` (5); `guest-whip.e2e.ts` (the guest publishes with its link; a revoked link is refused; MediaMTX's hook and listeners moved as `scripts/nbe` moves them); `scripts/nbe`; `launcher.test.ts` +2 |

v0.4.39 — **drafted by engineering under the operator's design ruling of
2026-12-07 ("loudness target by destination profile"; fields, gates, caps
and logging approved, override at load only); ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The loudness target, chosen by destination profile (§8.2 #3).** `show.audio.loudnessProfile` (optional): `streaming-14` (−14 LUFS, YouTube-style), `streaming-16` (−16, the generic default) or `broadcast-23` (−23). `show.audio.loudnessTargetOverrideLufs` (optional): the operator's override, which wins. With neither, the target is streaming-16's −16, **labelled as the default, chosen and not measured**. The engine chooses it once at `show.load` (logging `loudness target in force` with the value, profile and source) and nothing changes it mid-show; room noise plays no part. `loudnessTargetLufs` stays the asset level (§6, required) and no longer moves the auto-level. **The tick:** `audioAutoLevel` gains `profile` and `targetSource` (`override`, `profile`, `default`, or `none` before any show). **The audit:** the control plane records `audio.loudnessTarget` (kind `command`, `engine:report`) when the engine reports a new target in force after a load, and its clearing at `show.unload`, each with the target before and after. **The board:** the loudness tile's value starts with the target line, e.g. "target -16 LUFS (streaming-16, default, not measured)"; the alerts' lines (3 LU over, 6 under) already follow the tick's target. | 8.2; 10.1; 10.1.1's table; the manifest schema (`show.audio.loudnessProfile`, `show.audio.loudnessTargetOverrideLufs`) | `validate.rs` +1 (the three profiles and an override validate and parse; an unknown profile is refused); `autolevel.rs` unit tests (the order override, profile, default; an unknown profile refused); `master_autolevel.rs` `show_load_sets_the_auto_level` (each profile, the override, and `loudnessTargetLufs` not moving it); `loudness-target.test.ts` +3; `alerts-server.test.ts` +1 (through the server: audited on the first report, on a change, and at unload, once each); `board-v2-fields.test.ts` (the line passes through); `BoardStatesTests` (the target line) |
| 2 | **One decision on each reading, two answers on the tick.** Each report carries `alertCountsReading` (a short-term reading exists and is over −70 LUFS) and `autolevelMayAct` (that, and within 20 LU of the target), from one engine function the auto-level's own loop also uses. The alerts count a reading only when `alertCountsReading` (an older engine's report falls back to the same −70 rule); the auto-level's stricter 20 LU gate is **not** applied to the alerts, so too-quiet still fires for a dead mic far under the target and too-loud far over it. **Silence:** the meter clamps silence to exactly −70 LUFS, which the alerts' "under −70" let through as 54 LU too quiet; −70 is now silence: it never raises or clears `audio.quiet`, and it counts as at or under `audio.loudness`'s line, so a program that falls silent clears an active too-loud rather than leaving it latched (the operator's ruling of 2026-12-07); silence is `audio.silent`'s (row 4). | 8.2; 10.1; 10.1.1's table | `autolevel.rs` `the_gate_decides_both_answers`; `master_autolevel.rs` `a_reading_25_lu_under_the_target_holds_the_auto_level_and_still_counts_for_the_alerts`; `alerts.test.ts` +3 (25 LU under raises too-quiet with the engine's flags; the flag decides, far over still raises too-loud; broadcast-23's lines), +1 (too-loud active, then silence, then the alert clears) and −70 added to the silence case; `BoardStatesTests` (−70 reads SILENT) |
| 3 | **The auto-level's limits (§8.2 #3).** At most +6 dB of boost (the too-quiet line: a program needing more is the faders'), at most 12 dB of cut (a cut never raises noise; broadcast-23 needs about 7 dB from assets near −16), 0.5 dB/s either way, and it holds while the gate is closed. ~~±6 dB~~ | 8.2 | `autolevel.rs` (the boost stops at +6, the cut at −12); `master_autolevel.rs` |
| 4 | **`audio.silent`, "no programme audio" (the operator's ruling of 2026-12-07).** A warning when a running show's program reads silence (a reading at the meter's −70 LUFS floor; `alertCountsReading` false) in 15 consecutive fresh reports (about 15 s) while the item on the View plays audio of its own. **The tick:** `viewItemHasAudio`, from the engine's load-time walk: an item has audio of its own when its take plays item audio (a clip or loop whose asset can carry a track, or a camera's mic) or it draws an unmuted, visible guest; `audioPolicy: mute` has none. **Live inputs count**, so a dead mic fires. Absent with nothing on the View; an older engine's report is treated as an item with audio, so the dead-mic case is not lost. It stays quiet while the View's item has no audio of its own (a still, a graphics card), while `audio.device` is raised (that alert names the cause), and when no show is RUNNING; it clears on the first counted reading, or when any of those holds. A report with no reading counts neither way. It refuses nothing and processes nothing. 15 reports is a starting point, chosen, not tuned on real shows. | 10.1; 10.1.1's table | `view_item_audio.rs` (a camera, a guest and a clip are their items' own audio; a still, a muted or hidden guest and `audioPolicy: mute` are not; the tick says which, and omits it with nothing on the View); `alerts.test.ts` +3 (raised after 15 silent reports, cleared by the first counted reading, never too-quiet; a dead mic and an older engine's report fire it; quiet on a still, under `audio.device`, and on a stopped show); `AlertMeaningTests` (the board's meaning) |

v0.4.38 — **drafted by engineering under the operator's order of 2026-12-07
("show a visible note when the engine restarts and operator audio settings
reset"); ratified by its merge.** v0.4.32's known gap, made visible.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The `audio.settingsReset` alert (§10.1.1).** The control plane counts the operator's audio commands sent since the show's load (`audio.bus.set`, `audio.duck`, `guest.mute`, `audio.dynamics.set`, `audio.compressor.set`, `audio.analyzer.set`). When a new engine instance says hello (a restart, `engine.restarted`), `show.resync` brings the show back but no audio state, so those changes are gone: if there were any, a warning names each command and its count and says to set them again. It clears once each has been sent again, or at a `show.load` or `show.unload`; a restart with no operator audio changes says nothing. **Nothing is re-sent automatically:** the operator decides what to set again. The board's alert table gains AUDIO SETTINGS RESET. | 10.1.1's table | `alerts.test.ts` +1 (none without changes; named with counts; non-audio commands not counted; cleared by re-sending each; a later restart names what was re-sent; a load clears and forgets); `engine-restart-audio.test.ts` (through the server: a real hello from a new instance after `audio.compressor.set` raises it; without, nothing; re-sending clears); `AlertMeaningTests` |

v0.4.37 — **drafted by engineering under the operator's order of 2026-12-07
("the board loudness meter", last of four); ratified by its merge.**
v0.4.30's "not built here: the board's live loudness meter".

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The board's loudness meter (§10.1; the board's banner).** A banner item `loudness` (in the rehearsal and show presets, before `dynamics`) reads U7's meter from the board tick (`programShortTermLufs`, `programMomentaryLufs`, `programIntegratedLufs`, `programTruePeakDbtp`, already passed through since v0.4.28) against the show's target (`audioAutoLevel.targetLufs`). Its caption is the short-term distance from the target in LU (`-2 LU`); it is ready near the target and amber at once past the alerts' lines (more than 3 LU over, more than 6 under), before `audio.loudness` or `audio.quiet` sustain; silence (under −70 LUFS) reads `SILENT`, dim; no reading yet, `—`, dim; no target, the reading in LUFS, neutral. Under the icon, a bar spans −60…0 LUFS with the target marked. The tooltip carries the short-term, momentary, integrated and true-peak readings that exist. It reads and processes nothing new: the meter has run since v0.4.28. | the board's banner (§10.1's fields) | `BoardStatesTests.testTheLoudnessMeter` (the caption and bar; both lines' edges; silence, no reading, no target; the show preset carries it) |

v0.4.36 — **drafted by engineering under the operator's order of 2026-12-07
("the too-quiet warning", after the compressor controls); ratified by its
merge.** v0.4.30's "not built here: a quiet-program warning".

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The `audio.quiet` alert (§10.1.1).** A warning when the program's short-term loudness is more than 6 LU under the show's target in 30 consecutive fresh reports (about 30 s: speech has quiet passages its 3 s window sees); it clears after 5 at or over that line, or when no show is loaded. A report with no short-term reading yet, or one under −70 LUFS (BS.1770's absolute gate: silence, a pause, a loaded show with nothing playing), counts neither way, so silence is never "too quiet" and never clears it. Its reason names the deficit, the target, the short-term reading, and the auto-level's gain or that it is off. It refuses nothing and processes nothing. **The thresholds (6 LU, 30 reports) are starting points:** chosen, not tuned on real shows. The board's alert table gains its meaning (PROGRAMME TOO QUIET). | 10.1.1's table | `alerts.test.ts` +2 (raise after 30; the "more than 6" edge resets the count; no reading and silence count neither way, raising or clearing; clear after 5; off named; unload clears; an older engine raises nothing); `AlertMeaningTests` (the board knows the id) |

v0.4.35 — **drafted by engineering under the operator's D1 ruling of
2026-12-06 ("graphs of the hz spectrum") and the rule of 2026-12-07 ("any
new audio processing ship OFF by default, with a visible indicator and
one-click bypass"); ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The master spectrum analyzer, off by default (§8.2; §10.1; §16.8).** **The command** `audio.analyzer.set` `{ active: boolean }`, operator and admin, refused with no show loaded. Off at engine start and across loads; the engine logs `master spectrum analyzer switched by the operator`. **It reads the program and never changes it.** While off, the audio thread reads one atomic per block and nothing else. While on, the audio driver copies each master block, mixed to mono, into a 65 536-sample ring after the render (never inside it: one lock per block, the existing meters' pattern); the tick takes the last second **before** building its frame (inside the frame's struct literal, earlier fields' lock guards would be held through the FFT) and computes it off the audio thread: a Welch average of 8192-point Hann-windowed FFTs, half overlapped, summed into the 30 ISO 266 third-octave bands from 25 Hz to 20 kHz, each in dB re a full-scale sine (a full-scale sine reads 0 in its band), floored at −120. **The tick:** `masterSpectrumDb` (30 numbers), absent while off; the control plane's strict engine-frame schema takes it (30 exactly) and its board tick passes it through, null while off or with no fresh report. At the 1 Hz tick the graph is a one-second average, not a real-time analyzer. **The operator shell:** the Master dynamics panel's "Spectrum: on/off" button, a line saying which, and one bar per band while on. | 8.2, 10.1, 16.8, 13.4.1's table | `analyzer.rs` (3: a −10 dBFS sine at 100 Hz, 1 kHz and 8 kHz reads −10 ±0.5 in its band and under −40 two bands away; silence and too little audio read the floor; the ring); `tests/master_dynamics_switch.rs` `the_spectrum_analyzer_is_off_by_default_and_switches` (off: no field, nothing copied; on: a 1 kHz tone's band over its neighbours by 30 dB; off again); `mirror.rs`; `protocol.test.ts`, `automation.test.ts`, `effects-static.test.ts` (61), `dispatch.test.ts`, `telemetry.test.ts` (the strict schema takes 30, refuses 29), `board-v2-fields.test.ts` (passed through; null off, stale or absent); `BoardStatesTests.testTheSpectrumLine` |

v0.4.34 — **drafted by engineering under the operator's D1 ruling of
2026-12-06 ("full compression control as they do on DAWs with graphs of the
hz spectrum"); ratified by its merge.** The controls and the transfer curve;
the spectrum graph is v0.4.35.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The operator's compressor controls (§8.2 #1; §16.8).** **The command** `audio.compressor.set` `{ preset?, thresholdDbfs?, ratio?, kneeDb?, attackMs?, releaseMs? }`, operator and admin, refused with no show loaded, with nothing to change, with an unknown preset or with a number outside the manifest schema's `CompressorSpec` bounds (refused, never clamped). It applies over the settings in force: a named preset first replaces every number, then the numbers given apply; numbers alone over `off` start from `gentle`, so moving a control never does nothing; `off` ignores numbers, as in a show. The detector and the reduction carry on, so a change ramps under the attack and release time constants; a bypass (v0.4.32) stays. The engine logs `master compressor adjusted by the operator` with the settings. **The tick:** `audioCompressor` carries the new settings, `source: "operator"`. A `show.load` starts again from the show's settings. **The operator shell:** the Master dynamics panel gains a preset menu, a slider per parameter (sent when let go: one drag, one command), and the transfer curve (input to output, −60…0 dBFS, the threshold marked, an orange bar at the live gain reduction), drawn with the engine's curve. **Not here:** the frequency-spectrum graph (it needs an analysis the engine does not publish yet); the restarted-engine gap of v0.4.32 applies to these changes too. | 8.2, 10.1, 16.8, 13.4.1's table | `compressor.rs` `the_operators_adjust`; `tests/master_dynamics_switch.rs` `the_operators_compressor_control` (parsed and refused; 8:1 compresses to −18.75 where 2:1 gave −15; a bypass kept; the tick's line); `protocol.test.ts`, `automation.test.ts`, `effects-static.test.ts` (60), `dispatch.test.ts`; `BoardStatesTests.testTheCompressorCurveAndPresetsMatchTheEngine` |

v0.4.33 — **drafted by engineering under the operator's D1 ruling of
2026-12-06 ("Other presets like compression type or sound type (soft human
voice, loud human voice, regular human voice, instruments etc) can be built
out as well") and the rule of 2026-12-07 ("Presets are labeled starting
points"); ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **Sound-type compressor presets (§8.2 #1).** Four rows join the compressor's table, named by a show's `audio.compressor.preset` like any other, with any parameter overridden: `voiceSoft` (−30 dBFS, 2.5:1, 6 dB knee, 8 ms attack, 150 ms release), `voice` (−24, 3:1, 6 dB, 5 ms, 120 ms), `voiceLoud` (−18, 4:1, 4 dB, 5 ms, 100 ms) and `instruments` (−20, 2:1, 8 dB, 25 ms, 250 ms). **They are starting points:** the numbers were chosen from the usual shape of such settings (a softer voice caught lower, a louder one harder; voices fast to follow syllables, instruments slower so transients pass), **not measured or tuned on real sources**. The default stays `gentle` and nothing turns these on: a show names one. They apply to the master bus, the only compressor today; per-bus processing (a voice preset on the mic bus alone) is new processing and would ship off with its own indicator and bypass. | 8.2; the manifest schema (`CompressorSpec.preset`) | `compressor.rs` tests (+2: the schema's enum is exactly the table, every row within the schema's bounds; the sound types' shape); `tests/master_compressor.rs` (`show.load` names each sound type) |

v0.4.32 — **drafted by engineering under the operator's rule of 2026-12-07
("Auto-level and any new audio processing ship OFF by default, with a visible
indicator and one-click bypass"); ratified by its merge.** The indicator and
the bypass, after v0.4.31's default.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The master dynamics: a visible indicator and a one-click switch (§8.2 #1, #3; §16.8).** **The command** `audio.dynamics.set` `{ processor: "compressor" \| "autoLevel", active: boolean }`, operator and admin, refused with no show loaded. The compressor's switch is a bypass: its settings stay in force on the line, nothing is compressed, and the reduction releases over the preset's release time constant, never a step; `active: true` brings it back with the same settings. The auto-level's switch keeps the show's target: off, its gain reads 0 dB at once and the samples ramp to unity over one block; on, the loop starts again from 0 dB. A `show.load` starts from the show's settings: it clears a bypass, and the auto-level takes the show's `autoLevel`. The engine logs `master dynamics switched by the operator`. **The tick:** `audioCompressor` gains `bypassed` (boolean; an older engine omits it: false); `audioAutoLevel.source` may read `operator`. **The board:** a banner item `dynamics` (in the rehearsal and show presets) reads what is in force from those lines (`COMP`, `LEVEL`, `COMP+LVL`, `DRY`), amber `BYPASS` while the operator has the compressor bypassed; the operator shell gains a Master dynamics panel with one button each, and its caption says the presets are starting points. **Known gap, not changed here:** a restarted engine is re-sent `show.load`, not the operator's switches (nor bus mutes, as before): it comes back with the show's settings. | 8.2, 10.1, 16.8, 13.4.1's table | `tests/master_dynamics_switch.rs` (5: the directive parsed and refused; the bypass releases without a step, keeps the settings and restores; a load clears it; the auto-level switch keeps the target and ramps off; the switch reaches the tick); `mirror.rs`; `protocol.test.ts`, `automation.test.ts`, `effects-static.test.ts` (59); the catalog export; `BoardStatesTests.testTheDynamicsTile` |

v0.4.31 — **drafted by engineering under the operator's rule of 2026-12-07
("Auto-level and any new audio processing ship OFF by default, with a visible
indicator and one-click bypass. Presets are labeled starting points"); ratified
by its merge.** The first of that wave: the default flips here; the indicator
and the bypass are the next row.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The master auto-level ships off (§8.2 #3; amends v0.4.30 row 1).** `show.audio.autoLevel` now defaults to false: a show that declares nothing is not levelled, and `show.load` logs `master auto-level in force` with `enabled=false`, `source=default`. A show turns it on with `autoLevel: true`, toward its `loudnessTargetLufs` as before. Off is a bypass: the tick's `audioAutoLevel.gainDb` is exactly 0. Nothing else in v0.4.30 changes: the meter, the gate, the ±6 dB bound and the `audio.loudness` alert, whose reason already says when the auto-level is off. **The compressor's presets** (`gentle`, `medium`, `strong`) are labeled starting points: their numbers were chosen, not measured or tuned on real sources. The compressor's own default (`gentle`, on) is the operator's D1 ruling of 2026-12-06 and is unchanged here. **This changes what every show sounds like** back to v0.4.29's: no levelling unless asked. | 8.2; the manifest schema (`show.audio.autoLevel` default) | `tests/master_autolevel.rs` (`show.load` off by default, on when the show says so); the dress's `[U7]` gate (off, `default`, gain exactly 0) |

v0.4.30 — **drafted by engineering under the operator's master-dynamics
rulings of 2026-12-06 (D2: "Measure, warn and auto-level"); ratified by its
merge.** The third of three PRs (v0.4.28 the meter, v0.4.29 the compressor).

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The master auto-level and the `audio.loudness` alert (§8.2 #3; U7 closed).** **Auto-level:** a slow gain on the master bus toward the show's `loudnessTargetLufs` (default −16), after the master gain and before the compressor, so the compressor and the limiter still guard it. The loop is closed on the program meter's short-term loudness (v0.4.28), read once per audio block. The gain stays within ±6 dB and moves at most 0.5 dB/s. It holds still within ±1 LU of the target, so the 3 s window's delay cannot make it hunt. It freezes below the gate: with no short-term reading yet, or a reading 20 LU or more under the target (a pause, silence), the gain holds, so silence never pumps it up. Each block ramps linearly from the last block's gain. Off, it is a bypass. **The show's choice:** `show.audio.autoLevel` (boolean, default true) in `schemas/manifest.v0.4.json`; `show.load` sets it with the show's target, starts its gain from 0 dB, and logs `master auto-level in force`. Before any `show.load` it is off. **The tick gains** `audioAutoLevel` (`enabled`, `source`: `show`, `default` or `none`, `targetLufs`, `gainDb`, the gain in force), engine-owned and always emitted; the control plane passes it through, null with no fresh engine report. **The alert:** `audio.loudness` (warning) when the program's short-term loudness is more than 3 LU over the target in 10 consecutive fresh reports (about 10 s); it clears after 5 at or under that line, or when no show is loaded. A report with no short-term reading counts neither way. Its reason names the excess, the target, and the auto-level's gain or that it is off. The board's alert table gains its meaning. **This changes what every show sounds like:** a show that declares nothing is levelled toward its target, within ±6 dB. Not built here: a quiet-program warning, and the board's live loudness meter (the operator's "later"). | 8.2, 10.1, 10.1.1, 10.1.2; the manifest schema (`show.audio.autoLevel`) | `autolevel.rs` tests (7: off a bypass; raised at 0.5 dB/s to +6; lowered to −6; the deadband; frozen below the gate and with no reading; `set` starts again; the block ramp); `tests/master_autolevel.rs` (5: off before a show; a quiet program raised slowly to +6 in the real graph; a loud program settles within the deadband; a pause holds the gain; `show.load` on by default and off with a show's target); `alerts.test.ts` +2 (raise after 10, reset by one report under the line, the "more than 3" edge, no reading counts neither way, clear after 5; off named, unload clears, an older engine raises nothing); `AlertMeaningTests` (the board's table knows the id); `mirror.rs`; `board-v2-fields.test.ts`; the dress's `[U7]` auto-level gate (on, `default`, gain within ±6) |

v0.4.29 — **drafted by engineering under the operator's master-dynamics
rulings of 2026-12-06 ("On, gentle, should be the default master preset …
The user should also be able to turn master compression off"); ratified by
its merge.** The second of three PRs (v0.4.28 was the meter).

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The master compressor (§8.2 #1; U6 closed).** The master bus compresses after the bus sum and the master gain, and before the limiter, which stays the only ceiling. Feed-forward and stereo-linked: one gain for both channels, from the mean of their squares, through a one-pole RMS detector (10 ms). The gain computer has a threshold, a ratio and a quadratic soft knee, in dB. The reduction follows it with an attack and a release time constant. There is no makeup gain, so the compressor never raises the level. With no reduction the gain is exactly 1.0, and the input passes bit for bit. **Presets**, one table in the engine (`compressor::PRESETS`), so voice and instrument presets and later effects are more rows: `gentle` (−20 dBFS, 2:1, 6 dB knee, 10 ms attack, 200 ms release), **the default**; `medium` (−24, 3:1, 6 dB, 8 ms, 150 ms); `strong` (−28, 4:1, 4 dB, 5 ms, 100 ms); `off`, a bypass. **The show's choice:** `show.audio.compressor` (`schemas/manifest.v0.4.json` `CompressorSpec`) names a `preset` (default `gentle`) and may override any of `thresholdDbfs` (−60–0), `ratio` (1–20), `kneeDb` (0–24), `attackMs` (5–500; no gain moves faster than §8.7.1's 5 ms ramp) and `releaseMs` (10–5000). `off` ignores the overrides. It is in force from `show.load`, like the limiter's ceiling, and the engine logs `master compressor in force` with every parameter. Before any `show.load` the graph runs the bypass. An unknown preset in a package that skipped the schema is logged as an error, and the default applies. **The tick gains** `audioCompressor` (`preset`, `source`: `show`, `default` or `none` before a load, and the five parameters as applied) and `masterCompressorGrDb`, the most gain reduction since the previous tick in dB, held when no audio block rendered. Both are engine-owned and always emitted. The control plane passes them through: null and −1 with no fresh engine report. **This changes what every show sounds like:** a show that declares nothing is compressed `gentle`. Assets levelled to §11's −16 LUFS sit near the knee and are barely touched; summed beds and hot live sources are evened out (the 12-04 known limit #8). Not built here: runtime control (a command, the board's curve and spectrum view), and per-sound-type presets. Those are the operator's "later". | 8.2, 10.1, 10.1.1; the manifest schema (`show.audio.compressor`) | `compressor.rs` tests (8: the static curve at five points; a steady tone reduced by the curve through the detector; transparency below the knee, bit for bit; `off` a bypass; attack and release constants; one gain for both channels; a show's preset and overrides, `off`, the attack floor and an unknown preset; the presets' order); `tests/master_compressor.rs` (5: the bypass before a show; `gentle` through `apply`, its reduction reported and taken; the limiter still the ceiling; `show.load` setting `gentle` by default, a show's overrides, and `off`); `prompt06`'s allocation gate (the render, compressor included); `mirror.rs`; `board-v2-fields.test.ts` (passthrough, null and −1 without a fresh report); the dress's `[U6]` gate (`gentle`, `default` on the gate tick) |

v0.4.28 — **drafted by engineering under the operator's master-dynamics
rulings of 2026-12-06 (the compressor on by default with a "gentle" preset;
loudness-safe output is "measure, warn and auto-level"); ratified by its
merge.** This row is the meter: the first of three PRs (the meter, then the
compressor and its presets, then auto-level and the `audio.loudness` alert).

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The program's loudness and true peak, measured (§8.2 #3's meter and #4, peak metering; U7's first part).** The engine reads what leaves the master limiter, the program itself, per ITU-R BS.1770-4: K-weighting (the shelf and the RLB high-pass at 48 kHz, the recommendation's own coefficients), the mean square of each channel summed (L and R weigh 1.0), `−0.691 + 10·log10`. The tick gains four engine-owned §10.1 fields, always emitted (§10.1.1). `programMomentaryLufs`: the last 400 ms. `programShortTermLufs`: the last 3 s. `programIntegratedLufs`: gated per BS.1770-4 (400 ms blocks stepped 100 ms; the −70 LUFS absolute gate, then the −10 LU relative gate), from `show.load` or the last accepted `record.start`, whichever came later; the engine logs each restart. `programTruePeakDbtp`: the highest true peak (BS.1770-4 Annex 2, the limiter's own 4× filter) since the previous tick, held when no audio block rendered since. `−1` means no measurement exists (a window not yet full; no block above the gate; an older engine, defaulted on read; a stale engine report on the control plane's tick), the v0.4.26 sentinel. Silence reads −70 LUFS (the absolute gate) and −120 dBTP (the bus meters' floor), real readings, never −∞. The integrated gate is kept as 0.01 LU bins, so a block within 0.01 LU of the relative gate may count on the wrong side. The meter allocates nothing in the audio render (§8.9). Nothing audible changes. | 8.2, 10.1, 10.1.1 | `loudness.rs` tests (8: EBU Tech 3341's 1 kHz −23 dBFS reading −23.0 LUFS ±0.1 on all three; its relative-gate cases 3 and 5; silence; no reading before a window is full; K-weighting's shape; the reset; true peak between samples); `tests/program_loudness.rs` (4: the program through the graph; the true peak after the limiter; the reset; the reset command through `audio_control::apply`); `telemetry.rs` (the tick takes and holds the true peak); `prompt06`'s allocation gate (the render, meter included); `mirror.rs`; `board-v2-fields.test.ts` (passthrough, −1 without a fresh report); the dress's `[U7]` gate (measured on the gate tick) |

Row 1 adds fields only: no command, frame kind, error code or default
changes, and nothing in the program's audio.

v0.4.27 — **drafted by engineering under the operator's GPU ruling of
2026-12-05 (an explicit GPU setting, reported in telemetry; discrete stays the
default until an A/B dress and a soak say integrated is safe); ratified by its
merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **Which GPU the engine renders on, chosen and reported.** `NBE_GPU=discrete\|integrated\|auto` picks the adapter by its kind from wgpu's list (discrete: the first discrete GPU; integrated: the first integrated; auto: wgpu's own default). If the asked-for kind is absent, the first adapter is used and reported as what it is. Precedence: `NBE_GPU`; else wgpu's `WGPU_POWER_PREF` (`low` integrated, `high` discrete, R31's measurement switch, kept); else **discrete**, the default. An unrecognized `NBE_GPU` is logged as an error and the default used. The tick gains `gpu`: `setting`, `source` (`NBE_GPU`, `WGPU_POWER_PREF`, `default`), `adapter` (the name; `none` before the render loop opens a device), `kind` (`discrete`, `integrated`, `virtual`, `cpu`, `other`; `none` before). Engine-owned, always emitted; the control plane passes it through, null with no fresh engine report. The engine's `gpu adapter selected` log line gains `setting` and `source`. | 10.1, 10.1.1 | `gpu.rs` `setting_tests` (2: the setting's precedence and refusal; the adapter picked by kind, not order, with fallbacks); `telemetry.rs` (the line on every tick, setting alone before the device); `mirror.rs`; `board-v2-fields.test.ts` (passthrough, null without a fresh report) |

Row 1 changes no default: an engine started without `NBE_GPU` renders on the
discrete GPU as before. Field additions only otherwise.

v0.4.26 — **drafted by engineering under the operator's board v2 notes of
2026-12-04 (the health panel: CPU and GPU, "say what each measures");
ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The engine's load on the tick.** Three engine-owned §10.1 fields, always emitted (§10.1.1). `engineCpuPercent`: the engine process's CPU time over the wall time since the previous tick (`CLOCK_PROCESS_CPUTIME_ID`, every thread summed), percent of one core, so 200 is two cores busy. `frameWorkMsMax` and `frameWorkMsMean`: each frame's timed work (the draw, the record handoff, the stream's send) over the frames since the previous tick, the slowest and the mean, in ms; read against the frame budget, 1000 / house rate. This is wall time on the render thread, **not** GPU occupancy. `renderGpuTimeMs` stays as it is: a stub the engine sends as 0.0, which this row does not change. For all three, `-1` means no measurement exists (the first tick, before a window exists; a window with no frame; an older engine, defaulted on read; a stale engine report on the control plane's tick), the `streamBufferMs` sentinel's meaning; never a fabricated 0. The render thread records with atomics only, so it never waits on the tick. | 10.1, 10.1.1 | `telemetry.rs` `load_tests` (2: the frame-work window, taken and restarted; CPU over wall, first tick, two cores, a failed clock read); `thread_time.rs` (the process clock counts every thread); `mirror.rs` (both sides' keys); `board-v2-fields.test.ts` (passthrough, -1 without a fresh report) |

Row 1 adds fields only: no command, frame kind or error code changes.

v0.4.25 — **drafted by engineering under the operator's board v2 notes of
2026-12-04 (the status banner: on air vs connected vs muted, take timers);
ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **What an operator surface needs to tell on air from connected and muted.** The status snapshot gains: `viewItemStartFrame` (§5.9.4's start frame, already on the render node's resync, now on the client snapshot for an on-air clock); `viewSources` and `previewSources` (the live sources each bus's item puts on air: a live item's own `sourceId`, and every camera and guest element of its scene, named as the engine's `liveInputs` lines name them, `camera:<id>`, `guest:<id>`); `audioBuses` (each bus set so far: `muted`, `gainDb` or null); `guests` (each guest: `guestId`, `displayName` or null, `muted`). `show.getState`'s items gain `sceneRef` (or null). The tick gains `recordLiveSince` and `streamLiveSince`: when the output went live as the operator sees it (the engine reported the take recording, the publisher live), ms since the epoch, null while not live; control-plane owned. | 5.4.1, 10.1, 16.1 | `board-v2-fields.test.ts` (4: sources of a scene, a live item, a slate; the snapshot's fields; `sceneRef`; the live-since clocks set, held, cleared and restarted); `alerts-server.test.ts`'s pinned key list |

Row 1 adds fields only. No command, frame kind, manifest field or error code
changes, and no engine change.

v0.4.24 — **drafted by engineering under the user's ruling of 2026-12-04
(GUI decision 2: "a local-monitor-only exception to §5.8 for path c (low-rate
thumbnails) as an interim, behind a flag, off by default in dress and soak
runs ... with its limits and an expiry condition (replaced when b lands)");
ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The local-monitor exception to §5.8.** On the engine's machine, behind `NBE_PREVIEW_THUMBS=<port>` (off by default), the engine reads the Preview (never the View) back at most 5 times a second and serves it on `127.0.0.1` to the local board, only while a client is connected, adding no device poll (the map completes inside the render thread's own per-frame submit). The dress's gating run and every soak leave it off; CI runs the dress again with it on and a client draining frames, gated the same. Expires when the IOSurface-over-XPC path lands. | 5.8 | `thumbs.rs` (loopback bind, header); `preview_thumbs.rs` (off by default; no client, no readback; a client gets the Preview's own pixels; every 6th frame at 30 fps; busy buffers skip and never wait; the client's departure stops readbacks); CI's thumbnails-on dress |

Row 1 adds an engine flag and a loopback port. No command, frame kind,
telemetry field, manifest field or error code changes.

v0.4.23 — **drafted by engineering under the user's ruling of 2026-12-04
(GUI decision 6: "Sound playing state: yes, as a PR with a spec row");
ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **`soundboardVoices` on the tick.** The soundboard voices playing now, oldest first, one line each: `playbackId` (the trigger's), `assetId`, `elapsedMs` and `durationMs`. Empty when none play. No "stopping" flag: a stop's 10 ms ramp (§8.7.1) ends a voice inside the block it lands in, so a stop empties the voice's line on the next tick. Engine-owned and always emitted (the empty list is the stub, §10.1.1); the control plane forwards it while the engine's report is fresh and emits `[]` otherwise, since it must not claim a sound plays that it has not been told of. The engine republishes the list the block a voice starts or ends, and its elapsed times on the meter window's boundary (§10.1's 1 s). Before it, a voice's start and end reached only the engine's log; an operator surface could show the sfx meter and nothing about what was playing. | 10.1 | `soundboard_voices.rs` (5: empty stub, a voice from its first block to its end, the elapsed time on the window boundary, two voices oldest first with stop-all clearing them in one block, an older engine's tick without the field still parsing); `telemetry.test.ts` (forwarded while fresh, `[]` stale or absent, a malformed line refused); the operator shell's board shows them |

Row 1 adds one tick field with an empty default. No command, frame kind,
manifest field or error code changes; an older control plane refuses the
field (its engine schema is strict), so the engine and control plane ship
together, as every tick field has.

v0.4.22 — **drafted by engineering under the user's direction of 2026-11-24
item 4 (clean feed, third of the three features; "treat clean feed as
touching the recording path"); ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **Clean feed: `outputs.record.source: "program" \| "clean"`** (default `program`). A clean take records the View without its overlays and graphics. The scene stage, the fallback slate and the fade to black stay in it: they are the program's state, not burned-in graphics. The View, the stream and preview still carry the program. The engine draws the clean feed as a second composite pass of the scene-stage layers, in the View's own submission, into the take's pool surface (zero-copy) or a built-in target (readback). The stream, which otherwise shares a record surface, takes its own while a clean take runs. Read at `record.start`, like `tapPath`. | §9.3, §9.3.1 (new), §9.7 | `render.rs` `set_clean_feed`, `encode_composite`; `record/feed.rs` `begin_tap_frame`; `tick.rs`; `directive.rs` `record_source`; `nbe-core` `RecordSource`; `schemas/manifest.v0.4.json`; `tests/clean_feed.rs` |

Row 1 adds one manifest field with a default, so every existing package keeps its meaning. No command, frame kind, telemetry field or error code changes.

v0.4.21 — **drafted by engineering under the user's direction of 2026-11-24
item 4 (`itemStatus`, second of the three features); ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The `itemStatus` push frame.** One frame per rundown item whose state changed, to every observer, after the change's `stateVersion` bump: `itemRef`, `from`, `to` (§17.3 states; `from` null for an item new to the rundown, `to` null for one that left it) and `stateVersion`. Whatever changed the item sends it: an operator or automation command (after that command's `stateChange`), or the render node's own `itemEvent` (an item ending, MISSING or in ERROR). That last path sent no frame before this, so a client learned of it only from its next poll. The operator shell refreshes its rundown on the frame. | §5.4.1 | `server.ts` `emitItemStatus`; `protocol.ts` `ItemStatusFrame`; `nbe-protocol` `PushFrame::ItemStatus`; `Frames.swift` `ItemStatusFrame`; `item-status.test.ts`, `mirror.rs`, `ProtocolTests.swift` |

Row 1 adds a push frame kind, mirrored in Rust and Swift. A client that does not read it ignores the kind (§5.4.1 rule 5); no command, schema field or error code changes.

v0.4.20 — **drafted by engineering under the user's direction of 2026-11-24
item 4 (`view.ftb` first of the three features); ratified by its merge.**

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **`view.ftb`: fade the whole View to black, or back.** The View's last stage, above the scene, overlays, graphics and the fallback slate, ramped linearly over `durationFrames` (30 by default) of the master clock, from the current level. A take does not lift it; `on: false`, a load or an unload does. The control plane holds `ftbActive` in the resync and the journal; a resync lands at once | §7.16, §16.2, §5.9.4 | this version's PR |

Row 1 adds a command (operator and admin) and one resync field, mirrored by `nbe-protocol`'s command list and the operator shell's catalog. No frame kind, schema or error code changes.

v0.4.19 — **drafted by engineering under the user's direction of 2026-11-24
item 3 (the user's lean: "state that overlays are linear-only now and warn in
preflight on other easings"); ratified by its merge.**

| # | Change | Sections | Decision |
|---|---|---|---|
| 1 | **Overlays animate linearly, with no delay.** Another easing or a `delayFrames` on an overlay animation is a preflight warning (`overlayEasing`, `overlayDelay`). | §7.10, §19 | The honest middle: the schema keeps the six easings, and preflight says what will be drawn |

Row 1 adds two preflight warnings and changes no schema or wire. A package that declares them still loads; under §16.1's warnings policy, `show.start` then needs `allowWarnings`.

v0.4.18 — **drafted by engineering under the user's direction of 2026-11-24
item 3 (the user's lean: "overlay.hide takes an optional exit animation");
ratified by its merge.**

| # | Change | Sections | Decision |
|---|---|---|---|
| 1 | **`overlay.hide` takes an optional `animation`**, the same shape as `overlay.show`'s; its `durationFrames` is the exit's length. | §16.6 | The render node honoured `animation.durationFrames` on a hide all along, but the wire's strict `{ overlayId }` could not reach it (the v0.5 outline's §1 item 4). Optional, so a hide without it uses the package's own exit, as before |
| 2 | **`overlay.show`'s payload row matches the tree.** `animation` is an object, `{ durationFrames?, delayFrames?, easing? }`, not a string. | §16.6 | The control plane has accepted the object, and only the object, since Prompt 07. The row was wrong |

Row 1 is a wire addition: one optional field on a command payload, mirrored by the operator shell's command catalog. No frame kind, schema or error code changes.

v0.4.17 — **drafted by engineering under the user's direction of 2026-11-24
item 3 ("the outline's (b) rulings are yours now", with the user's leans);
ratified by its merge.** Each row records a decision and its reason. The
v0.5 outline's §1b lists them beside the items they close.

| # | Change | Sections | Decision |
|---|---|---|---|
| 1 | **Overlays composite on the View only.** | §7.10 | As built since Prompt 07: the overlay level is the program's downstream keyer, and the Preview checks the next scene |
| 2 | **§16.7 rule 1 struck.** "Breaking override items appear first" named a category the payload cannot express. | §16.7 | The smallest honest option: a sender gives a first-place item the top priority, which rule 2 orders |
| 3 | **Preflight's time bound is implementation-defined.** A timeout refuses `E_PREFLIGHT_FAILED`, and its details are informative. | §19.4 | The smallest honest statement: the defect was fixed in code, and a normative number would bind one machine |
| 4 | **AC-11 is the whole benchmark contract.** | §22 (AC-11) | No second benchmark section |
| 5 | **Build, release and packaging are out of this specification by design** (not out of v1). | §23 | Engineering process, not the show's contract |

The other two of the outline's (b) rulings change code and ride their own PRs: `overlay.hide`'s optional exit animation, and linear-only easing with a preflight warning. No wire, schema or code change in this version.

v0.4.16 — **drafted by engineering under the user's mandate of 2026-11-21,
ruling of 2026-11-22 01:28 and direction of 2026-11-24 item 2 ("decide the
master-clock restart fix yourself"); ratified by its merge.** As v0.4.9.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The show's clock continues across a render node restart.** The resync snapshot carries `masterFrame`: the frame the show's clock reads at the send, uncapped (the last report advanced at the house rate by all the time since). A render node whose clock is stopped starts it so that it read that frame at the resync's receipt, taken before the package load. A render node whose clock runs keeps its own. **The decision and why:** the clock continues, rather than the control plane re-basing `t0` on a new clock. Continuing keeps every master-frame reckoning whole (the View item, the take's start estimate, timed ends, automation), not the View item alone. Uncapped, because the drill's outage (1.7–2.7 s to the resync, on a report up to 1 s old) runs past #203's two-second window, and a capped estimate would trail by up to about 50 frames. Anchored to the receipt, because the resync loads the package before it starts the clock (about 1.8 s), and a clock started "at the frame, now" came back 55 frames behind (measured) | §5.9.4 | this version's PR |

Row 1 adds one field to the `show.resync` snapshot. It is `null` from a show that is not running, and an engine that ignores it starts at 0, as before. The failover drill now asserts the View item's position does not jump (within 6 frames). No frame kind, schema or error code changes.

v0.4.15 — **drafted by engineering under the user's mandate of 2026-11-21
and ruling of 2026-11-22 01:28; ratified by its merge.** As v0.4.9.
Housekeeping from the v0.5 outline's refresh (§1a item 9).

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The master clock state is the render node's.** The tick carries the engine's own `masterClockState` (§11.4: `RUNNING` or `STOPPED`). The control plane reports it on the tick, in §10.4's status and in `renderNode.clockState`: `UNKNOWN` without a fresh report, and `showState` from an engine older than the field. Until now `renderNode.clockState` was always the control plane's `showState`, so the wire said `RUNNING` while the engine's clock was still `STOPPED`, which made finding R5 read as a clock defect for a month. `engineHello` (v0.4.9 row 3) already carried the clock at connect; the tick now carries it after connect | §10.1, §10.4, §11.4 | this version's PR |

Row 1 adds one engine telemetry field, `masterClockState`, with its audit
trio: the mirror's telemetry fixture samples it, and `protocol.ts` and the
control plane's tick mirror it. It is optional on read so that an older engine
stays readable. `masterClockFrame` is unchanged. No frame kind, directive or
manifest schema changes.

v0.4.14 — **drafted by engineering under the user's mandate of 2026-11-21
and ruling of 2026-11-22 01:28; ratified by its merge.** As v0.4.9.
Housekeeping from the v0.5 outline's refresh (§1a item 2).

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **Decode failures reach the tick.** `decodeFailuresTotal` and its subset `unattributableDecodeFailuresTotal` count the video assets that failed to decode at `show.load`. The engine has counted both since Prompt 07's F1/F2 round, but nothing published them (the v0.5 outline's §1 item 2) | §10.1 | this version's PR |

Row 1 adds two engine telemetry fields, additive and defaulted
(`readAheadMissesTotal`'s shape), with their audit trio: the mirror's
telemetry fixture samples them, and `protocol.ts` and the control plane's tick
mirror them. No frame kind, directive or manifest schema changes.

v0.4.13 — **drafted by engineering under the user's mandate of 2026-11-21
and ruling of 2026-11-22 01:28; ratified by its merge.** As v0.4.9. Both rows
are housekeeping from the v0.5 outline's refresh at `0a14f0e` (§1a items 1 and
10; the user's word of 2026-11-23, "go ahead with (a)").

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **`error.details`.** An error response may carry `error.details`, an object of facts about the refusal. A key a section names is normative for that refusal (today, §5.9.4's `reason`); the others are informative. The control plane has sent it since 2026-09-08 (a deviation recorded in `docs/prompt-map-07-13.md`), and v0.4.9 and v0.4.12 cite `details.reason` although §5.4 never defined it | §5.4 | the preflight bound (2026-09-08); #131 (`137b7fc`) |
| 2 | **§15's heading** drops "v0.3": its body is the v0.4 manifest schema. Editorial | §15 | — |

No schema, wire or code change. The control plane's `ErrorResponse`
(`protocol.ts`) already types `details` as optional. `nbe-protocol`'s
`ErrorBody` mirrors `{code, message}` and, without `deny_unknown_fields`,
reads past `details`.

v0.4.12 — **drafted by engineering under the user's mandate of 2026-11-21
and ruling of 2026-11-22 01:28; ratified by its merge.** As v0.4.9.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **`E_RECOVERING`.** The refusal a restarted control plane gives while its journal says a show was running and it waits (at most 15 s) for the render node's hello has its own code, so a client can retry it instead of reporting a state error. It was `E_FORBIDDEN_STATE` with `details.reason: "recovering"`; the reason is kept. Review4's §16 draft for #131 (`sprint/review4/spec-drafts.md`), left out of v0.4.9. | §5.9.4, §16 | this version's PR |

Row 1 adds an error code, mirrored by `nbe-protocol`'s `ErrorCode` and the
control plane's `ErrorCodeSchema`; `nbe-protocol`'s mirror tests pin all three
to §16. No schema or command change.

v0.4.11 — **drafted by engineering under the user's mandate of 2026-11-21
and ruling of 2026-11-22 01:28; ratified by its merge.** As v0.4.9.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **The take's start frame is the engine's clock estimated now.** The control plane's `viewItemStartFrame` at a take (and a recall that changes the View) is the engine's last reported master frame advanced at the house rate by the time since, while the clock advances, for at most 2 s; it was the last report alone, up to a telemetry interval (1 s) behind, which a resync of a healthy engine then applied. The finding was preserved from #131. | §5.9.4 rule 1 | #203 (`1246b2f`) |
| 2 | **A re-issue owed to a restarted engine claims its outputs until it goes out.** From the hello that names a new `engineInstanceId` until the re-issue is sent (the new engine applied its resync), each output owed a re-issue is claimed as a pending command's is (§10.1.3): the new engine's reports, which read no take and no stream because nothing has been re-sent yet, neither correct the belief nor raise `stream.divergence` or `record.failed`. The claim passes to the re-issued start at its acceptance, ends with an operator command on that output or `show.stop`/`show.load`/`show.unload`, and expires after 10 s like a command's window (the expiry alert `command.unacknowledged.<output>`, then a later report may correct). What is re-sent is decided when it goes out, from the belief then, so a stop accepted meanwhile is not undone; and the re-issue is the control plane's, not the connection's, so a restarted engine whose connection drops before its resync is applied is still owed it. Observed before: the stream belief went live → idle → live within about 1 s of an engine restart (the operator-signals e2e); and a `stream.stop` accepted in that gap was followed by the re-sent `stream.start`. | §5.9.4, §10.1.3 | this PR |

v0.4.10 — **drafted by engineering under the user's mandate of 2026-11-21
and ruling of 2026-11-22 01:28; ratified by its merge.** As v0.4.9: it writes
down behaviour merged on main, each row naming the PR that built it.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **A decoder starved at `show.load` is retried once.** A video asset whose decode at load fails with a transient VideoToolbox status (the class preflight already retries, -12911 among it) is decoded again once, 500 ms later; a second failure fails the asset as before. | §12.8.1 rule 1 | #197 (`5f21dac`) |
| 2 | **Case C: a show the control plane cannot identify is held, never resynced off air.** A restarted control plane that cannot adopt a running show (another package or load generation, a journal not `RUNNING`, no package, an unreadable package), or one with no journal whose first render node reports `showRunning`, sends that connection no resync: it stays unregistered and the picture stays. `engine.unidentified` (critical) says why, audited `controlPlane.refused`. The hold lasts until the operator's `show.load` or `show.unload`, which sends the resync from the control plane's state and so ends what is on air (neither is `RUNNING`), or the admin's `show.adopt { force: true }`, which keeps it (row 6); while it lasts, a render node that reconnects still running a show is held again. A render node running nothing is resynced (case D). | §5.9.4, §10.1.2 | #199 (`08ddd97`) |
| 3 | **The restart note.** An adoption raises `controlPlane.restarted` (info): the show adopted and preflight not re-run, the automation actions dropped, the rundown items marked `DONE`, and a recording disagreement (the render node's kept). The adopted show's end clears it. | §5.9.4, §10.1.2 | this PR |
| 4 | **A restarted engine is re-sent its guests.** Each guest the control plane believes connected is re-sent its `guest.connect` as accepted, and `guest.mute` if muted, whatever the show's state, audited `guest.reissued`; the WHIP URL is never logged. | §5.9.4 | this PR |
| 5 | **The read-ahead's uploads are bounded by time, not only by count.** Beyond each on-air clip's first upload of a frame, the staging copies may spend a quarter of the frame period; past it a clip uploads only a frame its window needs within 2 frames. The render thread still never blocks (rule 4). | §12.8.1 | #201 |
| 6 | **`show.adopt { force: true }`: the operator takes over a held show as it runs.** The third choice in a case C hold. Unlike `show.load` and `show.unload`, it keeps the picture: the control plane adopts the held render node's show from its hello and sends the adopting resync. No rundown is known and preflight is not re-run; `controlPlane.restarted` says so. Admin-only, like `show.start`: it commits the control plane to what is on air. Audited `controlPlane.adopted` with `forced: true`. | §16.0, §16.1, §5.9.4 | this PR |

Row 6 adds a command, `show.adopt`, mirrored by `nbe-protocol`'s command list and the shell's catalog. No schema or error-code change. Rows 2 and 3 add two alert ids.

v0.4.9 — **drafted by engineering under the user's mandate of 2026-11-21
and ruling of 2026-11-22 01:28 ("decide, implement, validate and merge without
asking, and don't create approval checkpoints"); ratified by its merge.** It
writes down behaviour already merged on main, so that the SPEC describes the
tree: each row names the PR that built it. The drafted texts are the ones
those PRs carried in their bodies (and `review4/spec-drafts.md` in the
sprint record), applied as drafted unless the row says otherwise.

| # | Change | Sections | Built by |
|---|---|---|---|
| 1 | **Ticker limits and expiry.** At most 30 items of at most 120 characters; an override over either limit, or a `prepend`/`append` whose result would pass 30, is refused `E_BAD_PAYLOAD` naming the limit, nothing truncated. `ttlSec` counts from acceptance; the control plane removes an expired item within a second and sends the render node the resolved queue, and an expiry restarts `ticker.notOnAir`'s settle window as a ticker command does. | §16.7 | #128 (`07ce622`) |
| 2 | **Disk-full does not stop control.** An on-air command whose audit row cannot be written takes effect with its normal reply and raises `audit.sinkFailed`; a state journal that cannot be written raises the same alert with its own reason; a new connection whose auth row cannot be written is refused HTTP 503 `E_DISK`. | §10.1.2, §16 | #129 (`76abcf3`) |
| 3 | **`engineHello`.** The render node's first frame on every connection says what it holds; a new `engineInstanceId` is audited `engine.restarted`. | §5.9.3 | #130 (`962c7e5`) |
| 4 | **Adoption after a control-plane restart.** A control plane that restored a journal waits (at most 2 s) for the connection's `engineHello`, and adopts a running show when the render node reports `showRunning`, the journal's `showState` was `RUNNING`, and the package path and load generation match: on-air facts from the hello, the rundown from the journal, `stateVersion` = max(journal, hello's `lastAppliedStateVersion`) + 1; otherwise it resyncs as for any connection and audits `controlPlane.notAdopted`. A saved journal alone never starts a show. The journal also carries the load generation and the count of queued or timed automation actions, which an adoption reports as dropped (never fired late). Audit events `controlPlane.adopted` and `controlPlane.notAdopted`. **Not applied from the draft:** a new `E_RECOVERING` code. Commands refused while waiting for the hello carry `E_FORBIDDEN_STATE` with `details.reason: "recovering"`, as built. ~~**Not built (the recovery cases left open):** case C's refusal and the operator's banner (review4 7b-ii), and case E's re-issue of guest starts.~~ *(§2c: built, v0.4.10 rows 2–4.)* The re-issue of record and stream starts after an engine restart (7c) is row 10. | §5.9.4, §5.1, §10.7 | #131 (`137b7fc`) |
| 5 | **`ticker.notOnAir`** (critical): 2 s after the ticker last changed (a `ticker.*` command, `show.load`, `show.unload`, or a TTL expiry) and after the render node registered, a fresh report's `overlayState.tickerOverrideItems` differs from the control plane's count. | §10.1.2 | #133 (`3199aa9`), #128 |
| 6 | **The render node reports its take, and a take that is not running while believed is an alert.** `recordTake { state, reason }` on every tick: `"recording"`, `"failed"` (the take's record thread ended without a stop, `reason` saying why) or the `"none"` stub. `record.failed` (critical): believed recording, no record command or `show.stop` pending, and a fresh report after the record anchor reads `"failed"` or `"none"` (an engine restart ends a take). Replaces "the render node reports no record state". | §10.1, §10.1.2 | #191 (`7040e9a`), #195 |
| 7 | **`E_DISK`'s meaning** covers every failed disk write the control plane or the render node reports: a recording or media file, the control plane's audit log or state journal (row 2's 503). | §16 | #129 |
| 8 | **A take's audio and video cover the same span of the show.** Video PTS are the take's master frames less its first, so a skipped frame is a held frame; the take's audio is placed on the master clock as the driver pushed it and cut to `[first video frame, last video frame + 1)`, padded with silence where the tap fell short. | §9.3 | #187 (`049c8c1`), #190 (`dabfa6f`) |
| 9 | **Every closed meter window reaches a tick.** Each window the engine closes is also merged, by max, into what the next tick carries, so a window that closes and is replaced before a tick reads it (the window and the tick slide under load) still reaches the operator; a tick with no window closed since carries the latest again. Observed lost on CI before: a 0.4 s stab peaked at -20.7 dBFS on the bus and every tick read -120. | §10.1 | #193 (`f093f1e`) |
| 10 | **An engine restarted mid-show is re-sent the take and the stream.** A new `engineInstanceId` while the show is RUNNING with a take or a stream believed on: once the new engine has applied its resync (or at once, if its hello comes after), the control plane re-sends the `record.start` and `stream.start` it accepted, each at its own new version and under the command's own window, audited `record.reissued` / `stream.reissued` (a stream URL is never logged). The belief does not change. The payloads are held by the control plane in memory, never in the journaled or served state. A reconnect of the same engine process is re-sent nothing. | §5.9.4 | #198 (`740dc30`) |

No schema change: `schemas/manifest.v0.4.json` is untouched by v0.4.9. Rows 3
and 6 are wire additions (a new frame kind; a new tick field, always emitted
with its stub), each mirrored by `nbe-protocol`'s mirror test. No error code
is added (row 4).

v0.4.8 — **drafted in the recall fix's PR (branch `prompt13-recall-fix`,
2026-10-03); ratified by the user's merge of that PR** (the user's word of
2026-10-03: the row change rides as v0.4.8 row 1, ratified by the merge). Until
that merge, this entry and the passages it names are a candidate. It is the
first change under §13.4.1 since the table was ratified (v0.4.7 row 9): a row
change is a spec change. **Row 2** was drafted in the take-duration fix's PR
(branch `take-duration-fix`, 2026-10-05). It is ratified by the user's merge of
that PR, on the user's word of 2026-10-04, and until then it is a candidate
(merged as `f1524d2`). **Row 3** was drafted in the resync-end fix's PR (branch
`resync-end-fix`, 2026-10-07). It is ratified by the user's merge of that PR,
on the user's word of 2026-10-06, and until then it is a candidate (merged as
`9e8b46c`). **Row 4** was drafted in the zombie-registration fix's PR (branch
`zombie-resync-fix`, 2026-10-08). It is ratified by the user's merge of that
PR, on the user's word of 2026-10-08, and until then it is a candidate
(merged as `7cd9d1a`). **Row 5** was drafted in the package-reconcile PR
(branch `package-reconcile`, 2026-10-09). It is ratified by the user's merge
of that PR, on the user's word of 2026-10-08, and until then it is a
candidate (merged as `b961cc5`). The user's word of 2026-10-09, ruling on the
PR's two-key pass, amended it before ratification: a resync at a failed
identity now retries the load. **Row 6** was drafted in the (C) fix's PR
(branch `show-stop-quiesce`, 2026-10-14). It is ratified by the user's merge
of that PR, on the user's ruling of 2026-10-14, (C), and until then it is a
candidate (merged as `95583c5`). **Row 7** was drafted in the re-resync PR
(branch `resync-request-audit`, 2026-10-14). It is ratified by the user's
merge of that PR, on the user's ruling of 2026-10-14 (the split), and until
then it is a candidate (merged as `461a30b`). **Row 8** was drafted in R17
spine part A's PR (branch `operator-signal-lane`, 2026-10-15). It is ratified
by the user's merge of that PR, on the user's design ruling of 2026-10-15 and
the witness ruling of the same day, and until then it is a candidate
(merged as `be7a5d8`). **Row 9** was drafted in R17 spine part B's spec-row PR
(branch `spine-b-domain-row`, 2026-10-16), before any implementing prompt. It
is ratified by the user's merge of that PR, on the user's rulings of
2026-10-16 (the automation transition, and the row's scope), and until then it
is a candidate (merged as `9e6239c`). **Row 10** was drafted in R17 spine part
B's belief-row PR (branch `spine-b-belief-row`, 2026-10-17), before any
implementing prompt. It is ratified by the user's merge of that PR, on the
user's rulings of 2026-10-16 (the precedence amendment, and the pick of (a))
and 2026-10-17 (the amended precision clause and the late-acknowledgement
rule, signed off), and until then it is a candidate (merged as `c1fe348`).
**Row 11** was drafted in R17 spine part B's implementing PR (branch
`r17-spine-b-impl`, 2026-10-17), as an early commit. Its candidate text was
reviewed before dispatch as the brief's Appendix A, on the user's rulings of
2026-10-17 (D1–D6 and D2a). It is ratified by the user's merge of that PR, and
until then it is a candidate (merged as `5043ccf`). **Row 12** was drafted in
R20's fix PR (branch `r20-clip-falsify`, 2026-10-18), as an early commit, from
the design record the user ratified on 2026-10-18 with four amendments (the
residency clause, the audio scope, the rung-2 interaction with a shrink policy
deferred, and K in frames). It is ratified by the user's merge of that PR, and
until then it is a candidate (merged as `88c8316`). **Row 13** was drafted in
the residency honesty PR (branch `loop-residency-honesty`, 2026-10-19), as an
early commit, on the user's order of 2026-10-19: the air-readiness queue's
first item, dispatched after R20's closure. It is ratified by the user's merge
of that PR, and until then it is a candidate (merged as `cd3f0c6`). **Row 14**
was drafted in the limiter PR (branch `limiter-8-2`, 2026-10-21), as an early
commit, on the user's rulings of 2026-10-21: the device-audio design record's
D4 (the limiter first, its own PR) and the limiter plan's L1–L8. It is
ratified by the user's merge of that PR, and until then it is a candidate (merged as `ccef706`). **Row 15**
was drafted in the device-audio build PR (branch `device-audio`, 2026-10-26),
on the user's rulings of 2026-10-21 on the device-audio design record (D1–D8)
and D5's amendment of 2026-10-23. It is ratified by the user's merge of that
PR, and until then it is a candidate (merged as `0132d07`).

| # | Change | Sections | Guarded by |
|---|---|---|---|
| 1 | **`snapshot.recall` reaches the engine** (the Prompt 13 re-plan's P1, its recall leg; the user's word of 2026-10-03). The row's sources cell said `directive.rs` "(not routed)", and that was the defect: a recall restored the control plane's `viewItem`, item states and overlays wholesale while the old View stayed on air. The control plane now sends the recall resolved — the recalled item only when the View changes (`null` for an empty View), the take's resolution of a cut, and the overlays wholesale — and the engine applies it through the take's own application: cut-class, the clip bus's source swapped, the outgoing item's pending end cancelled. It does **not** release the operator's slate. `recallSnapshot` never clears `fallbackActive`, and §10.3's release points stay as written. A recall is still not a take under B3 (`mediaStart` unchanged), and not a cut for autoFollow. The row gains two deferred edges: `audioLevel`, and `mediaEnd`. The `mediaEnd` edge is over-approximated, as its cell says. The snapshot's preview half stays control-plane-only | 13.4.1 (the `snapshot.recall` row; its old cells struck, §2c) | `prompt13_recall.rs` (6, real render loop); `automation.test.ts`: `snapshot.recall reaches the engine resolved…`, `a recall is not a cut for autoFollow…`; `recall.e2e.ts` (2, the real engine); `nbe-preflight` `automation`: `the_recalls_engine_edges_are_refused_and_a_recall_is_still_not_a_take`. Falsifications: `docs/prompt-map-07-13.md`, the recall fix's record |
| 2 | **A timed item ends at its own duration** (the user's word of 2026-10-04; the defect was recorded with PR #35). `schedule_done`, the engine's only source of `itemEvent end`, ran on the take payload's `durationFrames`, and that field is the transition's length. A cut carries none, so it never ended a timed item. A mix ended one at the mix's length. So autoFollow never advanced after a cut and ran away after a mix, and a recall inherited both. The take payload now carries the item's duration as its own field, `itemDurationFrames` (§5.9.1, new note), and the end is scheduled from it. **§13.4.1's take/cut `mediaEnd` cell, "a timed item's `end` is scheduled for its duration", is ratified text that was false in the tree for a cut and wrong in its length for a mix. It is now true as written, and it is not amended.** The `snapshot.recall` row's `mediaEnd` cell is amended (§2c): a recall of a timed item now carries the item's duration, so its edge is real | 5.9.1 (new note); 13.4.1 (the `snapshot.recall` row's `mediaEnd` cell) | `take_duration.rs` ~~(8)~~ (9: +1, an unknown key refused on every path); the wire audit trio: `take_payloads.json` (shared fixture; +2 invalid cases, unknown keys), `mirror.rs` (+2), `protocol.test.ts` (+1); `automation.test.ts` (+1: what the control plane sends); `take-duration.e2e.ts` ~~(2, the real engine)~~ (3, the real engine: +1, a 0-frame mix is a cut and both sides agree); `take-payload.test.ts` (4: the take invariant on each path, and the 0-frame mix). *(§2c: the counts moved with PR #37's fix-forward, before ratification.)* The defect-pinning takes in prompt03 and prompt13_recall are moved (§2c). Falsifications: `docs/prompt-map-07-13.md`, the take-duration fix's record |
| 3 | **A restarted engine still ends the timed item** (the user's word of 2026-10-06; the gap was recorded by PR #37's two-key pass). `on_resync` re-applied the View, the overlays and the slate's engage and release, but it never scheduled the on-air timed item's end, and the snapshot carried no duration. So an engine restart left a timed item on air for good, and autoFollow stopped mid-rundown. The resync snapshot now carries **`viewItemEnd`** (§5.9.4): the on-air item and its remaining frames. The control plane computes them, because the engine has no package and its tick names no `viewItem`: the item's `itemDurationFrames` less the wall-clock time since its take, rounded up and clamped to `[0, duration]`, present only while the item is timed and `PLAYING`. The engine schedules it through the take's own generation machinery, so a resync on a healthy engine leaves exactly one end, and zero ends the item on receipt. **§13.4.1 is unchanged:** `show.resync` is directive-only and has no row, and the end it restores is the take/cut row's own deferred `mediaEnd` edge, which an engine restart used to sever | 5.9.4 | `resync_end.rs` (7); the wire audit trio: `resync_view_item_end.json` (shared fixture, the clamped zero among the valid), `mirror.rs` (+2), `protocol.test.ts` (+1); `resync-snapshot.test.ts` (4: the control plane's computation); `resync-end.e2e.ts` (3: a real engine killed and restarted). Falsifications: `docs/prompt-map-07-13.md`, the resync-end fix's record |
| 4 | **A failed resync handshake tears down, loudly** (the user's word of 2026-10-08; the shape was demonstrated by PR #38's falsification F3). The control plane registered a render session, sent `show.resync`, and only then installed the socket's listeners. A throw while the snapshot was built skipped them: the session stayed registered but was never resynced, so rule 2 had the node hold and apply nothing, and the control plane never processed its frames or noticed it go. A send that failed was ignored (`sendDirect` reports it as `false`), with the same never-resynced result. Now the listeners install first, and register, build and send run inside one guard: any failure deregisters the session, closes the connection with 1011 and a reason, and is audited (`resync.handshakeFailed`) and logged. A connect either completes its resync or leaves no registration | 5.9.4 | `resync-handshake.test.ts` (3: a snapshot that cannot be built, a resync that cannot be sent, an operator's connection untouched). Falsifications: `docs/prompt-map-07-13.md`, the zombie-registration fix's record |
| 5 | **A resync reconciles the package by load identity** (the user's word of 2026-10-08; the gap was recorded by PR #38's record). The control plane put `packagePath` on every resync and the engine ignored it. A package loads only at `show.load` (`show.start` only starts the clock), so an engine restarted mid-show rejoined holding no package, for the rest of the show, and the manual recovery was a stop-load-start on air. Now the snapshot carries `packagePath` and `packageLoadStateVersion`, the control plane's load generation, which the forwarded `show.load` also carries. The engine compares the pair with the load it applied. Equal: nothing. Different, or none loaded: `show.load`'s own body runs before the rest of the resync. A load that fails is not fatal: the rest applies, nothing of any previous package stays renderable, and with an item on air the slate is up and that item is reported `missing`. A later resync at the same identity retries the load, once per resync; a failed load never requests one, so the retry cannot loop (the user's word of 2026-10-09, reversing the no-retry rule this row first carried). A snapshot naming no package is out of scope (the queued `show.unload` routing). §13.4.1 is unchanged: `show.resync` has no row, and `missing` arrives on the existing engine-event path | 5.9.4 | `package_reconcile.rs` (10, GPU); the wire audit trio: `resync_package.json` (shared fixture), `mirror.rs` (+2), `protocol.test.ts` (+1); `resync-snapshot.test.ts` (+1); `package-reconcile.e2e.ts` (4, the real engine restarted and reconnected). Latency: `package-reconcile.measure.ts`, about 1.27 s added on the dress package. Falsifications: `docs/prompt-map-07-13.md`, the package-reconcile record |
| 6 | **`show.stop` is one directive, and the engine quiesces its own outputs** (the user's ruling of 2026-10-14, (C); the defect was established by PR #42, merged as `067e709`). §5.9.5 had the control plane send `record.stop` and `stream.stop` at the stop command's version, and the dispatcher then forwarded `show.stop` at the same version: three directives at one version. The render node's stale-version gate, which no spec text named, applies at most the first directive at a version and drops the rest. A drop leaves a sequence gap, and the next directive turns it into a resync, which carries no output state. So with record and stream active, the record stopped, the stream stayed on air through the stop and through the resync, and the control plane reported both idle. Now the control plane sends `show.stop` alone, at the version the dispatcher assigned it, and §16.1 steps 1–2 are the stop: the render node quiesces its own outputs on it. The acknowledgement is `show.stop`'s own and is the quiesce outcome. The control plane waits for that exact version after the send and marks the outputs idle only on it. Without it, it logs the warning and **holds** the outputs at their prior state, because it cannot know them. The gate enters the spec as §5.9.6, the reconnect invariant it is. **§5.9.1 and §16.1 stand as written:** a directive still carries its command's version, and now no command emits more than one; §16.1's steps 1–2 were always the render node's to take | 5.9.5 (rewritten, old text struck), 5.9.6 (new) | `show-stop-version.e2e.ts` (6, the real engine behind a tap on the render channel: E1–E3 inverted, the stream off air and the take finalized with its marker sidecar; E4, the control, unchanged; a concurrent leg, a second operator's command inside the ack window; a held leg, a real finalize failure that withholds the ack); `render-channel.test.ts` (+5, 2 rewritten: the hold between send and ack, the hold on no ack, a later command's ack does not stand in, nor a resync's (a reconnect, and a same-connection request), `force`, no output); `dispatch.test.ts` (~~+1~~ +2, 1 rewritten: one directive, the wait at the dispatcher's version, the hold, and the dispatch pin: a command emits at most one directive, §5.9.6 rule 4); `automation.test.ts` (the row check's stop is acknowledged, as the engine does). Timing: `show-stop.measure.ts`. Falsifications: `docs/prompt-map-07-13.md`, the (C) fix's record |
| 7 | **A failed re-resync is never silent, and its class decides the session** (the user's ruling of 2026-10-14; queue position 4, adopted from PR #39's two-key pass). Rule 5 had no failure half. On `resyncRequest` the control plane sent the snapshot and ignored the result, and a throw became an unaudited error reply that the render node logs as an unparseable frame. The gate never advances `expected_seq` on a gap (§5.9.6), so every later directive was another gap: a frozen render node on a live connection, accepting commands and sending telemetry, with nothing on air changing and no signal. Now every failure is audited (`resync.requestFailed`, with its cause) and warned, and the class decides. **A snapshot that cannot be built is persistent:** the connection closes (1011, `show.resync request failed`) and holds no registration, and the render node's reconnect handshake (rule 1) retries against a clean slate, paced by its backoff. **A send that is refused is transient:** the session is kept, and the next directive's gap re-requests. What the render node sees that it did not: a 1011 close with that reason, where it got an `E_ENGINE` error response ~~or nothing~~. A refused send was silent on the wire and still is, because the session is kept; the audit and the warn are its surface *(§2c, the fresh pass on PR #45)*. Rule 1's failure half now states its order (release the registration, audit, warn, close), which the tree already followed and a guard now pins *(the fresh pass on PR #45; the user's decision of 2026-10-15)* | 5.9.4 (rule 5's failure half; rule 1's failure half gains its order) | `resync-handshake.test.ts` (~~+3~~ +5: a snapshot that cannot be built tears down and the reconnect resyncs; a refused send keeps the session and the next request unfreezes it; a re-resync that succeeds audits nothing; and the teardown's order on both the request path and the handshake path: registration released, audited and warned at the instant the close is initiated); `resync-request.e2e.ts` (3, the real engine behind a real sequence gap: snapshot, send, and a persistent failure paced by the engine's backoff). Falsifications: `docs/prompt-map-07-13.md`, queue position 4 |
| 8 | **The operator-signal lane** (the user's design ruling of 2026-10-15; R17 spine part A; queue position 5). The control plane held beliefs about its outputs that the render node's own report could contradict: a refused stream read `live` beside `none`, a held stop `live` beside `closed`, and a stop that did not take `idle` beside `live`. Nothing announced the contradiction. The control plane's warnings reached only a console, and `lastError` was one slot that only preflight wrote. Now one alerts list rides the shared status snapshot: `stateChange`, `system.status`, `GET /status` and the tick. It carries (b) command confirmation: an output command with no exact acknowledgement within §5.9.5's window. It carries (a) standing contradictions, compared only against a fresh report that postdates the anchor. It also carries the held stop, the engine not reporting, and R18's audit-sink fallback, which is the one alert with no audit row. Every other alert is audited on its edges. The row is additive: no belief, enum, automation input, engine or wire change | 10.1 (two fields), 10.1.1 (ownership), 10.1.2 (new), 10.4 (item 7, old text struck) | `alerts.test.ts` (21: every mapping row with its negative, every clearing rule, the (b)-to-(a) handoff, edge auditing, R18); `alerts-server.test.ts` (4: every shared surface alike, the held path, a sink that really fails, the additive snapshot); `operator-signals.e2e.ts` (the real engine). Falsifications: `docs/prompt-map-07-13.md`, queue position 5 |
| 9 | **`stateChange` values have per-field domains, and `held` joins the stream's** (the user's rulings of 2026-10-16: the automation transition, and the row's scope; R17 spine part B's spec row, before any implementing prompt; queue position 5). §13.2 typed `stateChange` as `{ field, itemRef?, from?, to? }` and checked the field but never a value, so a rule naming a value its field cannot take (a misspelling, `held`, or another field's word) loaded and could never fire, against §13.2's own rule that such a rule is not accepted. Now every field a `stateChange` names has an enumerated domain, each value sourced from the tree's writers, and a `from` or `to` outside it refuses the load, by name, in preflight and in the control plane alike, in the same words. No field borrows another's vocabulary: the record's on-air value is `recording`. `streamState` gains `held` (exception 1: no writer until spine B's implementing work, its owner), and the dead `reconnecting` is struck from the control plane's type. `recordState` gains no `held` (exception 2: its owner is work order 2). `previewItem`'s domain includes scene ids, because `scene.arm` writes one into an empty preview. A transition is reported with its actual values, once: live→held fires `{ from: "live", to: "held" }`, with no idle alias. `from` has existed since v0.4.7; this row adds no key | 13.2 (the `stateChange` row, a clause added; the field-domain table, its exceptions and the transition rule, new), 10.1.2 (the additive note narrowed, §2c) | the shared fixture, now 52 cases with a `reason` checked by both readings (`every_fixture_rule_gets_its_verdict_from_the_rust_reading`; `every fixture rule gets its verdict from the control plane's reading, the same as preflight's`); `nbe-core`'s `held_is_a_stream_value_and_not_a_record_value` and `every_field_takes_its_whole_domain_and_refuses_a_value_outside_it`; `nbe-preflight`'s `a_state_change_value_outside_its_field_domain_fails_preflight_by_name` (exit 2) and `a_state_change_value_inside_its_field_domain_passes_preflight` (exit 0, a scene id included); the control plane's `the domains are per field: …`, `every field takes its whole domain …` and `a previewItem rule naming a scene loads, and fires …` (the real load path, both readers); `telemetry.test.ts`'s token pin, `reconnecting` struck. The enum audit is compile-time (`automation.ts`). Falsifications: `docs/prompt-map-07-13.md`, queue position 5 |
| 10 | **Belief precedence: a command holds the belief until its acknowledgement or its window's end, then a fresh report, then the stale belief** (the user's rulings of 2026-10-16 and 2026-10-17; R17 spine part B's belief row, before any implementing prompt; queue position 5). §10.1.2 announced a contradiction between belief and report, but nothing said which one the belief follows. Its additive note left "correcting a belief from a fresher report" to a later row. Now two orders are split at dispatch. Authority: an explicit operator action outranks automation, enforced by the hold (§13.5). Belief: the latest accepted command, the operator's or automation's alike, until its acknowledgement; then a fresh report that postdates it; then the stale belief. A command unacknowledged within §5.9.5's window loses its claim when the window ends (the pick of (a)), and expiry is not an acknowledgement (the precision clause, verbatim). A late acknowledgement is inert to belief and cannot reclaim it, while still clearing (b)'s alert by row 8's ratified rule. No engine change, no wire change, no ratified row amended. Engine refusal acknowledgements are a named hardening candidate, after work order 2 | 10.1.3 (new), 10.1.2 (the additive note, annotated) | **No guard yet: normative ahead of its implementation.** Spine B's implementing prompt owns the guards, and its brief carries the clause and the late-acknowledgement rule verbatim. Records: `docs/prompt-map-07-13.md`, queue position 5 |
| 11 | **The belief follows the truth: `held` as §5.9.5's limbo, correction from a fresh report, the boundary for automation** (the user's rulings of 2026-10-17 on R17 spine B's brief, D1–D6; queue position 5). §10.1.3 ratified the order the belief follows (row 10) ahead of its implementation. This row builds it. An unacknowledged `show.stop` gives a `live` stream the belief `held` at its window's expiry, in place of its prior state. With no live claim, a fresh engine report that postdates the anchor corrects the stream belief by §10.1.4's mapping (`live`/`reconnecting` → `live`, `none`/`closed` → `idle`). The correction lands as a detection transaction: one version bump and one `belief.corrected` audit row, with no `stateChange` frame and no automation trigger. Automation reacts to command-path transitions only. `held` is an output-active state: `stream.stop` accepts it, `stream.start` refuses it by name, and every consumer is exhaustive. The held alert clears only by §10.1.2's amended clearing set for `outputs.held`: its own acknowledgement; a later stop's at or above; an accepted `show.load` or `show.unload`; a restart. A correction moves the belief and clears no alert | 5.9.5 (the "prior state" hold, struck and amended), 10.1.2 (`outputs.held`'s clearing rule, new), 10.1.4 (new), 13.2 (the transition rule, annotated: corrections fire no trigger), 13.4.1 (`show.stop`'s row, annotated: `held`), 16 (`stream.start` and `stream.stop`'s preconditions) | the implementing PR's guards (§6 of the brief) |
| 12 | **A plain clip plays past its first second: clip read-ahead, the miss policy, the clip's end from its metadata, and its residency** (the user's rulings of 2026-10-18 on R20; queue position 8). A plain clip, a video asset with no declared loop, drew only the 30 frames the engine decoded at load: past them `clip_source_index` refused the index and the layer was dropped, while the clip's audio, decoded whole, played on. §12.8 governed loops only, and nothing governed a clip past its preload. This row extends §12.8 to clips. A clip keeps a head (its first 30 frames, decoded at load, never overwritten) and a read-ahead window of K = 2 × GOP frames past it, primed at load and refilled by a decoder paced by occupancy, never by the wall clock. Which frame shows is still a pure function of the master clock (§12.1). A frame not yet resident is a `readAheadMiss`: the layer holds the last resident frame below it, the miss is counted on the §10.1 tick (`readAheadMissesTotal`), the render thread never blocks, and nothing is drawn black before the clip's end. The clip's end is its track's length from the container's metadata, not the count decoded. Its resident frames enter §12.11.1's demand. Audio is unchanged, and picture and sound now agree for the clip's full length | 12.8.1 (new), 10.1 (one field, the counters note), 10.1.1 (ownership row), 10.5 (rung 2's streaming sentence, struck and amended; clips on rung 2), 12.11.1 (clip demand) | `r20_clip.rs` (the falsification battery, red before the fix, and the fix's guards against ~~M1–M7~~ M1–M8: M8, the refill's cost against the frame deadline, was added at the gate), preflight's clip-demand test, `telemetry.test.ts` (forwarded and stubbed), the mirror's telemetry fixture |
| 13 | **Preflight reports the residency the engine holds: loops planned at RGBA8 until §12.3's ladder lands, and charged the frames the engine holds** (the user's order of 2026-10-19; the air-readiness queue's first item). §12.3's ladder is normative and unbuilt: the engine decodes to RGBA8 on every path, so every loop is held as RGBA8, whatever it declares. Preflight planned the declared format, and a loop declaring none took the NV12 rung. So its number sat under what the engine holds, and §12.5's verdict was decided on a cost the engine never pays. It was also blind to frames: a loop over its budget was charged nothing, as if streamed, while the engine holds its budget's frames, because this engine does not stream loops (§10.5's note). §19's "the proof a package is air-ready" was false for the default case. The spec's own example, a 60-frame 1080p loop declaring no `textureFormat`, measured on the engine: at `vramBudgetMib: 512` preflight reported 178 MiB where the engine holds 60 frames, 474.6 MiB. At §12.4's default budget it reported the same 178 MiB, VRAM-resident, where the engine holds 32 frames, 253.1 MiB, and plans the loop as streamed. Now preflight plans every loop at RGBA8 until the ladder lands, and §12.5's verdict and §12.11.1's charge follow that plan. A loop is charged the frames the engine holds: its length when it fits its budget, else ~~its budget's frames (`maxFramesByBudget`)~~ its budget's frames, `max(maxFramesByBudget, 1)`, never nothing (§2c, the second key's ruling 2 on PR #59). The report says so in words: `resources.residencyNote` names the assumption and its expiry. The ladder restores declared formats. Clips were already honest (row 12) and are unchanged. **A loop its budget cannot hold is refused, never warned** (R23, the user's ruling of 2026-10-19): the engine holds its budget's frames and draws the last of them for the rest of every period, so the refusal names the freeze and the remedies (raise the budget, shorten the loop, or wait for the ladder or loop streaming) | 12.3 (the v0.4 implementation note, struck and amended), 12.5 (an implementation note, R23), 12.11.1 (`loopDemandMiB`, struck and amended), 19.2.1 (`residencyNote`, new) | `v04.rs` (the spec's example at both budgets, a declared format, the §12.5 verdict, a loop over its budget, the note, the R23 refusal; three earlier assertions struck §2c, the ones that certified the old charge, and the auto test's "streaming is lawful" struck for R23); `loop_residency.rs` (the engine: what a loop holds, measured); `loop_cache`'s unit test (the held frames); `model.rs` (the field's spelling). Falsifications: `docs/prompt-map-07-13.md`, the residency honesty record |
| 14 | **The master limiter, as built** (the user's rulings of 2026-10-21: the device-audio record's D4 and the limiter plan's L1–L8; finding R26). §8.2 required a limiter, and the master stage was a clamp: `(out[idx] * g).clamp(-1.0, 1.0)`, which flat-topped every sample past full scale under a comment calling it a limiter, and whose test asserted only `peak <= 1.0`. Now the master bus has a lookahead, stereo-linked, true-peak limiter. Its ceiling is the show's `truePeakDbtp` (default −1.5 dBTP), in force from `show.load` and logged there. True peak is 4× oversampled per BS.1770-4. The lookahead is 5 ms, so the gain moves no faster than §8.7.1's minimum ramp (§8.7.1 governs the limiter's gain, ruled). The release time constant is 100 ms. Below the ceiling the limiter is transparent, the input delayed bit for bit. Its delay is reported (`AudioGraph::latency_frames`) and carried by program out, the record and the stream alike. It is 5 ms in recordings until the device-audio build compensates it, and D2's ±1 ms is measured after that compensation. The compressor and loudness-safe output stay unbuilt (U6, U7; peak metering folds into U7) | 8.2 (a note, new) | `crates/nbe-engine/tests/limiter.rs` (the bounded peak, the inter-sample stimulus, no hard clip, transparency, the attack ramp, the release constant, the stereo link, real-time safety, the latency, the ceiling from the show); `prompt06`'s master-stage test, rebuilt; `prompt06`'s three latency-aligned tests, re-based and re-falsified. Falsifications: `docs/prompt-map-07-13.md`, the limiter's build record |
| 15 | **Device audio, as built** (the user's rulings of 2026-10-21 on the device-audio design record, D1–D8, and D5's amendment of 2026-10-23; findings R27, U2, U3, U4). Program audio reaches the default output device on macOS through cpal 0.18.2; elsewhere, and wherever `NBE_AUDIO_SINK=null` (CI and every test harness), the engine runs the silent null sink. The audio thread renders on the master clock into a lock-free ring, and the device's callback only copies out (§8.9's thread discipline, as built). The device's rate is the engine's own act: a device not at 48 kHz is switched, and its prior rate is restored when the sink closes (on drop, or on SIGTERM or SIGINT with a device open; a crash or a `SIGKILL` cannot restore it, and the open's log line names the prior rate). A device without 48 kHz is refused. Each callback marks when its first frame is heard (cpal's playback instant plus the output stream's latency, which cpal omits), and the drift is that instant against the master time of the sample it carries: `audioDriftMs` is device-referenced while a device is open (R27). Past 0.5 ms of skew a block is re-spaced one sample short or long (a slip), and past 4 ms the cursor re-anchors; the skew is held within ±1 ms. The master limiter's lookahead (row 14) is rendered ahead, so program out, the record and the stream carry no 5 ms delay. A take plays every audible element of its scene, each on the bus its `audio.bus` declares, at its `audio.gainDb`, loops looping (§8.11, new; U2, U3). The tick gains `audioDevice` and `audioLimiterCeiling` (D5 and its amendment); the lane gains `audio.device` and `audio.underrun`, both `E_AUDIO` in status (U4). Stated, not built: §8.10's reopen with backoff (U5) | 8.9, 8.10, 8.11 (new), 10.1, 10.1.2 | `device_audio` (~~19~~ 20 *(§2c, #70's two-key pass: the 20th test, M-latency's pin, was added in `d974455` beside a count taken at `a5b19b1`)*, every CI run: the ring, the copy-out's zero allocations, the slip over a simulated 30 minutes at ±12.76 and ±100 ppm and its control, the slip residual, the rate guard's table, the sink choice and its fallback, the driver's underruns, drift, loss, ceiling and lookahead); `device_audio_hw` (the normative machine: the tone through a loopback at its master time, the rate restored, a forced stall, the slip residual through the loopback, the 30-minute skew); `prompt05`'s audio rules restated; `prompt06` +4; `nbe-decode`'s 44.1 kHz conversion; `alerts.test.ts` +5; the wire audit (`mirror.rs`). Falsifications: `docs/prompt-map-07-13.md`, the device-audio build record |

No schema change: `schemas/manifest.v0.4.json` is untouched by v0.4.8. Row 2
adds one field to a directive payload, `itemDurationFrames`. That is a wire
addition, carried with its audit trio; no frame kind is new. Row 3 adds one
field to the `show.resync` snapshot, `viewItemEnd`, with its own audit trio.
Row 5 specifies `packagePath`, which the snapshot already carried, and adds
`packageLoadStateVersion`, with their audit trio. Its amendment of 2026-10-09
(the retry rule and two fixes, PR #40's delta) changes no wire or audit shape:
the fields, their fixture and their audit trio stand as they were. Row 6
changes no wire or audit shape: no frame, field or payload is added or removed.
`show.stop`'s payload, the directive frame and `appliedStateVersion` are as
they were; the control plane sends fewer directives, and the audit records one
command as before. No fixture and no audit trio is touched. Row 7 adds an
audit event, `resync.requestFailed` (kind `command`, outcome `rejected`,
command `show.resync`, `detail.cause` `"snapshot"` or `"send"`), beside row
4's `resync.handshakeFailed`; the audit kinds are unchanged. It changes no
frame or field on the wire: the render node now meets a 1011 close with a
named reason where it met an `E_ENGINE` error response ~~or silence~~ (a refused
send was silent on the wire and still is; §2c, the fresh pass on PR #45). The wire
audit trio (the shared fixtures, `mirror.rs`, `protocol.test.ts`) carries
neither audit events nor close reasons, so it is untouched; the event's own
three places move with it: `audit.ts`'s documented events, this rule's text,
and the guards that pin its shape. Row 8 adds two control-plane fields,
`alerts` and `health`, to the status snapshot and the tick. The render node's
frames, the directives and the manifest schema are unchanged, so the wire
audit trio, which covers the render node's frames, is untouched. Its audit rows
reuse kind `command`; the audit kinds are unchanged. The
`snapshot.recall` directive is not a new frame: the command was already
forwarded and is in the command surface. It now carries resolved content, as
§5.9.1 requires, instead of the snapshot's name. Row 12 adds one engine
telemetry field, `readAheadMissesTotal`, additive and defaulted
(`watchdogTripsTotal`'s shape), with its audit trio: the mirror's telemetry
fixture samples it, and `protocol.ts` mirrors it. The directives and the
manifest schema are unchanged. Preflight's report gains no field:
`vramDemandMib` now counts clips (§12.11.1). Row 13 adds one preflight report
field, `resources.residencyNote` (§19.2.1): always serialized, and null when
the package declares no loop. The manifest schema, the wire and the engine's
telemetry are unchanged.

v0.4.7 — **drafted in Prompt 11's PR (2026-09-27); ratified by the user's
merge of that PR.** The user's word in Prompt 11's execution order: B1 "lands
with the full audit trio … and the user's merge is the ratification word". Until that merge, this
entry and the passages it names are a candidate. Prompt 11 §9 forbids the
executor ratifying inside a feature PR, and the executor does not; the merge is
the user's act.

| # | Change | Sections | Guarded by |
|---|---|---|---|
| 1 | **`audioLevel` rules fire on an engine-computed crossing** (Prompt 11's B1, decision (a): one evaluator, the `itemEvent` precedent). The rule's params are `{ bus, thresholdDbfs, direction? }`, and preflight refuses a rule whose params do not read. The engine compares each watched bus's measured peak with its threshold on every audio block — one block per house frame, so within AC-25 #1's one frame — and sends a new render-channel frame, `audioLevelCrossing`, which the control plane's evaluator matches to rules. Crossings queued while no control plane was connected are not replayed. Before this, `audioLevel` could not meet AC-25 #1 at all: bus levels reached the control plane once a second | 5.9.3 (new row), 13.2 (new note) | `prompt11_audio_level` (six tests on real metered levels, one entering through `show.load`), the mirror's `rust_and_typescript_agree_on_the_audio_level_crossing_fields` and `crossing_direction_tokens_are_stable`, the control-plane readability test `an audioLevelCrossing frame from the render node reaches the engine-event consumer intact`, and `nbe-preflight`'s `automation` suite |
| 2 | **Ladder rung 2's domain: loops not on air** (the user's word of 2026-09-27, resolving Prompt 11's §4a stop). §10.5's "loop caches evict to streaming" applies only to loops not feeding the View. Evicting the loop on air would freeze it, and §10.5 says the View MUST NOT be degraded. Off-air loops shed under rung 2 and are re-acquired on the next take or preroll; both are recorded. Rung 2 is reached only from rung 1. Recorded as rejected by the user: (a) build read-ahead decode first — its own prompt, and scope expansion here; (c) defer — it leaves AC-27 short. Prompt 11's draft row "buildable — a mechanism exists to degrade to" is struck with the tree's correction (§2c): no streaming decode exists to evict *to*, and the rung's domain was always non-on-air loops | 10.5 (new note) | `prompt11_ladder`: `the_on_air_loop_is_never_shed_and_the_view_keeps_its_cadence`, `the_on_air_loop_stays_resident_under_consecutive_misses`, `an_off_air_loop_sheds_under_rung_2_and_is_reacquired_on_take`, `the_ladder_climbs_in_order_rung_1_before_rung_2` |
| 3 | **The automation params contract** (Prompt 11 WU1). The schema types `trigger.params` and `conditions` as free objects, and §13.2 named each trigger without its parameters, so a rule whose params did not read could load and never fire. §13.2 gains the table preflight enforces, verbatim from `nbe_core::automation::validate_rule`, and preflight refuses a rule that does not read, by name. `rssKeyword` is refused outright: no RSS item is ever fetched (§13.4.1) | 13.2 (new table; the `rssKeyword` row), 13.4.1 (the `rssKeyword` reading and the `ticker.refreshRss` row, amended §2c-visible) | the shared 32-case fixture `crates/nbe-core/tests/fixtures/automation_rules.json`, read by `nbe-core`'s `every_fixture_rule_gets_its_verdict_from_the_rust_reading` and by the control plane's `every fixture rule gets its verdict from the control plane's reading, the same as preflight's` — a rule one side accepts and the other refuses fails both; `nbe-preflight`'s `every_trigger_kind_is_read_and_a_rule_that_cannot_fire_fails_by_name` |
| 4 | **Hold is a state: whichever accepted command engages it cancels pending actions** (Prompt 11 WU2). §13.5 and AC-25 #2 speak of `automation.hold`, but `snapshot.recall` restores `automationHold` wholesale (§16.11), so recalling a snapshot saved while held engages the hold with no `automation.hold`. The tree cancels pending actions on the state's rising edge, in the engaging command's own turn (`server.ts` `afterAccepted`, `!before.automationHold && state.automationHold`; fixed in `e985e40`, which first handled only `automation.hold`) | 13.5 (new paragraph) | `automation.test.ts`: `a snapshot.recall that restores a held snapshot cancels pending actions too (§13.5: hold is a state)` (`6b3ab85`), beside `a hold cancels every pending action before it dispatches (B5, AC-25 #2)` for the command's path |
| 5 | **§10.3 rewritten to the watchdog as built, plus its recovery half** (the user's decision (b), 2026-09-27, on Prompt 11 WU5's finding). The trip is the accumulation the tree implements: `ceil(late ÷ budget)` summed over consecutive late View frames, tripping above 2. Both directions are written, because both are pinned. §10.3's fault counter, which did not exist, is `watchdogTripsTotal` on the §10.1 tick, beside `watchdogClearsTotal`. The watchdog's slate, which never came down, clears after K = 30 consecutive on-time frames, with hysteresis. The watchdog releases only its own slate | 10.3 (rewritten, old text struck), 10.1 (two fields, the counters note), 10.1.1 (ownership row) | `prompt11_watchdog` (4, the real render loop): recovery after K, counts once per episode and on the tick, one on-time frame does not clear and a late frame restarts the run, and the operator's slate survives the recovery. prompt04's two §10.3 pins (`5538bdd`, hardened `1fa7fe6`). `telemetry.test.ts`: the counters reach the control plane's tick and are stubbed when stale. The mirror's telemetry fixture samples both fields |
| 6 | **Rule actions are exempt from the command limiter** (the user's decision of 2026-09-27, on Prompt 11 WU7's finding). The per-connection, per-family limiter (10 per burst, 5/s) bound a rule's actions below §13.3 #3's once per frame. Automation's bounds are its own: once per frame, the cycle refusal, and self-trigger suppression | 13.3 (new paragraph) | `automation.test.ts`: `a rule firing on every frame, past 5 actions a second, is not throttled by the operator limiter (§13.3)`. The test asserts its own discrimination: the limiter would have admitted at most 10 + 5·seconds < 30 |
| 7 | **Release parity: the operator's slate comes down wherever the control plane's clear of `fallbackActive` reaches the engine** (*reworded before ratification, §2c: it read* ~~"A take or cut releases the operator's slate; each slate source has one release path"~~*, then* ~~"… wherever the control plane clears `fallbackActive`"~~ *— the re-pass's T-1: false for `unloadPackage`*) (the user's word of 2026-09-27, PR #34's fix round). The engine kept the operator's slate after a take, while the control plane's `fallbackActive` cleared: a split brain. §13.4.1's take/cut row already said take clears the flag; the engine now makes it true. The engine's three release points for `Held` are take and cut, `show.load`, and a resync reporting `false` (the fix round, on the two-key pass of 2026-09-29); a resync is a replay of the control plane's state. `Watchdog` is released by the recovery alone. The gap is stated: the control plane's clear in `unloadPackage` does not reach the engine, because `show.unload` has no route. The old View stays on air until the next load or a false resync, and routing it is queued | 10.3 (the release-parity paragraph), 13.4.1 (the take/cut row's engine citation, §2c) | `prompt11_slate` (3, the real render loop): pixel, slate bit and tick asserted in one tuple after view.fallback then take; the engine's `view.cut` route; a take leaves the watchdog's slate up. `slate-release.e2e.ts` (2, the real engine binary under the real control plane): the engine's report and the control plane's state asserted together after a take and after a cut. WU8's `the_recovery_never_releases_an_operators_slate` still holds. The fix round adds `prompt11_slate` 3 → 7 (a resync reconciles both ways; a load releases; neither releases the watchdog's slate; a persisting render failure re-engages after every release) and the e2e 2 → 4 (unload then load; a reload) |
| 8 | **§13.4.1's two missing edges, and a static reader for the table** (PR #34's fix round, on the two-key pass of 2026-09-29). `scene.arm` writes `previewItem` when the preview is empty, and `show.stop` writes `streamState` and `recordState`. Both edges are now in the data, so preflight refuses the self-cycles it admitted (exit 0 at `63720c3`). The table's "no missing edge" claim has a mechanism: a static scan of **every registered command**. Its key set is read from the server's own dispatch table (`buildRegistry`, dispatch.ts), and its handler bodies are found anywhere under `src/`. It holds scanned == registry == data three ways and set-compares every handler's writes with the data. *Reworded before ratification (§2c, the re-pass's S-1): it read* ~~"a static scan of every handler set-compared with the data"~~ *— the scan had enumerated `commands/*.ts`, so a command registered anywhere else and missing from the data was invisible to both* | 13.4.1 (the scene and show.stop rows; "Checked against the tree", struck §2c) | `effects-static.test.ts` (2: the vacuity pin and the set-compare); `nbe-preflight`'s `the_two_key_passes_missing_edges_are_refused_and_every_field_still_admits_a_clean_rule`; the runtime row check, now taking both paths |
| 9 | **§13.4.1, the command → trigger effect table, is RATIFIED** (the user's word of 2026-09-29, riding PR #34's merge). It was drafted as a candidate in v0.4.6 (row 4). It is ratified as written at this commit: 55 commands in 19 row groups, with its conditional edges and its deferred cells. From here a row change is a spec change. No row's content changed in the flip | 13.4.1 (the header; the struck candidate note), and the struck "not ratified" lines of v0.4.6 | counted two ways (55/55, set-equal with the §16 parse and the effects data); `effects-static.test.ts` (scanned == registry == data); the runtime row check; the preflight missing-edges pins |

No schema change: `schemas/manifest.v0.4.json` types `trigger.params` as a free
object, and the params contract is spec text, not a schema edit.

**Row 1, amended by WU7 (`fb1ef14`):** the frame gains `ts` (§5.9.3's row,
§2c-visible), read once per block in `AudioDriver::detect_crossings`. It is
guarded by `a_rising_crossing_is_reported_on_the_block_it_happens_in`, which
asserts `ts` lies inside the block's cycle, and by the mirror's field test,
which names `ts` (still 18 tests: the key joins an existing test). The
readability test's frame carries it too. It is B1's acceptance evidence:
crossing → queued p99 0.761 ms, with 600/600 within one frame, through the
release binary (`docs/09-measurements.md`, WU7).

**Row 1's guards, run at `6322f90`** (the landing `6158435`, plus `6322f90`, which makes
the readability test fail on its assertion rather than a timeout):
`prompt11_audio_level` ok. 6 passed; 0 failed · `mirror` ok. 18 passed; 0 failed ·
`nbe-preflight` `automation` ok. 2 passed; 0 failed · `nbe-core` `automation`
ok. 4 passed · the control-plane readability test # pass 1; # fail 0.

**Row 1, falsified at its landing tree**, each restored with `git checkout`:

| Mutation | Guard that failed | Signature |
|---|---|---|
| the engine stops emitting (push removed) | 4 of `prompt11_audio_level`'s 6 | `exactly one crossing, on the block it happened: []` |
| a wire field renamed (`levelDbfs` → `peakDbfs`) | `rust_and_typescript_agree_on_the_audio_level_crossing_fields` | `left: {…"peakDbfs"…} right: {…"levelDbfs"…}` — the fixture's key diff |
| the TypeScript schema dropped | the field and the kinds agreement tests | `TypeScript has an AudioLevelCrossingFrameSchema`; `` TypeScript has no `audioLevelCrossing` engine frame `` |
| preflight's check removed | `a_malformed_audio_level_rule_fails_preflight_by_name` | `{ "thresholdDbfs": -12 } must fail preflight, not warn; errors []` |
| bus-name validation removed | the same | `{ "bus": "program", "thresholdDbfs": -12 } must fail preflight, not warn; errors []` |
| stale crossings replayed | `crossings_queued_during_an_outage_are_not_replayed` | `left: 0` (nothing discarded) |
| the server's hand-off removed | the readability test | `exactly the well-formed render-session frame is consumed` — `0 !== 1` |

*The work order read "the engine stops emitting → the mirror agreement test fails
with the fixture diff". The tree splits that in two, and both halves are
guarded. Stopping emission is caught by the emission tests, because the mirror
checks the wire's shape, not whether the engine sends. A drift in the wire's
shape is what the mirror catches, with the key diff above.*

**Row 3's guards, run at `fb7619f`.** The table was written from
`validate_rule` as it landed in WU1 (`2d6a9a4`); neither it nor the fixture
has changed since. `automation_rules` ok. 1 passed; 0 failed · `nbe-preflight`
`automation` ok. 3 passed; 0 failed ·
`every fixture rule gets its verdict from the control plane's reading, the same as preflight's`
# pass 1; # fail 0. Its falsification is WU1's (`docs/prompt-map-07-13.md`,
WU1's table): preflight's rule check removed, and the rss rule `must fail
preflight` (left 0, right 2).

**Row 4's guard, run at `35b829c`:** both hold tests, # pass 2; # fail 0.
**Falsified at `6b3ab85`** by restoring the pre-`e985e40` shape, a cancel only
on `automation.hold` (`command === "automation.hold" && …`). The recall test
failed with `only the recall dispatched`: actual `['automation:recaller',
'automation:b', 'automation:c']`, expected `['automation:recaller']`. The two
actions pending behind the recall ran while held. The `automation.hold` test
still passed, so the two tests split the paths. Restored with `git checkout`.

**Row 5's guards, run at `4c6e176` (the landing), quiescent, load 2.37 → 2.39:**
`prompt11_watchdog` ok. 4 passed; 0 failed · `prompt04` ok. 17 passed; 0 failed
(the §10.3 pins among them) · `mirror` ok. 18 passed; 0 failed ·
`telemetry.test.ts` # pass 5; # fail 0.

**Row 5, falsified at `4c6e176`.** Each mutation was restored from a saved copy
of `watchdog.rs`, with the tree clean after each:

| Mutation | Guards that failed | Signature |
|---|---|---|
| (i) the recovery's `release_fallback(Watchdog)` removed | all 4 of `prompt11_watchdog` | `K = 30 consecutive on-time frames take the watchdog's slate down`; `the watchdog let go of its slate`; `K unbroken on-time frames clear it`; `assertion failed: !fields.fallback_active` |
| (ii) both counters' increments dropped | 3 of 4 | `one trip per episode, not per frame` (left `(0, 0)`, right `(1, 0)`); the other two read left `(0, 0)`, right `(1, 1)` |
| (iii) K = 1 | `one_on_time_frame_does_not_clear_and_a_late_frame_restarts_the_run` | `one on-time frame must NOT clear a tripped slate (K = 1)` |
| (iv) the recovery clears EVERY source (`fallback_sources.store(0)`) | `the_recovery_never_releases_an_operators_slate` | `the operator's slate is still on air: the recovery releases only its own` |

**Row 6's guard, run at `0e3b69b` (the landing):** the automation suite #
pass 29; # fail 0. **Falsified at `0e3b69b`** by re-applying the limiter to rule
actions (`dispatch(deps, …)` for every command), restored from a saved copy.
The test failed with `no action refused — in particular none E_RATE_LIMITED`:
actual `['E_RATE_LIMITED'` × 20`]`, expected `[]`. The burst of 10 was
admitted, and the other 20 were refused. The test's own guard found a
test-seam defect first: `nextFrame()`'s `+= 1000/30` floored step ten into step
nine's frame, so 29 of 30 dispatched. It was fixed on its own in `3270bc1`
(WU2's seam; 28/28 at that commit).

**Row 7's guards, run at `5942305` (the landing).** The load was 3.94 → 3.31,
over the ceiling, so these are counts, not timing; the quiescent run is in PR
#34's gate. `prompt11_slate` ok. 3 passed; 0 failed · `slate-release.e2e.ts` #
pass 2; # fail 0 · `prompt11_watchdog` ok. 4 passed; 0 failed
(`the_recovery_never_releases_an_operators_slate` among them).

**Row 7, falsified at `5942305`.** Each mutation was restored from a saved copy
of `directive.rs`, with the tree clean after each:

| Mutation | Guards that failed | Signature |
|---|---|---|
| (i) the release reverted, which is the pre-fix tree | both `prompt11_slate` split-brain tests, and both e2e tests (release engine rebuilt) | Rust: `after the take: (View centre pixel, slate on air, tick fallbackActive)` — left `([12, 200, 90, 255], true, true)`, right `([0, 0, 255, 255], false, false)`, and the same for the cut. e2e: `after the take, the engine and the control plane agree: no slate` — actual `{ controlPlane: false, engineConnected: true, engineReport: true }`, the split brain on the wire, and the same after the cut |
| (ii) the release only when the directive is named `view.take` | `a_cut_releases_the_operators_slate_too` only | `after the cut: …` left `([12, 200, 90, 255], true, true)`. The e2e cut still passes, because the control plane forwards its cut as `view.take`: the engine's `view.cut` route is guarded by the Rust test alone |
| (iii) the take also releases the watchdog's slate | `a_take_does_not_release_the_watchdogs_slate` | `a take must not release the watchdog's slate` |
| (iv) — WU8's pin, unchanged | `the_recovery_never_releases_an_operators_slate` passes at `5942305` | orthogonal release paths, each pinned |

**Row 8's guards, run at `6557ae6` (the landing):** `effects-static.test.ts`
# pass 2; # fail 0 · the runtime row check ok · `nbe-preflight` `automation`
ok. 5 passed; 0 failed. **Falsified at `6557ae6`**, each mutation restored from
a saved copy:

| Mutation | Guard that failed | Signature |
|---|---|---|
| (a) an edge deleted from the data (`scene.arm`'s `previewItem`) | the static set-compare | `scene.arm: writes previewItem but its row does not name it — a missing edge` |
| (b) an undeclared write added to a handler (`element.toggle` writing `recordState`) | the static set-compare | `element.toggle: writes recordState but its row does not name it — a missing edge` |
| (c) the `scene.arm` edge removed, preflight re-run | the preflight pin | `{ … "scene.arm" … } must fail preflight; errors []`, left `0`: the pass's own signature, exit 0 |

**Row 8's registry read (S-1, `6bd5a11`)**, falsified the same way:

| Mutation | Guard that failed | Signature |
|---|---|---|
| the re-pass's own demonstration: `marker.flag`, writing `recordState`, wired into `buildRegistry` from outside `commands/` (it passed 2/2 at `99586ee`, the defect's signature) | the three-way vacuity test | `scanned handlers, the dispatch registry and the effects data disagree` — `marker.flag: missing from the effects data` |
| the same, with an empty effects row for `marker.flag` | both tests | `marker.flag: writes recordState but its row does not name it — a missing edge` (its body is scanned outside `commands/`), and the registry pin reads `56` |
| a key deleted from the data (`marker.add`) | the three-way vacuity test | `marker.add: missing from the effects data` |

**Row 7, the fix round's release parity, run at `a8678d8`/`990a22a`:**
`prompt11_slate` ok. 7 passed; 0 failed · `slate-release.e2e.ts` # pass 4; #
fail 0. **Falsified**, each mutation restored from a saved copy of
`directive.rs` or `render.rs`, with the release engine rebuilt for the e2e and
again after the restore:

| Mutation | Guards that failed | Signature |
|---|---|---|
| (i) `on_show_load`'s release reverted | `a_show_load_releases_the_operators_slate`, the render-failure test's load step, and e2e 3 and 4 | Rust `the new show does not air under the old show's slate` (left `[12, 200, 90, 255]`). e2e: `after unload then load, …` and `after a reload, the engine and the control plane agree: no slate`, each with actual `{ controlPlane: false, engineConnected: true, engineReport: true }`. The first run failed e2e 4 only by cascade (test 3 left the show stopped); `990a22a` made each test start a running show, and the re-run shows test 4's own split brain |
| (ii) the resync's `false` branch removed | `a_resync_reconciles_the_operators_slate_both_ways`, and the render-failure test's resync step | `a resync reporting false: …` left `([12, 200, 90, 255], true, true)` |
| (ii-b) the resync's `true` branch removed | `a_resync_reconciles_the_operators_slate_both_ways` | `a resync reporting true: …` left `([0, 0, 255, 255], false, false)` |
| (iii) the load and the false resync also release the watchdog's slate | `a_load_or_a_false_resync_does_not_release_the_watchdogs_slate` | `neither a load nor a false resync releases the watchdog's slate` |
| (iv) a render failure engages only on its episode's first failed frame | `a_persisting_render_failure_re_engages_after_any_release` | `the View still fails after a take: the next failed frame re-engages the slate` |

v0.4.6 — **RATIFIED 2026-09-25.** Prompt 11's decisions, and the Prompt 10 wire
candidates they settle. The user spoke Prompt 11's six decisions on 2026-09-25
(`agents/prompts/11-watchdog.md` §1 and §3). As in v0.4.5 there was no drafting
phase: the words predate the text, so each ratified row is ratified on landing,
lands with its mechanism, and had its guard run at its landing commit. ~~One row
is not ratified: row 4 is drafted as an UNRATIFIED candidate, because its
mechanism is Prompt 11's to build.~~ *(§2c: row 4, §13.4.1, was ratified by the
user's word of 2026-09-29, riding PR #34's merge; struck in the §13.4.1 flip (PR #34, 2026-09-29; SPEC v0.4.7 row 9).)*

| # | Change | Sections | Guarded by |
|---|---|---|---|
| 1 | **`stream.start`'s refusal order is law.** Configuration (`tapPath`) first, then the zero-copy chain (`E_NO_ZEROCOPY`), then the encoder (`E_NO_HARDWARE_ENCODER`). The order was pinned by a test since PR #30's repair round and stated nowhere in §16.14, whose precondition cell lists the encoder first and orders nothing. Its grounds are the honest ones: a configuration refusal is machine-independent, and this is the only order the CI runner (a chain, no encoder) can observe. Drafted UNRATIFIED in `docs/v0.5-outline.md` §7 | 16.14 | `stream_start_refusal_order_is_config_then_chain_then_encoder` |
| 2 | **`streamTransportState` on the wire** (B2). The engine publishes its stream transport's `PublisherState` on the §10.1 tick as exactly `"live"` / `"reconnecting"` / `"closed"`, always emitted and stubbed `"none"` before any stream has started (the `recordTapPath` precedent), `"closed"` after a stream stops. It is split from the commanded `streamState` by §9.5's survival shape: `streamState` stays `live` through a redial, and this field says what the socket is doing. Before it, a redial was visible to no telemetry consumer and no soak. Drafted UNRATIFIED in `docs/v0.5-outline.md` §7 | 10.1 (field block, new note), 10.1.1 (ownership) | `transport_tokens_are_stable`, `the_transport_field_is_always_on_the_wire_and_stubs_before_any_stream_starts`, `an engineTelemetry tick carrying streamTransportState parses and the field is readable`, and `transport_death_leaves_the_loop_untouched` (the redial, on the wire) |
| 3 | **`streamBufferMs` is `-1` with no session** — the NO-SESSION sentinel, on the engine AND the control plane (which also emits it with no fresh engine report). `streamState` on the same tick carries idle vs live, but it is commanded, not measured; the sentinel exists so that "no measurement exists" is diagnosable from "the buffer is empty". PR #30 shipped it inside its feature PR, the repair round reverted it (`f8ff895`) as a ratified field's meaning changed without the user's word, and it was drafted UNRATIFIED in `docs/v0.5-outline.md` §7. The code flip reverts the revert; the three engine tests and two control-plane tests that pinned `0.0` are rewritten to pin the `-1.0` / `0.0` distinction, the retired pins kept visible (§2c). §10.1 had never stated a no-session value — the repair round's "§10.1 law: 0" was code-comment inference — so this row writes the sentence rather than amending one | 10.1 (new note) | `prestart_tick_carries_stream_buffer_ms_stub_not_absence`, `refused_start_leaves_a_lawful_stub_tick`, `live_tick_wires_the_session_counter_and_stop_returns_to_stub`, `idle reports -1 and drained-live reports 0: the field alone distinguishes them` |
| 4 | **The command → trigger effect table — drafted ~~UNRATIFIED~~** *(ratified 2026-09-29: v0.4.7 row 9, struck in the flip, §2c)* (B4). §13.4 wants *transitive* cycle rejection at preflight and no section said which commands can cause which §13.2 triggers. §13.4.1 derives it from the tree by enumerating all 55 §16 commands; every row cites the §16 cell, handler and engine route it was read from. ~~**A candidate, not law:** its mechanism is Prompt 11's WU5, and the user ratifies it separately, never inside that feature PR.~~ *(§2c: WU5 built its mechanism, and the user ratified it on 2026-09-29, riding PR #34's merge; struck in the §13.4.1 flip, v0.4.7 row 9.)* It records two things for WU3/WU5 rather than deciding them: `item.stop` has no engine effect (a stopped timed item keeps its scheduled `end`; the `mediaEnd` reading keyed on `markDone` is what drops it), and a *deferred* edge — a take of a timed item causing `mediaEnd` one duration later — is an edge whose static verdict is WU5's | 13.4.1 (new, ~~UNRATIFIED~~ ratified 2026-09-29) | ~~— (no guard until WU5 ships the check it serves; a candidate is guarded when its mechanism lands)~~ guarded since PR #34 (v0.4.7 rows 8 and 9) |

**Row 2's two control-plane choices, and the rule each followed.** The schema
takes the field `.optional()` — the `recordTapPath` landing's *final* shape
(ZERO-COPY Phase 3b), where optional is tolerance of an engine build that
predates the field and never the contract; the engine always emits it.
`buildTick` forwards it **always, stubbed `"none"`**, and that is decided
*against* the F1-era precedent: PR #24's F1 fix forwarded the tap fields only
when present, on the reasoning that absence meant "no take yet", which is the
reasoning §10.1.1 forbids. The rule followed is §10.1.1's completeness. A stale
engine report stubs to `"none"`, not `"closed"`: with no fresh report the
control plane does not know what the socket is doing, and `engineConnected:
false` already says why.

No schema change: `schemas/manifest.v0.4.json` is untouched by v0.4.6.

**Ratification, 2026-09-25.** Each ratified row's guard ran at that row's
landing commit, immediately before its marker in `docs/v0.5-outline.md` §7 was
flipped:

| Row | Section | Guard | Landing commit | Result |
|---|---|---|---|---|
| 1 | 16.14 | `stream_start_refusal_order_is_config_then_chain_then_encoder` (all three legs ran; the encoder-only leg needs a real chain and did not skip) | `724e35f` | ok. 1 passed; 0 failed |
| 2 | 10.1 | `transport_tokens_are_stable` | `f15b617` | ok. 1 passed; 0 failed |
| 2 | 10.1.1 | `the_transport_field_is_always_on_the_wire_and_stubs_before_any_stream_starts` | `f15b617` | ok. 1 passed; 0 failed |
| 2 | 10.1 | `live_tick_carries_the_transport_state_and_stop_reads_closed` (hardware-gated; ran, no SKIP) | `f15b617` | ok. 1 passed; 0 failed |
| 2 | 10.1, 9.5 | `transport_death_leaves_the_loop_untouched` (the redial on the wire; ran, no SKIP) | `f15b617` | ok. 1 passed; 0 failed |
| 2 | 10.1 | `rust_and_typescript_agree_on_the_engine_telemetry_fields` (fixture samples `"reconnecting"`) | `f15b617` | ok. 1 passed; 0 failed |
| 2 | 10.1 | `an engineTelemetry tick carrying streamTransportState parses and the field is readable` | `f15b617` | ok 1; # pass 1; # fail 0 |
| 3 | 10.1 | `prestart_tick_carries_stream_buffer_ms_stub_not_absence`, `refused_start_leaves_a_lawful_stub_tick`, `live_tick_wires_the_session_counter_and_stop_returns_to_stub` (the live one hardware-gated; ran, no SKIP) | `00d8b46` | ok. 5 passed; 0 failed (whole suite) |
| 3 | 10.1 | `ticks carry streamState and streamBufferMs in every phase, stubbed lawfully`, `idle reports -1 and drained-live reports 0: the field alone distinguishes them` | `00d8b46` | # tests 4; # pass 4; # fail 0 (whole file) |

Row 2's guards were falsified at the same commit, each mutation restored before
the next:

| Mutation | Guard that failed | Signature |
|---|---|---|
| suppress the field (`skip_serializing`) | the completeness assertion | `§10.1.1: every engine tick must carry streamTransportState; keys were [...]` |
| respell a token (`"reconnecting"` → `"redialing"`) | `transport_tokens_are_stable` | `left: "redialing"` / `right: "reconnecting"` |
| suppress the forwarding (`streamTransportState: TAP_NONE`) | the readability test | `a redial must be readable by an operator, not merely accepted` — `+ 'none'` / `- 'reconnecting'` |

Renaming the Rust *identifier* (`Reconnecting` → `Redialing`) cannot change the
wire: the tokens come from an explicit map, so the rename is 5 × `error[E0599]`
and nothing compiles. The token test guards the spelling, which is the only
thing a variant rename could have changed under a `Debug`-rendered token.

Row 3's flip was falsified the same way at `00d8b46`, once per side:

| Mutation | Guard that failed | Signature |
|---|---|---|
| engine no-session value back to `0.0` | all three rewritten engine tests | `pre-start streamBufferMs is -1.0: no session, so no measurement exists` (`left: 0.0` / `right: -1.0`); `a refused start opened no session: -1.0 on the wire, …`; `stopped tick returns to the -1.0 sentinel with the key still present …` — `2 passed; 3 failed` |
| control-plane stub back to `?? 0` | `ticks carry streamState and streamBufferMs in every phase, stubbed lawfully` | `no engine report: no measurement exists` — `0 !== -1` |

Rows 1–3 are ratified as their own change, not inside a feature PR (§4's
counter-precedent). ~~**Row 4 is not ratified**: §13.4.1 carries its UNRATIFIED
mark until the user ratifies it, after Prompt 11's WU5 gives it a guard.~~
*(§2c: WU5 gave it its guards, and the user ratified it on 2026-09-29, riding
PR #34's merge; struck in the §13.4.1 flip (PR #34, 2026-09-29; SPEC v0.4.7 row 9).)* B1 (the
engine level-crossing event) is also a candidate, but its mechanism is Prompt
11's to build and it ships there, so it has no row here; C1, B3 and B5 are
decisions for Prompt 11's executor, recorded in `docs/prompt-map-07-13.md`, and
change no spec text.

v0.4.5 — **RATIFIED 2026-09-21.** The streaming unblock. Four blockers stood
between Prompt 10's executor and the work; the user has spoken all four and this
revision lands them. Unlike every previous entry there was no drafting phase:
the decisions are the user's, made before the revision was written, so the text
is ratified on landing rather than after review.

| # | Change | Sections | Closes |
|---|---|---|---|
| 1 | **RTMP is the v1 streaming transport.** §9.1's "RTMP or SRT" left the transport undecided, and an undecided transport is not buildable. SRT is **deferred, not withdrawn**, pending a policy decision about the workspace's single `unsafe_code` exemption — most SRT stacks are libsrt bindings, and admitting an FFI transport is the user's word. WHIP stays deferred by §9.1 item 5 | 9.1 | **C1** |
| 2 | **The stream endpoint is declared in the manifest.** `show.outputs.stream.url` is the publish target, declarative the way `outputs.record.directory` is. Before this revision there was no field at all, so a stream could not be started from a package and no sentence said so | 9.4 (new), schema | **B1** |
| 3 | **A refused transport fails schema validation** — before load, before preflight's semantic checks, before any command. The `protocol` enum narrows to what is buildable and widens again as transports land | 9.4 (new), schema | **B3** |
| 4 | **`E_NO_ZEROCOPY` joins the error registry** and `stream.start`'s failure modes. A machine with no zero-copy chain has no lawful streaming path, because v0.4.4's rescope gives the readback allowance to recording and to no other output | 10.4, 16.14 | **B4** |
| 5 | **`outputs.{record,stream}.tapPath`** — the override's field, `{ "auto", "cpuReadback" }`, default `auto`. The field is law; the WIRING is not, and stays owed to Prompt 10 | schema | **B2**, partly |

**What row 5 does and does not do.** `select_with_override` has been built,
tested and wired to nothing since ZERO-COPY Phase 2, and the ledger sentence in
`docs/09-measurements.md` said it "lands wherever a config surface next
appears". The Prompt 10 upgrade found it could not land there: both `outputs.*`
objects are `additionalProperties: false`, nothing in §9 or §16 mentioned an
override, and the standards make `schemas/*.json` a spec revision rather than
prompt work. **This revision gives the wiring a lawful home and does not do the
wiring.** The field exists; reading it is Prompt 10's.

The enum has no `zeroCopy` value, deliberately: an override may *restrict* but
never *conjure* a capability the probe denied, which is what
`select_with_override` already enforces and what this shape makes
unrepresentable rather than merely refused.

**Schema impact, and it is a narrowing.** `schemas/manifest.v0.4.json`
previously accepted `protocol: ["rtmp", "srt", "whip"]` and now accepts
`["rtmp"]`; `outputs.stream` gains `url` and `tapPath`; `outputs.record` gains
`tapPath`. `additionalProperties: false` holds throughout — every new field is
named. **A v0.3 manifest declaring `srt` or `whip` was valid under v0.4 and is
not under v0.4.5**, which is a second exception to the §0 preamble's
compatibility sentence — and **that sentence now carries the exception at its
own site** (amended 2026-09-22 after PR #29's two-key pass found it standing
unqualified there, which is where a reader meets it). Nothing in the tree has ever spoken SRT or WHIP, and no fixture declares
a stream protocol, so the narrowing breaks nothing that worked.

`schemas/manifest.v0.2.json` and `manifest.v0.3.json` are **untouched**. They
are historical artifacts: nothing in the tree loads them — `validate_manifest`
embeds the v0.4 schema and validates every accepted `manifestVersion` against
it — so editing published historical schemas would change the record of what
v0.2 and v0.3 meant while changing no behaviour at all.

**Ratification, 2026-09-21.** The refusal is behaviour, not text, and its guards
ran at the landing commit:

| Claim | Guard | Result |
|---|---|---|
| A refused transport fails validation, naming the protocol AND the reason | `a_refused_transport_fails_validation_and_says_why` | ok. 1 passed; 0 failed |
| The v1 transport with its endpoint and tap-path preference validates | `an_rtmp_manifest_with_an_endpoint_validates` | ok. 1 passed; 0 failed |
| An unlisted transport is the schema's own refusal | `the_schema_enum_refuses_an_unknown_transport_on_its_own` | ok. 1 passed; 0 failed |

Ratified as its own change, not inside the feature PR it unblocks (§4's
counter-precedent).

v0.4.4 — **RATIFIED 2026-09-21.** Two drafted candidates become law, and
neither is a sentence written ahead of its mechanism.

| # | Change | Sections | Guarded by |
|---|---|---|---|
| 1 | **§0.1 assumption 24's rescope.** The v0.4.2 allowance — recording may read back, with four measured trip-wires — narrows to its final form: **the recording output MAY use CPU readback only where the zero-copy probe reports the chain unavailable, and the engine MUST report which path is live.** The trip-wires are superseded by the probe: what they predicted, it measures | 0.1 item 24 | `a_failed_probe_selects_cpu_readback_and_the_fallback_reaches_telemetry`, `a_machine_with_no_chain_records_by_readback_and_says_so`, `a_zero_copy_take_reports_the_table_and_never_reads_back` |
| 2 | **`recordTapPath` / `recordTapReason` as §10.1 fields**, always emitted and stubbed `"none"` before any take has selected a path. Ratified *with* row 1 rather than after it: row 1 requires the engine to report which path is live, and ratifying that while its reporting mechanism stayed a draft would make law of a sentence with no observable | 10.1 (new note), 10.1.1 (ownership) | `the_tap_fields_are_always_on_the_wire_and_stub_before_any_take_selects`, and the control-plane readability test |

`schemas/manifest.v0.4.json` is unchanged by v0.4.4. No command surface is
extended. No behaviour changes: both rows describe what `main` already does.

**Ratification, 2026-09-21.** Each guard was run at the ratifying commit
(`84dc9c8`), immediately before its marker was flipped, because a ratification
is worth exactly as much as the test that would catch its violation:

| Section | Guard | Result at ratification |
|---|---|---|
| 0.1 item 24 | `a_failed_probe_selects_cpu_readback_and_the_fallback_reaches_telemetry` | ok. 1 passed; 0 failed |
| 0.1 item 24 | `a_machine_with_no_chain_records_by_readback_and_says_so` | ok. 1 passed; 0 failed |
| 0.1 item 24 | `a_zero_copy_take_reports_the_table_and_never_reads_back` | ok. 1 passed; 0 failed |
| 10.1 | `the_tap_fields_are_always_on_the_wire_and_stub_before_any_take_selects` | ok. 1 passed; 0 failed |
| 10.1 | `an engineTelemetry tick carrying recordTapPath parses and the field is readable` | ok 1; # pass 1; # fail 0 |

**The novelty, stated once.** Every prior ratification certified a mechanism
that was *guarded*. This one certifies a mechanism that is **running**: at
`record.start` the probe builds the take's surface pool or fails, the published
table chooses, a fallback names itself `ProbeUnavailable`, the report is always
on the wire, the dress rehearsal asserts the take names its path, and
`scripts/soak.sh` records the values every soak. It was measured twice on the
reference machine — 15.866 ms → 1.376 ms for render plus tap at 1080p30, and
independently reproduced by the two-key pass over PR #26 at 16.239 → 1.299,
means within ~2.5% and p95s within 1.3% (`docs/09-measurements.md`, "Reproduced
independently, by the two-key pass" — both runs tabled side by side with their
loads). That pass found the tree stricter than the record at every point of
disagreement: four corrections, all to the record, none to the code.

*Amended 2026-09-21, before merge: the sentence first cited the reproduction's
numbers with no durable record behind them — they existed only in the pass
report. A ratification changelog may cite only what a reader can chase, so the
run is tabled in the records doc and this sentence points at it. §2c: nothing
normative changed; the citation gained a home.*

**One item stays open by decision.** `select_with_override` — the escape hatch
for the day the probe reports a capability the hardware has and the output does
not deserve — exists, is tested, and honours the rule that an override may
*restrict* but never *conjure*. It is wired to no config surface, so today the
published table is the only voice and an operator has no lawful way to restrict
it. That is a gap in the escape hatch, not in the rule, and it is not fixed
here: inventing a config surface is not a ratification. **It lands wherever a
config surface next appears** — Prompt 10's streaming work is the likely place,
earlier is fine — and this sentence is where that decision is owed.

Ratified as its own change, not inside a feature PR (§4's counter-precedent).

v0.4.3 — **RATIFIED 2026-09-19.** v0.5 phase 0: normative catch-up. Every
row below is a behaviour that is implemented, tested and falsified on `main`
today and that no sentence made law. Nothing here adds behaviour; each sentence
was written from the code and its guarding test, not from an intent. An
implemented behaviour with no normative statement is one the next agent may
"fix", which is the whole reason this phase runs early.

| # | Change | Sections | Guarded by |
|---|---|---|---|
| 1 | **The fallback slate composites above the overlay level.** A fallback cut covers ticker, bug, banner and clock; the rule binds the View bus only; recovery restores the pre-fallback set because the fallback path substitutes what is drawn, never what is on air | 7.14 | `fallback_covers_overlays` |
| 2 | **A take never disturbs an overlay**, and never re-keys an animation in flight. §7.10 said overlays persist across scene transitions; the weaker reading permits a visible artefact the engine does not produce | 7.10 | `overlay_persists_across_take`, `animation_immune_to_take` |
| 3 | **Repeating an overlay command is an idempotent success, not a refusal** — `data.noop: true`, exactly one `stateVersion` bump, and no directive forwarded. `overlay.hide`'s precondition column is corrected from "overlay visible" to "overlay exists" to match | 16.6 | three tests in `overlay.test.ts` |

**One row of the v0.5 outline's §2 is NOT here, and that is the finding.** The
outline listed "empty `visibleOverlays` clears the on-air set wholesale" among
the behaviours awaiting law. It is already law: §5.9.4 has said "An empty
`visibleOverlays` array MUST clear all visible overlays" since v0.4. The outline
carries a §2c correction; no sentence was written, because writing one would
have duplicated a normative rule rather than added one.

`schemas/manifest.v0.4.json` is unchanged by v0.4.3. No wire field, no command,
no behaviour changes — this revision moves facts from the records into the
document.

**Ratification, 2026-09-19.** The three sentences above are law as of this
revision. Each guard was run immediately before its marker was flipped, at the
ratifying commit, because a ratification is worth exactly as much as the test
that would catch its violation:

| Section | Guard | Result at ratification |
|---|---|---|
| 7.10 | `animation_immune_to_take` | ok. 1 passed; 0 failed |
| 7.10 | `overlay_persists_across_take` | ok. 1 passed; 0 failed |
| 7.14 | `fallback_covers_overlays` | ok. 1 passed; 0 failed |
| 16.6 | `a noop overlay command forwards no directive` | ok |
| 16.6 | `overlay.show on an on-air overlay is an idempotent noop` | ok |
| 16.6 | `overlay.hide removes the overlay; hide on hidden is a noop` | ok |

Two of the three could not have been ratified as first drafted. The two-key pass
over the drafting PR found §7.10's guards installing a transition directly into
state — so a test named for a take never entered `on_take`, and re-keying every
in-flight overlay animation there left all thirteen tests in the file green — and
found §7.14's View-bus qualifier unguarded, with the whole workspace staying at
309 passed after the qualifier was deleted from the code. Both now carry guards
proven by the mutations that used to pass: the take guards dispatch a real
`view.take` through the directive handler, and the fallback guard reads back the
Preview bus. §16.6 needed no repair; both its mutations always bit.

That history is the reason this revision's premise holds. "Writing law for what
is already true" is safe only when *true* means *guarded*, and for two of these
three sentences it did not, until it did. The trap that hid it — a test claiming
a path it never enters — is now §2a rule 7 of the implementation standards, with
three instances closed across three suites.

Ratified as its own change, not inside a feature PR. The counter-precedent is on
the record: §4's target-hygiene rule arrived inside PR #18 and needed a later
pass to make the nod explicit.

v0.4.2 ratifies two corrections that were already load-bearing in the tree, and
records the second one's birth rather than tidying it away.

| # | Change | Sections |
|---|---|---|
| 1 | **Recording-first-cut allowance on the CPU-readback prohibition.** §0.1 assumption 24 says outputs share frames with encoders "without CPU readback"; Prompt 09's record tap reads back. Rather than violate the row silently or weaken it for everything, the row gains a scoped, measured allowance for the recording output with four expiry trip-wires, and names the ZERO-COPY work order as the resolution path. | 0.1 item 24 |
| 2 | **Target hygiene as an agent duty.** Incremental build state is pruned after any falsification battery and a `target/` above 40 GB is reported rather than tolerated. Ratified with its provenance: the rule arrived inside PR #18 as the output of an authorized disk-triage interrupt (the counterexample was a 32 GB `target/` at ~600 MB free), not as its own separately-authorized change. Every previous standards rule landed on its own; this one did not, and the record says so. | `docs/implementation-standards.md` §4 |

Neither correction changes a wire format or a schema. `schemas/manifest.v0.4.json` is unchanged by v0.4.2.

v0.4.1 ratifies the Input Intent contract drafted spec-first by Prompt 08. The mapping rule and its failure mode were implemented and proven before ratification (PR #15); this entry makes them law.

| # | Change | Sections |
|---|---|---|
| 1 | **Input Intent mapping rule.** `control.bindings[]` had a preflight check for a missing command (§6.6 item 20) and no rule for what a binding *is*: one physical intent, one Section 16 command, with the payload keys that command's schema requires. Bindings could also shadow one another silently. | 6.6 (item 30, new), 19.3 (row 9 amended) |
| 2 | **`intentSource` audit field.** Two identical state changes — one from a Stream Deck button, one typed into the UI — were indistinguishable after the fact. The field is additive and optional; absent means a direct command. | 10.7.1 |

WS-only is reaffirmed rather than changed: Companion speaks the Section 16 WebSocket bus (Assumption 6), and **no Section 16 command surface is extended** — identity rides the audit and feedback paths, never the command envelope. `schemas/manifest.v0.4.json` is unchanged by v0.4.1.

v0.3.1 applied four patches (WASM memory ceiling, sub-scene audio routing, unresolved open questions in Section 27, Appendix A structural reference).

v0.3.2 is a clarification release: it writes down contracts that were already required but left implicit, and that implementers were therefore inventing. No behaviour that v0.3.1 defined has changed. New and amended material:

| # | Change | Sections |
|---|---|---|
| 1 | Server-push frame envelope (`stateChange`, `telemetry`) — Section 5.1 §5 required these events with no frame shape defined. | 5.4.1 (new) |
| 2 | The render channel: directive frame, engine→control-plane frames, `seq` semantics, reconnect resync. Section 5.2 drew the render node without a protocol. | 5.9 (new) |
| 3 | `show.stop` quiescence acknowledgement — "wait up to 2 seconds" never said what signals shutdown. | 16.1, 5.9.4 |
| 4 | `E_RATE_LIMITED` — Section 10.7 mandates flood protection with no failure mode in the registry. | 16 registry |
| 5 | Handshake rejection: HTTP 401 before upgrade is now the normative path, replacing the unachievable "error frame then close". | 5.3 |
| 6 | Command authorization matrix — the role table was prose, so implementers inferred per-command permissions. | 16.0 (new) |
| 7 | Item-reference grammar formalized (ABNF + which forms each command accepts). | 5.7 |
| 8 | `item.reset` — Section 17.3's `reset` event had no command, leaving `ERROR`/`MISSING` terminal via the API. | 16.4 |
| 9 | TURN credential derivation — the response shape had no derivation rule, so vended credentials could not authenticate. | 9.6.2 |
| 10 | `show.start` warnings policy against the Section 19.1 exit codes. | 16.1 |
| 11 | Audit record shape and retention. | 10.7 |
| 12 | `sequenceRef` declared reserved-unresolvable in v0.3 (no sequence registry exists in the schema). | 16.4 |

`schemas/manifest.v0.4.json` is **unchanged** by v0.3.2. Item 12 records a known structural gap rather than closing it; closing it is a v0.4 schema revision.

v0.3.3 answers three questions the audio engine cannot be built without, and which nothing in v0.3.2 addressed:

| # | Change | Sections |
|---|---|---|
| 1 | How audio follows the master clock, and the real-time thread discipline that makes it possible. | 8.9 (new) |
| 2 | The audio fault class. `underrun` appeared nowhere in the spec, and §10.1 carried no audio field, so a glitched show had nothing to report and no defined relationship to the watchdog. | 8.10 (new), 10.1, 10.1.1 |
| 3 | That the Section 10.3 watchdog is a **video** watchdog: an audio underrun must not black the View. | 10.3 |

`schemas/manifest.v0.4.json` is unchanged by v0.3.3.  
Relationship to earlier versions: this document supersedes SPEC v0.2.5. It consolidates SPEC v0.1, SPEC v0.2, and the v0.2.1 errata (via the v0.2.5 consolidation) and introduces the v0.3 composable broadcast language: the two-axis model, element identity, the state-diff transition engine, overlays, sub-scenes, automation, plugins, quality profiles, and the abuse model. Where this document differs from prior versions, this document wins. Prior versions remain in `docs/` as history.

---

## 0. Assumptions and phasing honesty

### 0.1 Assumptions

The following assumptions are normative unless changed by spec revision:

1. **Single primary render node for MVP.** The control plane may run on the same machine as the render node.
2. **The reference target is an Intel Mac with discrete graphics.** Specifically: an Intel MacBook Pro (6-core i7, 16 GB RAM, Intel UHD 630 integrated plus AMD Radeon Pro 555X discrete), probed and recorded in `docs/hardware-baseline.txt`. Apple Silicon is welcome and supported, but MUST NOT be assumed. Linux cloud nodes are for guest ingest, distribution, backup, and benchmarking, not the primary local playout path unless explicitly configured.

   *This corrects v0.3, which named Apple Silicon as the primary target.* The correction is not a downgrade: the project's founding proof is that this engine runs a show on the machine that could not serve it under OBS. Every acceptance measurement — the frame budget, the degradation ladder, AC-5's 30-minute soak — is measured on that machine or it is not measured.
3. **All live media is pre-normalized.** The live render engine must not transcode, motion-interpolate, or repair media during live playout.
4. **OBS is not a dependency.** OBS is only used as a benchmark baseline and optional Plan B through `obs-websocket`.
5. **Smelter is reference only.** The NBE Rust/wgpu engine is custom. Smelter informs API shape and benchmarking but is not required at runtime.
6. **Companion is the Stream Deck integration path.** Companion emits NBE WebSocket commands. No custom Stream Deck plugin is built for v1.
7. **Show packages are self-contained folders.** All local assets are referenced by relative path from the package root.
8. **The operator is a single human.** UX must minimize cognitive load, favor big state-clear controls, and automate recovery where possible.
9. **Internet independence is mandatory.** Local playout must continue if WAN is lost. Remote guests and streaming may fail gracefully.
10. **House rate is 30 fps for MVP.** 60 fps is manifest-supported for future showcase episodes but is not required for v1 acceptance.
11. **Fonts and graphic templates are packaged.** Text rendering must not depend on host-system fonts unless explicitly declared. *(v0.4.46 row 69)* The words of a frame (§7.19) are in the engine's own face, Inter, which is in its binary and so the same on every machine; `font: "show"` puts them in the package's.
12. **Security is local-first.** v1 assumes a trusted local network or VPN. Auth tokens are used, but full multi-tenant RBAC is not a v1 hard requirement.
13. **RSS ticker content is sanitized.** The ticker renderer must treat RSS text as untrusted display text, not markup or code.
14. **Recording container default is fragmented MP4.** Matroska is allowed, but fragmented MP4 is the default crash-safe container.
15. **Hardware encode is mandatory.** If hardware encoder is unavailable, live streaming/recording must refuse to start rather than fall back to CPU x264.
16. **The normative schema lives at `schemas/manifest.v0.4.json`.** That repository file is the byte-exact normative artifact; any copy embedded in this document is informational. If they ever diverge, the repository file wins and the divergence is a spec bug.
17. **Deprecation aliases.** `program.*` commands are accepted by the control plane for one spec version and map 1:1 to `view.*` commands, emitting a deprecation warning in telemetry. The schema accepts `layer` as an alias for `element` during migration only.
18. **Migration tooling.** A CLI tool `nbe-migrate` converts a v0.2 show package to a v0.3 package. Preflight in a v0.3 engine rejects v0.2 manifests.
19. **WASM sandbox.** Element plugins run in Wasmtime/Wasmer-class runtimes with strict WASI capabilities: no network, no disk writes outside designated temp mounts, no ambient authority.
20. **WGSL sandbox.** Effect plugins are strictly fragment shaders operating on bound textures, validated via `naga`. They cannot execute arbitrary compute shaders that bypass the render graph.
21. **Cloud cost profile.** Cloud is TURN relay, guest ingest, and distribution/backup only, at an estimated envelope of $0.10–$0.50 per broadcast-hour for managed TURN/relay egress. Self-hosted TURN reduces marginal cost toward zero.
22. **Floor device baseline.** The 2019 dual-GPU Intel/Radeon MacBook Pro is the reference floor. The degradation ladder MUST engage gracefully on it.
23. **Sequence recursion — none.** The rundown is flat: `sequenceRef` was retired in v0.4 (§16.4) and there is no nesting to cap. The space-axis sub-scene depth cap of 4 is unaffected and remains in force.
24. **Multi-output frame sharing.** Outputs share rendered frames with hardware encoders via GPU texture sharing (Metal `IOSurface` / Vulkan external memory) without CPU readback.

    **Scoped correction, ratified in v0.4.2 — recording first cut.** The sentence above stays as the general rule and the target. It is not what v1's record tap does: the Prompt 09 recording output rides a **measured CPU readback**, and the measurement is why the allowance is narrow rather than open-ended. On the reference machine (§0.3), against dress content at 1080p30, render + `readback_view` costs p95 **19.2 ms** and max **23.9 ms** of the **33.333 ms** frame budget, with **0 of 600** measured frames over budget and zero View drops across three recorded takes (`docs/09-measurements.md`, complete pastes). A budget pre-check sheds record frames before the View can be made late, so the degradation order is record-yields-first by construction.

    The allowance covers **the recording output only**, on the reference machine's geometry, and it expires on any of four measured trip-wires, each of which mandates the zero-copy path instead: dress-content composite + readback p95 crossing ~28 ms; encoder, mux and audio-tap load tripping View drops; any resolution above 1080p (4K readback alone is ≈48 ms, exceeding the budget — no re-measurement needed); or long-run p99 over budget. Streaming (Prompt 10) inherits no allowance from this row.

    **CORRECTION (b) RESCOPED — RATIFIED 2026-09-21 as v0.4.4** (drafted 2026-09-19). ZERO-COPY Phase 2 built the zero-copy tap this row describes, and the shape the tree supports is **(b) rescoped**, not (a) discharged. Discharge would require the allowance to have no remaining condition, and it has one: the CPU readback path *survives by design* as the portability floor (no IOSurface off Apple platforms), the test seam, and the fallback when the probe fails. A machine without the chain still records, lawfully, by reading back. So the allowance narrows rather than vanishing, and its narrowed form is: **the recording output MAY use CPU readback only where the zero-copy probe reports the chain unavailable, and the engine MUST report which path is live** (`record_tap_path` in the §10.1 tick, itself a §10.1 wire addition ratified with this revision — **always emitted, stubbed `"none"` before any take has selected a path**, per §10.1.1; it shipped absent-until-selection in Phase 2 and ZERO-COPY Phase 3b corrected that). The four measured trip-wires of the original allowance are superseded by the probe: what they predicted, it measures. Rewording (c) was considered and rejected — naming the render-loop deadline instead of the bus would make the rule true of more paths than intended, including ones that read back on the frame path. Guarded by `a_failed_probe_selects_cpu_readback_and_the_fallback_reaches_telemetry` (`crates/nbe-engine/tests/zerocopy_tap.rs`): suppress the report and it fails.

    **The resolution path for the general rule is the ZERO-COPY work order**, which lands IOSurface-backed `CVPixelBuffer` → `MTLTexture` → `wgpu::hal` import so decode, composite and encode share one surface as this row describes. Until it lands, an implementation reading this row alone would conclude v1 violates it; that conclusion is correct about the mechanism and wrong about the authorization, which is what this note exists to record.

25. **WASM memory ceiling.** Every plugin instance runs under a hard memory limit (default 64 MiB, manifest-configurable via `maxMemoryMib`). Exceeding it MUST terminate the plugin instance and substitute a transparent frame — it MUST NOT crash the render node.

### 0.2 Phasing honesty note

v0.3 is a superset. The MVP hard ceiling (Section 20) and the implementation order (Section 26) still govern what gets built first. v0.3 features (plugins, automation, advanced state-diff transitions) MUST NOT delay the first broadcast. The core playout engine must reach AC-5 (30-minute zero-drop) before advanced compositing features are merged.

---

## 0.3 The reference envelope

`docs/hardware-baseline.txt` is a machine-generated probe of the reference target, and it is normative for the resource model in §12.11: the arithmetic is against that machine, not an imagined one. It MUST be regenerated (`system_profiler SPHardwareDataType SPDisplaysDataType`) whenever the reference target changes, and the change MUST be a spec revision.

Two properties of the reference target are load-bearing and are called out because they do not hold on Apple Silicon:

1. **Memory is not unified.** The discrete adapter has dedicated VRAM (4 GB) and the integrated one a dynamic allocation (1536 MB). §12.6's unified-memory clamp does not apply, and the resource model in §12.11 MUST therefore speak both models rather than assuming either.
2. **There are two adapters.** The engine MUST request a high-performance adapter explicitly (`wgpu` power preference, or the platform equivalent) and MUST log which adapter it selected, its backend and its device type. Leaving the choice to a default makes it a function of driver version, OS version and power state.

# 1. Scope and locked decisions

NBE is a purpose-built live news broadcast/playout system.

It replaces an OBS-based prototype with a deterministic, manifest-driven broadcast engine.

## 1.1 Locked decisions

| # | Decision | Normative ruling |
|---|---|---|
| 1 | Engine | Custom Rust engine using `wgpu`. Smelter is reference for API shape and benchmarking. OBS is benchmark/Plan B only. |
| 2 | Control plane | TypeScript/Node rundown engine. WebSocket + JSON command API is the single control bus. Bitfocus Companion drives Stream Deck XL. |
| 3 | House rate | 30 fps default. 60 fps per-show only for showcase episodes. |
| 4 | Platform | macOS-first render node with Apple Silicon VideoToolbox. Linux cloud render node with NVENC for guests/distribution/backup. Windows/browser future preserved via `wgpu`. |
| 5 | Show package | Folder + `manifest.json`. Preflight validator must prove package air-ready before load. |
| 6 | Guest ingest | WHIP/WebRTC remote guests. NDI or HDMI/SDI capture for local sources. Screen/app mirroring forbidden. |
| 7 | Network | 10–20 Mbps up minimum, 100 Mbps aspirational. Local playout survives total internet loss. |
| 8 | Schedule | No dates or timelines. Phases exit by acceptance tests only. |

---

# 2. Normative language

The keywords **MUST**, **MUST NOT**, **REQUIRED**, **SHALL**, **SHALL NOT**, **SHOULD**, **SHOULD NOT**, **RECOMMENDED**, **MAY**, and **OPTIONAL** are to be interpreted as described in RFC 2119.

---

# 3. Normative glossary

Generated from the canonical `VOCABULARY.md` ledger. One term, one definition. If a term is not here or in the ledger, it is not normative.

## 3.1 Time axis — editorial: when things play

| Term | Status | Since | Definition | Aliases / notes |
|---|---|---|---|---|
| Network | normative | v0.1 | The top-level identity: branding, fonts, fallback assets, template library. | |
| Channel | normative (hook only) | v0.1 | A 24/7 programmed stream of Shows. Scheduler is post-v1; schema must not preclude it. | |
| Show | normative | v0.1 | A single program/episode definition: video/audio specs, outputs, fallback. | |
| Rundown | normative | v0.1 | The root Sequence of a Show: the editorial order of play. | |
| Sequence | normative | v0.3 | A flat, ordered container of Items. `rundown` is the only Sequence; nesting was retired with `sequenceRef` in v0.4 (§16.4). Reusable across Shows. | generalizes Rundown/Segment/Subsegment |
| Segment | normative | v0.1 | Conventional top level of a Rundown. IDs A–K by convention; schema allows A–ZZ. | |
| Subsegment | normative | v0.1 | Conventional second level of a Rundown (A1, A2…). | |
| Item | normative | v0.3 | Leaf of a Sequence: scene reference, clip reference, live source reference, or generated slate. | |
| autoFollow | normative | v0.1 | Per-item flag to advance automatically when media ends. | subsumed by Automation |

## 3.2 Space axis — visual: what is on screen

| Term | Status | Since | Definition | Aliases / notes |
|---|---|---|---|---|
| Scene | normative | v0.3 | A named, reusable visual composition: element list + per-element state + audio state. | |
| Sub-scene | normative | v0.3 | A Scene referenced as an Element inside another Scene; rendered once to a texture, reusable N times. | pre-comp; scene-as-source |
| Element | normative | v0.3 | The atomic addressable visual unit, with persistent identity across Scenes. | renames Layer |
| Group | normative | v0.3 | A named collection of Elements moved/toggled as one. | |
| Effect | normative | v0.1 | A stateless visual transform applied to an Element (chroma key, luma key, color correction, blur, mask, border, shadow, crop, custom WGSL). Built: §7.11, §7.18, §7.19 and `transform.crop`. | |
| Transition | normative | v0.1 | An interpolation between two element-state maps. v0.1: cut/mix. v0.3: the state-diff engine (move, wipe, sting, DVE as parameterizations). | |
| Overlay (DSK) | normative | v0.3 | A compositing level applied after the transition; its elements persist across scene changes. `View = overlay(transition(A, B))`. | downstream key |
| Template | normative | v0.1 | A parameterized graphic (lower third, banner, ticker) with typed fields. | |
| Ticker | normative | v0.1 | The scrolling text element; scrolls by texture offset, never re-layout per frame. | |

## 3.3 Buses and outputs

| Term | Status | Since | Definition | Aliases / notes |
|---|---|---|---|---|
| View | normative | v0.3 | The main live/recorded composited output. | renames Program |
| Preview | normative | v0.1 | The staging bus: what transitions into View. | |
| Multiview | normative | v0.3 | Operator grid render target: view, preview, source thumbnails, meters, tally borders. | |
| Fallback slate | normative | v0.1 | The resident emergency image; automatic cut-to target on failure, ≤ 1 frame late. | |

## 3.4 Control

| Term | Status | Since | Definition | Aliases / notes |
|---|---|---|---|---|
| Command bus | normative | v0.1 | The single WebSocket+JSON channel all control traffic passes through. | |
| Envelope | normative | v0.1 | The command message wrapper: `v`, `id`, `command`, `payload`, `baseStateVersion`. | |
| stateVersion | normative | v0.1 | Monotonic control-plane version for optimistic concurrency. | |
| Binding | normative | v0.1 | A trigger→action mapping (Companion key, hotkey, MIDI, OSC, web button). | |
| Preset | normative | v0.3 | A named reusable configuration: element, effect, transition, scene, or audio. | |
| Snapshot | normative | v0.3 | A named, recallable state of the entire View, including overlay visibility. | |
| Automation rule | normative | v0.3 | trigger + conditions → command. Runs through the command bus with the same preconditions as a human. | advanced scene switcher |
| Automation hold | normative | v0.3 | Global automation kill switch; takes effect within 1 frame. | |
| Tally | normative | v0.3 | Live-source indication, operator- and talent-facing. | |
| Marker | normative | v0.3 | A rundown bookmark; doubles as a recording chapter. | |
| Role | normative | v0.1 | Permissions class: monitor, operator, producer, admin, render. | |

## 3.5 Media and assets

| Term | Status | Since | Definition | Aliases / notes |
|---|---|---|---|---|
| Asset | normative | v0.1 | A packaged media file with kind, format, hash, cadence, and loop metadata. | |
| Show package | normative | v0.1 | The self-contained folder: manifest + media + templates + audio. | |
| Mezzanine | normative | v0.1 | The house format every asset is normalized to (CFR, house rate, H.264 High, 48 kHz, −16 LUFS). | normalized format |
| Loop | normative | v0.1 | Deterministic master-clock modulo playback: `frame(t) = (F − t0) mod P`. No restart events. | |
| Cadence | normative | v0.1 | Source frame-rate character, preserved via frame holds. | |
| Pulldown | normative | v0.2 | The declared frame-hold pattern for non-house rates (`pattern`, `repeatNthSourceFrame`, `repeatOnePerNSourceFrames`). | |
| Preflight | normative | v0.1 | The CI-runnable proof that a show package is air-ready. | |
| Plugin package | normative | v0.3 | A WASM element plugin or WGSL effect plugin with manifest, version pin, memory ceiling, and permission list (deny by default). | |

## 3.6 Audio

| Term | Status | Since | Definition | Aliases / notes |
|---|---|---|---|---|
| Bus | normative | v0.1 | A named audio channel group: mic, clip, music, sfx, guest, master, guestReturn, ifb. | |
| Mix-minus | normative | v0.2 | The guest return mix excluding that guest's own audio. Mandatory per guest. | |
| IFB | normative | v0.2 | The anchor monitor bus: program minus anchor mic, plus talkback. | |
| Ducking | normative | v0.1 | Automatic music attenuation under speech. | |
| Soundboard | normative | v0.1 | RAM-resident SFX triggered in under 20 ms. | |
| AFV | normative | v0.3 | Audio-follow-video: the named mode for audio tracking the taken source. | implicit in audioPolicy previously |
| PFL | normative | v0.3 | Pre-fade listen; formalizes monitor-only solo. | |

## 3.7 Operations and reliability

| Term | Status | Since | Definition | Aliases / notes |
|---|---|---|---|---|
| Master clock | normative | v0.1 | The single monotonic show clock everything derives from. | |
| Watchdog | normative | v0.1 | Frame-deadline monitor that triggers fallback. | |
| Telemetry | normative | v0.1 | The per-second engine state stream. | |
| House rate | normative | v0.1 | The output frame rate: 30 fps default, 60 for showcase. | |
| Quality profile | normative | v0.3 | A hardware-probed performance envelope selected at startup: `potato`, `consumer`, `pro`, `reference`. | |
| Degradation ladder | normative | v0.3 | The ordered yield list under load: preview fps, loop caches, effect quality, multiview — View is never degraded. | |
| Captions | normative | v0.3 | Sidecar text output (WebVTT-class) alongside the stream; burn-in later via an Overlay element. | `caption.cue` and the take's `<take>.vtt`: v0.4.42 row 2 |

## 3.8 Deprecated terms

| Deprecated term | Replacement | Since | Alias compatibility |
|---|---|---|---|
| Program (bus) | View | v0.3 | `program.*` commands map 1:1 to `view.*` for one version |
| Layer | Element | v0.3 | schema accepts `layer` as alias for `element` during migration only |
| Scene collection | — | — | OBS-ism; forbidden |
| OS-level hotkey | Binding | v0.1 | — |

---

# 4. Two-axis system hierarchy

v0.3 splits the single v0.1 hierarchy into two orthogonal axes.

## 4.1 Time axis (editorial: when things play)

```text
Network
  └── Channel         // future 24/7 scheduler; schema-only in v1
       └── Show
            └── Rundown (the only Sequence; flat since v0.4)
                 └── Item (references a Scene)
```

## 4.2 Space axis (visual: what is on screen)

```text
Scene
  └── Sub-scene (Scene as Element, depth cap 4, DAG)
       └── Element (persistent ID)
            └── Effect / Plugin
```

## 4.3 The bridge

An `Item` on the time axis references a `Scene` on the space axis via `sceneRef`. When an Item becomes active, its referenced Scene is instantiated on the View or Preview bus.

## 4.4 Migration

v0.2 packages migrate mechanically via `nbe-migrate` (Section 6.7). The v0.1/v0.2 model (Segment → Subsegment → LayerStack → Layer) maps onto Sequence → Item → Scene → Element.

---

# 5. Subsystem 1 — Show/Rundown control plane

## 5.1 Responsibilities

The control plane is the authoritative show-state owner.

It MUST:

1. Load and validate show packages.
2. Own the rundown state machine.
3. Expose the WebSocket JSON command API.
4. Validate all commands against schema and current state.
5. Emit state-change events to all connected clients.
6. Translate operator commands into render-node directives.
7. Maintain monotonic `stateVersion`.
8. Enforce preconditions before allowing live transitions.
9. Persist last known show state locally for crash recovery.
10. Provide a snapshot API for dashboards and iPhone clients.
11. Vend time-limited TURN credentials.
12. Maintain the append-only audit log of control-plane actions and auth events.

It MUST NOT:

1. Decode video.
2. Composite frames.
3. Mix final audio.
4. Depend on OBS.
5. Require internet connectivity for local playout.

## 5.2 Runtime topology

```text
+-------------------+       WebSocket JSON       +-------------------+
| Web dashboard     | <------------------------> |                   |
+-------------------+                            |                   |
                                                 |   Control Plane   |
+-------------------+       WebSocket JSON       |   Node/TypeScript |
| iPhone controller | <------------------------> |                   |
+-------------------+                            |                   |
                                                 |                   |
+-------------------+       WebSocket JSON       |                   |
| Companion bridge  | <------------------------> |                   |
+-------------------+                            +---------+---------+
                                                           |
                                                  WebSocket JSON
                                                           |
                                                 +---------v---------+
                                                 | Rust Render Node  |
                                                 | wgpu compositor   |
                                                 +-------------------+
```

All control traffic MUST pass through the control plane. Direct dashboard-to-render-node control is forbidden in v1.

## 5.3 WebSocket endpoint

Default local endpoint:

```text
ws://127.0.0.1:8462/nbe/v0.3
```

TLS endpoint for remote/VPC use:

```text
wss://render.local:8463/nbe/v0.3
```

Connection handshake MUST include:

```http
Authorization: Bearer <token>
X-NBE-Role: operator|producer|monitor|admin|render
```

Roles:

| Role | Permissions |
|---|---|
| `monitor` | read state/telemetry only |
| `operator` | live commands, take, graphics, audio, record/stream |
| `producer` | load/preflight/edit rundown/ticker |
| `admin` | all commands, config, auth |
| `render` | internal render-node directive channel |

The prose above states each role's intent. The normative per-command permissions are the matrix in Section 16.0; where prose and matrix disagree, the matrix wins.

The token is authoritative for the role. `X-NBE-Role` is client-asserted and MUST be verified against the role the token resolves to; a mismatch is a handshake failure. Token comparison MUST be constant-time, and an empty or absent token MUST NOT resolve to any role.

**Handshake rejection (normative, amended in v0.3.2).** A failed handshake MUST be rejected before the WebSocket upgrade completes, with HTTP `401 Unauthorized` and a JSON body carrying the Section 5.4 error response shape and code `E_AUTH`. The rejection reason returned to the peer MUST be generic; the specific reason (unknown token, role mismatch, expired credential) is written to the audit log, not to the unauthenticated caller.

> v0.3.1 required the server to "close the socket with an `E_AUTH` error frame first." That is not achievable when the connection is refused at the HTTP upgrade, which is the correct layer to refuse it at. v0.3.2 replaces that requirement with the 401 path above.

## 5.4 Message envelope

**The wire version is not the document version.** `v` is `"0.3"` and stays
`"0.3"` through v0.4, deliberately: v0.4 is patch-class on the wire — it adds
two optional fields (`viewItemStartFrame`, `showState`) and removes two
commands, none of which changes how a v0.3 client parses a frame it
understands. Bumping `v` would force every client to re-handshake for a
revision that breaks nothing. The wire version moves when the wire's *framing*
changes, not when the specification is revised.

All client-to-server command messages MUST use this envelope:

```json
{
  "v": "0.3",
  "id": "0d9f5c6a-7b8a-4a61-9b0a-5f5a5c8d99ab",
  "command": "view.take",
  "payload": {},
  "baseStateVersion": 412
}
```

Fields:

| Field | Type | Required | Description |
|---|---:|---:|---|
| `v` | string | yes | Protocol version. |
| `id` | UUID | yes | Client-generated request ID. |
| `command` | string | yes | Command name. |
| `payload` | object | yes | Command-specific payload. May be `{}`. *Its text is well-formed Unicode, no half of a surrogate pair, and it nests at most 64 levels: anything else is `E_BAD_PAYLOAD`, for every command (v0.4.46 row 34). What a command brings is held and sent again with a resync, and one the render node cannot read is refused whole.* |
| `baseStateVersion` | integer | no | If present, command is rejected on version conflict. |

Server response:

```json
{
  "v": "0.3",
  "requestId": "0d9f5c6a-7b8a-4a61-9b0a-5f5a5c8d99ab",
  "status": "ok",
  "stateVersion": 413,
  "data": {}
}
```

Error response:

```json
{
  "v": "0.3",
  "requestId": "0d9f5c6a-7b8a-4a61-9b0a-5f5a5c8d99ab",
  "status": "error",
  "stateVersion": 412,
  "error": {
    "code": "E_FORBIDDEN_STATE",
    "message": "No preview item armed."
  }
}
```

**`error.details`** (v0.4.13 row 1). An error response MAY also carry
`error.details`, an object of facts about the refusal: the item, element,
guest or asset it names, or the numbers behind it. Its keys depend on the
refusal.
- A key that a section names is normative for that refusal. Today that is
  §5.9.4's `reason: "recovering"`, with `E_RECOVERING`.
- Every other key is informative. For example, a `show.load` that the control
  plane's preflight time bound killed (`E_PREFLIGHT_FAILED`) carries the
  numbers behind the bound: `derivedMs`, `ceilingMs`, `basis`,
  `refusalBypassed` and `remedy`. Whether that bound belongs in the SPEC is an
  open question (v0.5 outline §4).
- A response without `details` is complete.

**"ok" means applied (v0.4.44 row 7).** A command that sends the render node
a directive replies once the render node has answered that directive, or
after 250 ms, whichever comes first.
- `data.applied: true`: the render node applied it.
- `data.applied: false`: it had not answered by then, or no render node was
  connected to answer. The command is accepted and its change stands; it is
  not yet confirmed.
- Refused: an error response with the render node's own code (§16). The
  command's change is undone. `details.reason` is `"engineRefused"`, with
  `engineCode`, `engineReason`, the command's `stateVersion`, `restored` (what
  was undone) and `conflicted` (what something later had changed again, and
  was left).
- `show.load`, `show.unload`, `show.stop` and the outputs' starts and stops
  reply as before: each has its own lane. A command that sends nothing
  carries no `applied`.
- *(v0.4.44 row 9)* An outcome that comes after a `data.applied: false`
  reply is not lost. Applied: the command's sender gets a `commandOutcome`
  frame (§5.4.1), `outcome: "applied"`. Refused: the change is undone as a
  refusal in time is (`restored`, `conflicted`, the resync), with one bump
  and one `stateChange`, audited `directive.refusedLate`, and the sender gets
  `outcome: "refused"` with the engine's `code`, `reason`, `restored` and
  `conflicted`. The control plane keeps the last 64 unconfirmed commands for
  this; a refusal of one older than that is audited and shown
  (`engineRefusal`) only, as before.

**One command at a time (v0.4.44 row 8).** The control plane runs commands
one at a time, first come first served, across every connection and every
automation rule's action (a connection's own commands were already in
arrival order). A command holds its turn from its checks until its change is
complete: its send, and for `show.stop` the acknowledgement it waits for
(§5.9.5). It gives up its turn before its reply waits on the render node
(row 7), and when it fails. So a check a command makes before an await still
holds after it: of two `show.load`s at once, the second finds the first's
package loaded, and a command sent while a load's preflight runs waits for
the load and runs on the loaded show. The cost: a command can wait behind a
`show.load`'s preflight (no show is running then) and behind a `show.stop`'s
acknowledgement (at most its grace), never behind another command's wait on
the render node. The control plane's own changes that are no command (a
ticker's expiry, the outputs' re-issue, a guest's connect, the belief's
correction, an item event) do not take a turn.

## 5.4.1 Server-push frames (normative, new in v0.3.2)

Section 5.1 §5 requires the control plane to emit state-change events to all connected clients, and Section 10.1 requires telemetry at least once per second. Both are **server-initiated** frames: they are not responses, they carry no `requestId`, and they MUST NOT be confused with the Section 5.4 response shapes.

Every server-initiated frame carries a `kind` discriminator:

```json
{
  "v": "0.3",
  "kind": "stateChange",
  "stateVersion": 413,
  "changed": ["viewItem", "previewItem", "itemStates"],
  "state": {}
}
```

```json
{
  "v": "0.3",
  "kind": "telemetry",
  "data": {}
}
```

| Frame | When | Payload |
|---|---|---|
| `stateChange` | Once per accepted command, after the `stateVersion` bump, to every connected client whose role may observe the affected state. | `stateVersion`, `changed` (array of changed top-level keys: the status snapshot's, and `itemStates`, `elementPatches`, `rundown` and the other on-air fields `show.getState` draws from; never a command's name, v0.4.46 row 31), `state` (~~the changed subset, or the full snapshot when `changed` is absent~~ the full snapshot). |
| `telemetry` | On the subscriber's interval, to clients that ran `system.telemetry.subscribe`. | `data`: the Section 10.1 field shape. |
| `levels` *(v0.4.46 row 26)* | Each time the render node sends `audioLevels` (§5.9.3), ten a second, to clients that subscribed with `levels: true`. | `busPeakDbfs`, and `masterSpectrumDb` while the analyzer is on: a picture of the moment, no state. |
| `chat` *(v0.4.46 row 48)* | At once to a client that subscribes with `chat: true`, then at most five a second while there is something to tell. | `fresh` (forget the list: `add` is all of it), `rooms` (`place`, `channel`, `state` `joining` \| `open` \| `away`, `why?`), `keyed` (YouTube's key is kept), `add` (messages) and `gone` (what was taken away), §16.14a. |
| `itemStatus` *(v0.4.21 row 1)* | Once per rundown item whose state changed, after the change's `stateVersion` bump, to every client that may observe the rundown; after the `stateChange` when a command changed it. | `itemRef`, `from`, `to` (§17.3 states; `from` null: new to the rundown; `to` null: left it), `stateVersion`. |
| `commandOutcome` *(v0.4.44 row 9)* | To the sender of a command that replied `data.applied: false`, when its directive's outcome comes later (§5.4). Never to anyone else. | `forRequest` (the command's request id; the frame carries no `requestId`, which would make it a response), `command`, `stateVersion`, `outcome` (`applied` or `refused`); refused also `code`, `reason` (redacted), `restored`, `conflicted`. |

Rules:

1. Exactly one `stateChange` frame per accepted command. A command that mutates nothing (a no-op or a rejected command) MUST NOT emit one. A report of the render node's `devices` (§5.9.3) is told to the clients in one as well, with `changed: ["devices"]` and the `stateVersion` as it stands: a camera that is plugged in is no change of the show, and a command sent on the version before it is not refused for it *(v0.4.46 row 39)*. So is its report of `slides`, with `changed: ["slides"]` *(row 62)*.
2. A `stateChange` frame MUST carry the same `stateVersion` that the command's success response carried, and MUST be observable no later than that response.
3. Push frames are droppable under backpressure; command responses are not. A client that cannot keep up MAY have `telemetry` frames coalesced or skipped, and MUST be disconnected rather than buffered without bound. A client that missed a `stateChange` recovers with `system.status`.
4. `kind` is reserved on server-initiated frames only. Client-to-server command envelopes MUST NOT carry `kind`; the render channel frames of Section 5.9 are the one exception and are accepted only from `render`-role sessions.
5. *(v0.4.21 row 1)* An `itemStatus` frame is sent for every rundown item whose §17.3 state differs from the state last sent, whatever changed it, and for no other item. It is droppable as rule 3 says; a client that missed one recovers from `show.getState`. A client MUST ignore a push `kind` it does not read.

## 5.5 State versioning

The control plane MUST maintain a monotonically increasing integer `stateVersion`.

A command with `baseStateVersion` not equal to current state version MUST fail with:

```text
E_VERSION_CONFLICT
```

Commands without `baseStateVersion` are accepted if otherwise valid.

## 5.6 View and Preview buses

The engine MUST maintain two logical video buses:

| Bus | Meaning |
|---|---|
| `PREVIEW` | The staging environment: what is prepared to go live. |
| `VIEW` | The main live/recorded composited output. |

The preview bus MUST be independently rendered and visible in operator UI.

A TAKE operation MUST promote the preview bus to view using the requested transition.

If no preview is armed, TAKE MUST fail.

The v0.1/v0.2 name for View is Program; `program.*` commands remain as deprecated aliases for one spec version (Assumption 17).

## 5.7 Item references

Commands use item references:

| Reference | Meaning |
|---|---|
| `A` | Sequence/Segment A |
| `A1` | Item/Subsegment A1 |
| `element:A.lowerThird` | Element with ID `lowerThird` in the active scene for A |
| `scene:SCN_A1` | Scene ID |
| `overlay:ticker` | Overlay ID |
| `guest:remote_1` | Guest source ID |
| `camera:main` | Camera source ID |

Subsegment IDs SHOULD match the `A1`, `A2`, `B1`, etc. convention.

### 5.7.1 Reference grammar (normative, new in v0.3.2)

```abnf
reference   = bare-id / prefixed
bare-id     = id                       ; a Sequence or Item id
prefixed    = kind ":" scoped-id
kind        = "element" / "scene" / "overlay" / "guest" / "camera"
scoped-id   = id [ "." id ]            ; the dotted form scopes an element to an item
id          = 1*( ALPHA / DIGIT / "_" / "-" )
```

A reference resolves against the loaded package. Resolution rules:

1. A bare id resolves against the Item index first, then the Sequence index. If it matches neither, the command fails with `E_NOT_FOUND`.
2. `element:<item>.<element>` resolves the element within the scene active for that item; `element:<element>` resolves within the current View scene. An id that exists in the manifest but not in the addressed scope is `E_NOT_FOUND`, not a silent no-op.
3. `scene:`, `overlay:`, `guest:`, and `camera:` resolve against their respective indexes.
4. A reference that parses but names an unknown prefix MUST fail with `E_BAD_PAYLOAD`, not `E_NOT_FOUND` — a malformed reference is a payload defect.

Which forms each command accepts:

| Payload field | Accepted forms |
|---|---|
| `itemRef` (`preview.set`, `view.cut`) | bare id only |
| `itemId`, `sequenceId`, `sceneId`, `overlayId`, `guestId`, `elementId`, `templateId`, `assetId`, `ruleId`, `pluginId` | bare id only — these are typed fields, not references |
| Automation rule `target`, render-directive `target` | any `reference` form |

Typed id fields are deliberately not references: a command that names a `sceneId` accepts `SCN_A1`, never `scene:SCN_A1`. The prefixed forms exist for contexts that address heterogeneous targets.

## 5.8 Operator topology (normative)

The anchor drives. A producer or second operator MAY join remotely.

The View is a served endpoint: any authorized client watches it over WHEP (Section 9.6) with hardware decode, in a browser or on a phone. Virtual-camera patterns are forbidden: the engine MUST NOT do GPU-readback detours to make the View visible to a remote operator.

**The local-monitor exception (v0.4.24 row 1, interim).** On the engine's own
machine only, the engine MAY read the **Preview** back for the local board:
- at most 5 frames a second, 960×540 RGBA8, never the View;
- served on `127.0.0.1` only, with no token (read-only pixels on loopback);
- only while the operator sets `NBE_PREVIEW_THUMBS=<port>`, and only while a
  client is connected (no client, no readback);
- with no device poll of its own: the map completes inside the render
  thread's own per-frame submit, never a second poller (#225, R42), and no
  frame-start poll is added.

It is off by default. The dress rehearsal's gating run and every soak run
leave it off; CI runs the dress a second time with it on, and that run must
pass the same gate. **Expiry:** this exception ends, and `NBE_PREVIEW_THUMBS`
is removed, when the IOSurface-over-XPC path carries the Preview to the local
shell with no readback (the board's path b).

Guest onboarding is one link, no install, browser capture — obs.ninja-class UX — with the mix-minus return and TURN vending built in (Sections 8.6, 9.6).

## 5.9 The render channel (normative, new in v0.3.2)

Section 5.2 requires all control traffic to pass through the control plane, and shows the render node hanging off it. This section defines the protocol on that link. It is not a second transport: the render node connects to the same endpoint as every other client (Section 5.3), authenticates with a token that resolves to the `render` role, and then exchanges the frames below.

Render-channel frames are distinct from the Section 5.4 command envelope. A `render`-role session MUST NOT issue commands; a non-`render` session MUST NOT receive directives.

### 5.9.1 Directive frame (control plane → render node)

```json
{
  "v": "0.3",
  "kind": "directive",
  "seq": 91,
  "stateVersion": 413,
  "command": "view.take",
  "target": {},
  "payload": {}
}
```

| Field | Meaning |
|---|---|
| `seq` | Per-connection monotonic counter, starting at `0` when that connection is established. |
| `stateVersion` | The `stateVersion` the directive was issued at. Every directive emitted for one command carries that command's version. |
| `command` | The command name that produced this directive. |
| `target` | Resolved references (Section 5.7.1) — resolved by the control plane, never re-resolved by the engine. |
| `payload` | Fully resolved parameters. Names that require lookup (for example a transition `preset`) MUST be resolved before emission; the engine never resolves policy. |

**The take payload's two durations (normative, new in v0.4.8 row 2).** Some
directives put an item on the View: `view.take`, the control plane's cut (which
arrives as a `view.take`), and `snapshot.recall`. Their payloads carry two
durations. These are different things, so they travel under different names:

| Field | Meaning |
|---|---|
| `durationFrames` | The **transition's** length: §16.2's field, resolved. A cut has none. |
| `itemDurationFrames` | The **item's** own duration: the §16.4 `durationFrames` of a timed item. An untimed item has none. |

The engine schedules a timed item's end (`itemEvent end`, §5.9.3) from
`itemDurationFrames`, counted ~~from the frame the item goes on air~~ in
wall-clock time from the point the engine applies the directive. The item airs
at the next frame boundary (`master+1`), up to one frame later. *(§2c, a
pre-ratification amendment from PR #37's two-key pass: the tree counts from
the apply point. In the dress rehearsal, A1, a 150-frame item, ended 5.00 s
after its take.)* It does so for a cut and a mix alike, and never from
`durationFrames`. An untimed item never ends: the engine has no end-of-file
signal. A take payload that does not read is refused, not partly applied. A key
outside the table, §16.2's `transition` and `audio`, and the recall's
`visibleOverlays` does not read *(added before ratification by PR #37's
fix-forward: strict on both sides)*. Inside `audio`, a key outside its
`transition`, `durationFrames` and `rampMs` does not read either: `TakeAudio`
carries `deny_unknown_fields`, mirroring the TypeScript schema's strict audio
object *(§2c, completed before ratification by PR #37's re-pass)*.

Delivery is fire-and-forget: emitting a directive MUST NOT block command processing. The outbound path MUST be bounded — a render node that cannot keep up has its directives dropped and counted, never buffered without bound (the Section 5.4.1 §3 rule).

### 5.9.2 `seq` semantics

`seq` is a continuity check **within a single connection**. It resets to `0` on every connect and reconnect. A fresh connection beginning at `seq 0` means "joined here", never "lost N directives". A gap in `seq` within one connection means directives were dropped, and the node MUST request a resync (Section 5.9.3) rather than infer the missing state.

### 5.9.3 Engine → control plane frames

Accepted only from `render`-role sessions; from any other role they MUST be ignored and the attempt audited.

| `kind` | Shape | Meaning |
|---|---|---|
| `engineHello` | `{ v, kind, engineInstanceId, startedAtMs, showRunning, masterFrame, lastAppliedStateVersion, package, viewItem, viewItemStartFrame, previewItem, visibleOverlays, fallbackActive, recording, streamTransportState }`. `package` is `{ path, loadStateVersion }` or `null`; a fact the render node does not hold is `null`. | **New in v0.4.9 row 3.** The render node's FIRST frame on every connection, before any other: what it holds, so the control plane can tell a restarted render node (a new `engineInstanceId`, audited `engine.restarted`) from a reconnect of the same one, and so a restarted control plane can adopt a running show (§5.9.4). |
| `engineTelemetry` | Section 10.1 fields the engine owns (Section 10.1.1) | Reported at 1 Hz. |
| `appliedStateVersion` | `{ v, kind, stateVersion }` | The most recent directive `stateVersion` the engine has applied. |
| `itemEvent` | `{ v, kind, itemRef, event, detail? }` where `event` is `end` \| `decodeError` \| `deviceLoss` \| `missing` | Drives the engine-observed rows of the Section 17.3 table: `PLAYING → DONE`, and the transitions into `MISSING`/`ERROR`. |
| `resyncRequest` | `{ v, kind, reason }` where `reason` is `seqGap` \| `reconnect` \| `internal` | The engine asks for a full snapshot. |
| `directiveRefused` | `{ v, kind, stateVersion, command, code, reason }`: the refused directive's `stateVersion` and command, the error token (`E_DISK`, `E_FORBIDDEN_STATE`, `E_BAD_PAYLOAD`, ...) and the render node's words without it | **New in v0.4.41 (row 4).** The render node refused a directive it was sent; its state did not change, and no `appliedStateVersion` follows. See below. |
| `audioLevelCrossing` | `{ v, kind, ts, bus, thresholdDbfs, direction, levelDbfs, masterFrame }` where `direction` is `rising` \| `falling` and `ts` is Unix milliseconds, fractional, read when the crossing was computed | **New in v0.4.7.** A bus level crossed an `audioLevel` rule's threshold, on the audio block it happened in (§13.2). Consumed by the automation evaluator, never applied as state. *Amended by Prompt 11 WU7 (§2c), inside the candidate:* ~~`{ v, kind, bus, thresholdDbfs, direction, levelDbfs, masterFrame }`~~ *— without `ts`, the span from crossing to action crossed a process boundary with no clock on the far side, so AC-25 #1 could not be measured end to end. `ts` is `engineTelemetry`'s `ts` (§10.1, Unix milliseconds) at sub-millisecond resolution.* |
| `audioLevels` | `{ v, kind, busPeakDbfs, masterSpectrumDb? }`: each bus's peak since the last of these, and the 30 bands of §10.1's `masterSpectrumDb` over the newest 171 ms while the analyzer is on | **New in v0.4.46 row 26.** Ten a second while audio is rendered. Handed on as `levels` (§5.4.1), never applied as state. |
| `media` | `{ v, kind, media: [{ id, state, transform?, durationFrames?, hasAudio, reason? }] }`: every file put into the running show, `state` `loading` \| `ready` \| `failed`; once ready the box its picture is shown whole in and a clip's length in house frames; `reason` in plain words | **New in v0.4.46 row 36.** The whole set, whenever one of them changes. The control plane keeps the last one, for `show.getState` and for what may go on air; a change goes to the clients as a `stateChange` of `rundown`. |
| `devices` | `{ v, kind, cameras: [{ id, name }], microphones: [{ id, name }], inputs: [{ input, device?, name?, state, reason?, runs }], webcam: { state, reason? } }`: what is connected to the render node's Mac, and the device each input of the show has or is to have, `state` `opening` \| `on` \| `unplugged` \| `failed` \| `off` (§16.9b), `runs` whether this one or the one before gives it a picture or a sound now, and how the show stands as a camera in other programs, `off` \| `opening` \| `on` \| `missing` \| `failed` (§9.8); sent at each change and after a resync *(v0.4.46 rows 39 and 51)* |
| `slides` | `{ v, kind, slides: [{ on, sceneId?, elementId, assetId? }] }`: every slideshow that is `on` the `view` or the `preview`, the scene it is of (none: an overlay's), and which of its pictures is there or comes (none: it is over, or none of them is there yet) | **New in v0.4.46 row 62.** The whole set, at each change and after a resync. The control plane keeps the last one, for `show.getState` and for the next render node (§5.9.4), and never applies it as state (§7.17). |
| `clips` | `{ v, kind, clips: [{ sceneId?, elementId, sinceFrame, frames }] }`: every clip on the View that comes to an end, the scene it is of (none: an overlay's), the master frame of its first picture, and how many house frames it lasts | **New in v0.4.46 row 84.** The whole set, at each change and after a resync; none says that a clip is over, which is to be reckoned (§12.8.2). While the View's item is stopped, nothing is sent. The control plane keeps the last one, as it keeps `slides`. |
| `heard` | `{ v, kind, hears, words: [{ word, frame, frames }], pause }`: what was said into the operator's microphone since the last one, each word with the master frame it began in and how many it lasted; whether whoever spoke has stopped for a moment; and how it is with the program that writes it down (`off`, `missing`, `starting`, `on`, `stopped`) | **New in v0.4.46 row 85** (§10.6.1). Sent when there is something new, and after a resync. No word is taken back. It is no change of the show: `stateVersion` stays, and `system.status` has `captions.hears`. A client subscribed with `levels` (§16.15) whose role may send `captions.set` gets the frame as it came. |

**`directiveRefused` (v0.4.41 row 4).** Before it, a directive the
render node refused sent nothing back: the render node logged a warning, and
the control plane saw only a missing `appliedStateVersion`, so the operator
could be told a start "was refused or is stuck" but not why. The control plane
audits each refusal (`directive.refused`, with the command, version, code and
reason), keeps the latest as §10.1's `engineRefusal` (and the latest per
command), and shows a refused `record.start` or `stream.start` as `failed` with
the render node's words. It bumps no `stateVersion`: neither the render node's
state nor the command's acceptance changed. *Since v0.4.44 row 7, a refusal that
lands while its command's reply is waiting (§5.4) is that reply: the command's
change is undone, in one bump and one `stateChange`, and what something later
had changed again is left, and the render nodes resynced
(`directive.refusalNotUndone`, audited). One that lands after the wait is as
above.* **Compatibility:** a control plane
that predates the frame does not parse it as a render-node frame and answers
`E_BAD_PAYLOAD` ("invalid envelope"); the render node logs that as an
unparseable frame and carries on, and the connection stands. A render node that
predates it sends nothing, and the start timeout of §10.1 stands in.

**A directive with no route is refused (v0.4.44 row 1).** A render node that
has no route for a directive's command refuses it, `E_UNSUPPORTED`, reason "no
engine route for `<command>`: nothing was applied", and does not acknowledge
it. It used to log it at debug and acknowledge it as applied. The control
plane forwards only commands the render node routes. ~~`show.unload` is the one
recorded exception (§10.3).~~ It has its route (v0.4.44 row 3).

Without `itemEvent`, the `PLAYING → DONE` and `→ MISSING`/`ERROR` rows of Section 17.3 are unreachable: no other actor observes media completion or decode failure.

A `decodeError` whose `detail` begins `held:` reports a clip that stopped decoding while playing, after the render node's retries (100, 300 and 900 ms), with the View holding its last frame. The item goes `ERROR`. `fallbackActive` is not raised, because the slate is not on air. The detail carries `E_CLIP_DECODE` or `E_CLIP_MISSING` and the source frame, for example `held: E_CLIP_DECODE: clip clip_a stopped decoding at source frame 412; the View holds its last frame`.

### 5.9.4 Reconnect and resync

A bounded, fire-and-forget channel plus a reconnecting engine means directives issued during an outage are gone. Guessing is not acceptable on air. Therefore:

1. On **every** render-role connection — initial connect and every reconnect — the control plane MUST send a `show.resync` directive before any other directive on that connection. Its payload is the full authoritative snapshot: `showState`, **`masterFrame`** *(v0.4.16 row 1)*, **`packagePath`** and **`packageLoadStateVersion`** *(v0.4.8 row 5)*, `viewItem`, **`viewItemStartFrame`**, **`viewItemEnd`** *(v0.4.8 row 3)*, `previewItem`, **`ftbActive`** *(v0.4.20 row 1, §7.16)*, item states, scene states, visible overlays, `automationHold`, and the `stateVersion` it was taken at.

   **`masterFrame`** (v0.4.16 row 1) is the frame the show's clock reads when the snapshot is sent.
   - **Its value.** While `showState` is `RUNNING` and the render node's reports have shown the clock advancing, it is the last reported master frame, advanced at the house rate by all the wall time since that report. It is `null` otherwise.
   - **Not capped.** Unlike `viewItemStartFrame`'s estimate below, it has no freshness window. The show's clock is wall time since its epoch, and a render node's death does not stop it. The window exists to keep a take from extrapolating a clock that may have stopped.
   - **A render node whose clock is `STOPPED`** (a restarted engine) starts it so that it read `masterFrame` at the instant the resync was received. That instant is taken before the resync's package load, which can take seconds.
   - **A render node whose clock is already running** (a reconnect, an adoption) keeps its own clock.
   - **Why.** The show's clock continues across a render node restart, so `viewItemStartFrame`, which the control plane holds in that clock, still names the same moment, and the View item's position does not jump. Until v0.4.16 a restarted engine began its clock at 0, while `viewItemStartFrame` named a frame in the old run. The failover drill measured the jump at about −170 frames: the item sat on air before its own start. That is the clip-jumps-back failure this section was written to prevent, reopened for restarts.

   `viewItemStartFrame` is the master frame at which the current View item went on air — §12.1's `t0` — and is REQUIRED whenever `viewItem` is non-null. Without it the snapshot says *what* is on air but not *since when*, so a reconnecting engine restarts a timed item from its first frame: a clip forty seconds in jumps back to zero, on air. It MUST be `null` when `viewItem` is `null`. The control plane does not see the engine's clock directly: its value is the engine's last reported master frame advanced at the house rate by the time since the report, while the clock advances, for at most the telemetry's freshness window, taken at the take (v0.4.11 row 1). The last report alone trailed the engine by up to a telemetry interval, and a render node sets its item's start from the resync, so a reconnect moved the item on air forward by that much.

   **A connect either completes its resync or leaves no registration** (v0.4.8 row 4). ~~If the control plane cannot build or send the snapshot, it MUST close that connection (WebSocket close code 1011, reason `show.resync handshake failed`), hold no registration for it, and surface the failure (the audit's `resync.handshakeFailed`, with the cause).~~ If the control plane cannot build or send the snapshot, it MUST do four things, in this order:
   1. release the connection's registration, so that it holds none from then on;
   2. audit the failure (`resync.handshakeFailed`, with the cause);
   3. warn;
   4. close the connection (WebSocket close code 1011, reason `show.resync handshake failed`).

   The order is load-bearing. The registration is gone before the close frame, so nothing is routed to a connection being torn down. The failure is on record before the teardown. *(§2c, v0.4.8 row 7, the fresh pass on PR #45: the struck text named the steps but not their order. The order lived only in the code, and row 7's "in rule 1's order" pointed at it.)*

   It MUST NOT leave a render connection registered but never resynced: rule 2 below would have that node hold and apply nothing, indefinitely. A render node treats the close as any other and reconnects against a clean slate.

   **A resync reconciles the package by load identity** (v0.4.8 row 5). `packagePath` names the package the show runs on. `packageLoadStateVersion` is the control plane's load generation for it: the `stateVersion` at which it last applied `show.load`. The forwarded `show.load` carries the same version, so the render node knows the generation of the load it applied. The pair travels together, and a generation without a path does not read and refuses the resync. On every resync the render node compares the pair with its own load:
   - **Equal:** it does nothing. A reconnect after a blip costs nothing and never touches media on air.
   - **Different, none loaded, or a load that failed:** it runs the same load `show.load` runs, before anything else in the snapshot applies, because the View, the overlays and the end all reference the package's content. ~~The content is trusted as-is, as `show.load` trusts it.~~ The content is checked as `show.load` checks it: the load check (the schema, then §19.2.2's errors) runs first, before anything of the previous package moves, and a package that does not pass is a load that failed (v0.4.44 row 4). A load that failed, by `show.load` or by an earlier resync, is never the load the render node holds, so a resync naming it loads again.
   - **A load that fails MUST NOT refuse the resync.** That would drop the connection, and every reconnect would retry the load. The rest of the snapshot applies, and nothing of any previous package stays renderable. With an item on air, the render node puts its slate on air and reports that item `missing` (§5.9.3), which the control plane turns into `MISSING` and `fallbackActive`; with none, nothing is reported and the slate stays as the snapshot set it.
   - **A later resync at the same identity retries the load** (the user's word of 2026-10-09). A package restored on disk therefore heals on the next resync, with no new `show.load` and no restart; the item comes back with the operator's `item.reset` and take. A failed load MUST NOT cause a `resyncRequest`: the render node retries only when a resync arrives (a connect, or rule 5 after a sequence gap), so each resync makes at most one attempt and the retry cannot loop.
   - ~~**A snapshot that names no package, or no generation, reconciles nothing.** Routing an unload to the render node is a separate item.~~ **A snapshot that names no package unloads** (v0.4.44 row 3). `packagePath` present and null is a control plane that holds no package: a render node that still holds one unloads it, before anything else in the snapshot applies, as `show.unload` does (§10.3). One that holds none moves nothing. **A path with no generation** (an older control plane) **reconciles nothing**, and an absent key says nothing about the package.

   **A resync re-establishes the on-air timed item's end** (v0.4.8 row 3): the snapshot carries the remaining time, and an item whose duration elapsed while the engine was disconnected ends immediately on resync. `viewItemEnd` is `{ itemRef, remainingFrames }`. `itemRef` MUST equal `viewItem`. `remainingFrames` is the item's `itemDurationFrames` (§5.9.1) less the wall-clock time since the control plane's take, rounded up to a whole frame and clamped to `[0, itemDurationFrames]`. It is present only while the item is timed and `PLAYING`; otherwise the key is absent. The engine schedules it as a take schedules an end, superseding any end still pending, so a resync never leaves two. Zero ends the item on receipt, late by the outage, on purpose. The count runs from the control plane's take, which precedes the engine's apply by a local hop, and the item airs at `master+1`, so the estimate is good to about a frame. An end that does not read, or that names another item than `viewItem`, refuses the resync before anything applies. Without it, an engine restart left a timed item on air for good, and autoFollow stopped there.

   An empty `visibleOverlays` array MUST clear all visible overlays. It is a full snapshot, not a patch, and "no overlays" is a state the snapshot has to be able to express.

   **`elementPatches` is the elements' on-air changes** (v0.4.44 row 5): element id → `{ visible?, opacity?, transform? }`, what `element.toggle` and `element.set` changed ~~since the load~~ *(on a `show.load` too, of a show whose elements a hand has changed, v0.4.46 row 37)*. A scene's own change (v0.4.46 row 22) is keyed `<scene>/<element>`; it lays over the element id's, and one naming a scene that does not declare the element is ~~skipped and logged~~ *logged, and waits for one that does (v0.4.46 row 37)*. Like `visibleOverlays` it is the whole set: present, even empty, it replaces what the render node holds; absent, it leaves it. It applies after the package lands, so a reload begins from the manifest and then takes the set. A patch that does not read refuses the resync before anything applies; one naming an element the package does not declare is ~~skipped and logged~~ *logged, and waits for one that has the id: a scene that is taken out and put back has its changes still (v0.4.46 row 37)*.
   **`browserPages` is the open web pages** (v0.4.46 row 28): `browserId` → the address the page is at. It too is the whole set, and it applies after the package lands. A page the render node has open stays where its own links have led, whatever the snapshot says; one it lacks opens at the address; one the set lacks closes. Absent, it changes nothing. A page that cannot open is logged and does not refuse the resync.
   **`browserLevels` is how loud each is** (v0.4.46 row 45): `browserId` → `{ gainDb?, muted }`, the page's own level (§16.8). It goes with `browserPages`: a page it does not name is at 0 dB and open, and a page that opens has its level from its first sound.
   **`browserSeeThrough` is which are without their background** (v0.4.46 row 88): their `browserId`s. It goes with `browserPages`: a page it does not name has its background.
   **`addedItems` is the running order's added items** (v0.4.46 row 30): `[{ id, of, sceneRef }]`, `of` the package's item it is another airing of, else the scene alone. The whole set, on `show.resync` and on a `show.load` that has any, and it applies after the package lands and before the View does. An item left out goes, unless it is on the View, on the Preview or leaving the View. Absent, it changes nothing.
   **`sceneGraphics` is the graphics given to items** (v0.4.46 row 34): `[{ itemId, templateId, fields, seconds }]`, the whole set, wherever `addedItems` is carried and right after it. One from a template the package lacks is left out and logged; one for an item it lacks is never drawn. Absent, it changes nothing.
   **`addedMedia` is the files put into the running show** (v0.4.46 row 36): `[{ id, file, kind }]`, `kind` `video` \| `image` \| `chart` *(row 70)*, `file` an absolute path on the render node's own Mac. The whole set, wherever `addedItems` is carried and before it: each is a scene, an element and an asset with the one `id`, unless the package declares one of that name. The directive does not wait for a file: how far each has come is told by `media` (§5.9.3). One left out goes once nothing on a bus shows it. Absent, it changes nothing.
   **`changedScenes` is the scenes that are not as the package has them** (v0.4.46 row 37): `[{ id, elements }]`, each element as a manifest declares one (§6.3), the lowest first. The whole set, wherever `addedItems` is carried, after `addedMedia` is known and before it. One with a package scene's id stands in that scene's place, another id is a scene more, and one the set lacks goes back to the package's, or goes once nothing on a bus shows it. The cameras the scenes have are opened, and the ones no scene has, of the package's as it was written or of these, are closed. A camera opened for a scene on the View is awaited, 5 s at most, before it counts as lost; for any other scene the directive does not wait for it. Absent, it changes nothing.
   **`missingAssets` is the files the package is loaded without** (v0.4.46 row 44): `[assetId]`, as the control plane found it when it loaded the show. In `show.load`, and in a resync, where it counts for a package loaded by that resync and for no other. The render node does not look for them, not even for one that has come back since, and reports no fault for them. A file in `addedMedia` with the id of one of them is that asset where the package shows it, and no scene; its `kind` may be `audio` too, for a sound. Left out again, the asset is missing again.
   **`audioBuses` and `libraryLevels` are the audio as the operator has it** (v0.4.46 row 38): bus → `{ gainDb?, muted }` for every bus a command has set, and item → the library's own level in it (dB). A bus the set lacks stays as it is; `libraryLevels` is the whole set. The render node MUST have the mutes in force before the show's microphone is in its mix, and MUST keep that microphone closed until it knows whether the item on the View has it off. A guest's own levels are re-sent after their `guest.connect`, which makes their buses. **`guestLevels` is each connected guest's mute and levels** (v0.4.46 row 52): guest → `{ muted, letIn, gainDb?, return?: { muted, gainDb? } }`, `letIn` being whether they are in the show (§8.5.1, row 92) and `return` what they hear, for a render node that has the guest already. One it does not have is left out. **The View item's audio** then plays from `viewItemStartFrame`, as its picture does, when the render node loaded the package for this resync or had another item on the View; not when `itemStates` has the item `READY` (stopped), `MISSING` or `ERROR`. Absent, each changes nothing.
   **`inputs` is the devices the operator chose** (v0.4.46 row 39): input (`mic`, `camera:<cameraId>`) → `{ device?, mirror }`, as `input.set` last left each (§16.9b). The whole set, on `show.resync` and on a `show.load` when there is any, and it is in force before a device is opened. Absent, it changes nothing.
   **`webcam` is whether the show is a camera in other programs** (v0.4.46 row 51), as `webcam.set` last left it: `true` or `false`, on `show.resync`. One that is on already goes on as it is. Absent, it changes nothing.
   **`slides` is where the slideshows on the View are** (v0.4.46 row 62): `[{ sceneId?, elementId, assetId? }]`, as the render node's last `slides` frame said, on `show.resync`. A render node that shows such a slideshow goes on as it is; one that does not begins it with that picture, for its whole time, and shows none until it has loaded that picture, 3 s at most. No `assetId`: it was over. Absent, each begins with its first.
   **`clips` is since when each clip on the View plays** (v0.4.46 row 84): `[{ sceneId?, elementId, sinceFrame, frames }]`, as the render node's last `clips` frame said, on `show.resync`. A render node that began one itself goes on with it; another has it where it would have been, picture and sound (§12.8.2). Absent, each is as old as its scene's time on the View.
   **`graphics` and `breaking` are what is up over every scene** (v0.4.46 row 34): `[{ elementId, templateId, fields, z?, seconds? }]`, and `{ headline, subhead?, seconds? }` or `null`. `seconds` is what is left of its time. Each is the whole set: a graphic it lacks comes down, and `null` takes the banner down. One already up is replaced where it is once its text is shaped, so that a resync is not seen on the air. Absent, it changes nothing.
2. Between connecting and receiving `show.resync`, the render node MUST hold its last applied output and MUST NOT apply any later directive.
3. The engine confirms with `appliedStateVersion` carrying the snapshot's `stateVersion`.
4. Directives issued while no render node was connected MUST NOT be replayed. The snapshot, not the backlog, is the recovery mechanism.

   **And the control plane does not accept them** (v0.4.44 row 2). A command that would send the render node a directive while none is connected is refused before it changes anything, `E_ENGINE` with `details.reason: "noRenderNode"`: accepted, its change aired later through the next connection's snapshot, unasked. Exempt are the commands whose belief the next render node is meant to be given: `show.load`, `show.unload`, `show.start`, and the stops (`show.stop`, `item.stop`, `record.stop`, `stream.stop`, `guest.disconnect`, `browser.close`), which must hold while the engine is gone, because a restarted render node is re-sent the starts and connects the control plane believes in. **A directive a connected render node did not take** (its socket backed up past 256 KiB, §5.4.1) is not replayed either: it is counted (`directivesDropped`, §10.1), audited (`render.directiveDropped`), raised (§10.1.2), and the control plane sends that node a fresh `show.resync` as soon as its socket drains, as for a `resyncRequest` (rule 5).
5. On `resyncRequest`, the control plane MUST send a fresh `show.resync` on that connection.

   **A failed re-resync is never silent** (v0.4.8 row 7). If the control plane cannot build or send it, it MUST audit the failure (`resync.requestFailed`, with its cause) and warn. The class of the failure decides the session:
   - **A snapshot that cannot be built** MUST close the connection (WebSocket close code 1011, reason `show.resync request failed`) and hold no registration for it, in rule 1's order. It would not build on the next request either. The render node's reconnect, and rule 1's handshake on it, retry against a clean slate, paced by the render node's backoff.
   - **A send that is refused** (backpressure, or a connection already gone) MUST NOT close the session. The next directive meets the same gap, and its request retries.
   - Each failure is its own audit record. ~~Under a persistent failure the render node's reconnect backoff paces them, never the directive rate.~~ Under a persistent failure, the render node's reconnect backoff paces the records once the connection is torn down. Before that, every request already in flight at the teardown adds its own record, so the extra records are bounded by the requests already in flight. (In a probe, three requests in flight left three records on one connection.) *(§2c, the fresh pass on PR #45: "never the directive rate" overstated.)*
   - A send on a connection that is already closing reports as sent, so that resync is dropped unaudited. Nothing is lost, because the close that follows tears the session down and rule 1's handshake on the reconnect resyncs it. But nothing is recorded either. *(The fresh pass on PR #45.)*

**A restarted engine** (v0.4.9 row 10). When a render connection's
`engineHello` names a new `engineInstanceId` (a new engine process: its take
and its stream are gone, and a resync carries no output state) while the show
is RUNNING with a take or a stream believed on, the control plane re-sends the
`record.start` and `stream.start` it accepted once that engine has applied its
resync, each at a new version under the command's own window, audited
`record.reissued` / `stream.reissued`. The belief does not change. ~~Guest
starts are not re-sent.~~ *(§2c, v0.4.10 row 4.)* Each guest it believes
connected, whatever the show's state, is re-sent its `guest.connect` as
accepted, and `guest.mute` if muted, audited `guest.reissued` (the WHIP URL is
never logged).

*(v0.4.11 row 2.)* From that hello until the re-issue goes out, the re-issue
is **owed**. It is the control plane's, not the connection's: a restarted
engine whose connection drops before its resync is applied is still owed it on
its next connection. What goes out is decided then, from the belief then, so a
stop accepted while it was owed is not undone. Each output owed is claimed
meanwhile (§10.1.3's re-issue claim).

**A restarted control plane** (v0.4.9 row 4; one that restored a journal,
§5.1) sends `show.resync` on a render connection only after that connection's
`engineHello` (§5.9.3), or after 2 s without one, and holds no registration
for it until then. On the first hello after the restart it **adopts** when the
render node reports `showRunning`, the journal's `showState` was `RUNNING`,
and the package path and load generation equal the journal's: what is on air
comes from the hello, the rundown from the journal; a `PLAYING` item not on
the View becomes `DONE`; `stateVersion` = max(the journal's, the hello's
`lastAppliedStateVersion`) + 1; the show is `RUNNING`; and its resync carries
the hello's facts and no `viewItemEnd`; and it raises `controlPlane.restarted`
(info, v0.4.10 row 3), saying what was kept, dropped and corrected. ~~Otherwise
it resyncs as it would any connection, and audits `controlPlane.notAdopted`
with the reason.~~ *(§2c, v0.4.10 row 2: a resync with the control plane's own
state stops a running show.)* Otherwise it audits `controlPlane.notAdopted`
with the reason, and: if the render node runs nothing (case D), resyncs as it
would any connection; if it runs a show this control plane cannot identify
(case C), sends no resync, holds the connection unregistered (the picture
stays), raises `engine.unidentified` and audits `controlPlane.refused`. The
hold lasts until the operator's `show.load` or `show.unload`, which completes
the connection's handshake with the control plane's state and so ends what is
on air (neither leaves the show `RUNNING`), or the admin's `show.adopt
{ force: true }` (§16.1, v0.4.10 row 6), which adopts the held node's show
from its hello and keeps it; while it lasts,
every render connection waits for its hello, and one still running a show is
held again. A control plane with no journal to restore waits the same way for
the hello of the first render node it serves, and holds one that reports
`showRunning`. A saved journal alone never starts a show. ~~While it waits (at most 15 s), a command
other than `system.status`, `show.getState` and a telemetry subscription is
refused `E_FORBIDDEN_STATE` with `details.reason: "recovering"`.~~ (v0.4.12
row 1.) While a control plane whose journal says a show was running waits for
the hello (at most 15 s), a command other than `system.status`,
`show.getState` and a telemetry subscription is refused `E_RECOVERING` (§16),
with `details.reason: "recovering"` as before. The wait without a journal
refuses no command with this code.

### 5.9.5 Quiescence acknowledgement

`show.stop`'s graceful window (Section 16.1) is only meaningful if something signals that outputs actually stopped. That signal is `appliedStateVersion`:

1. ~~The control plane emits `record.stop` / `stream.stop` directives at the stop command's `stateVersion`.~~ The control plane sends `show.stop` as the command's only directive, at its `stateVersion` (§5.9.1). It sends no `record.stop` and no `stream.stop`: the render node stops its own outputs on `show.stop` (Section 16.1, steps 1–2). *(v0.4.8 row 6, §2c: the struck rule put `record.stop`, `stream.stop` and the forwarded `show.stop` at one version, and the stale-version gate (§5.9.6) applies at most the first. With record and stream active the stream stayed on air while the control plane reported it idle; PR #42 established it on the real engine.)*
2. The engine stops the outputs, and only once they are actually stopped sends `appliedStateVersion` for that `stateVersion`. An early acknowledgement defeats the window and is a defect. **The acknowledgement is `show.stop`'s own, and it is the quiesce outcome** *(v0.4.8 row 6)*. `appliedStateVersion` carries no per-output field, so the outcome is binary:
   - **Acknowledged:** every active output stopped. A recording is finalized, with its marker sidecar; a stream is closed. Under `force`, the outputs were abandoned.
   - **Not acknowledged:** a quiesce failed, and the render node withholds the acknowledgement. It still stops the clock, and it holds no output session afterwards.
3. The control plane waits up to 2 seconds, from the send, for the acknowledgement of that exact `stateVersion`. One for a later version does not stand in for it, and neither does a `show.resync`'s: during the wait the control plane's version is the stop's, so a resync sent then (a reconnect, or rule 5 after a gap) carries it, and the resync carries no output state. Arriving in time is a graceful stop, and only then does the control plane mark `recordState` and `streamState` `idle`. ~~Timing out forces the stop and logs the warning named in Section 16.1.~~ Timing out, or having no render node to acknowledge, logs the warning named in Section 16.1, and the control plane **holds** the outputs ~~at their prior state (`recording`, `live`)~~, because it cannot know them. ~~The operator's explicit `record.stop` / `stream.stop` clears the hold.~~ *(§2c, v0.4.8 row 11: a `live` stream's belief becomes `held`, §5.9.5's limbo, at the window's expiry, on the command's path. The recording stays `recording` (§13.2's exception 2). The next fresh report that postdates the expiry corrects `held` by §10.1.4. The operator's `stream.stop`, accepted from `held` (§16), or `record.stop` ends the hold in the belief. The `outputs.held` alert clears only by §10.1.2's clearing rule for it.)* *(v0.4.8 row 6, §2c: the control plane marked the outputs idle whatever the outcome.)*
   - Under `force`, the control plane waits for the same acknowledgement and logs the warning either way.
   - With no active output, `show.stop` is forwarded and not waited on.
   - The wait follows the version bump, so a command accepted on another connection during it takes a later version. It can be answered, and its `stateChange` (§5.4.1) announced, before the stop's.
   - **Clients MUST NOT assume `stateChange` frames arrive in version order across connections** (the user's ruling of 2026-10-14). No other rule is added.
     - Each frame carries its own command's response version (§5.4.1 rule 2), and the snapshot as it stood when the frame was sent.
     - A client that discards a frame below the newest version it has seen can keep stale state until it calls `system.status`.

### 5.9.6 The stale-version gate (normative, new in v0.4.8 row 6)

The render node keeps the `stateVersion` of the last directive it applied successfully: the value it reports in `appliedStateVersion` (§5.9.3), which a resync sets to the snapshot's version (§5.9.4 rule 3). This is the reconnect invariant. A directive issued before the snapshot it was folded into can never be applied after it.

1. Once the connection's resync has applied, a directive whose `stateVersion` is at or below the last applied version is **dropped**: it is not applied and not acknowledged. The gate is checked before the sequence (§5.9.2).
2. A drop never advances the connection's expected `seq`. The next directive therefore meets a sequence gap, and the render node requests a resync (§5.9.2; §5.9.4 rule 5). A drop is never silent, but the resync restores only what the snapshot carries, and the snapshot carries no output state. A dropped `stream.stop` was lost for good.
3. A directive that passes the gate and then fails to apply is not a drop. It advances the expected `seq`, and it is not acknowledged.
4. ~~Therefore the control plane MUST NOT put two directives on one connection at one `stateVersion`, because at most the first applies. A command emits at most one directive, at its own version (§5.9.1).~~ Therefore a command MUST NOT put more than one directive on the wire, because at most the first at a version applies. A command emits at most one directive, at its own version (§5.9.1), and the control plane refuses a command whose handler would emit more, before the bump and before any send.
   - **`show.resync` is outside this rule.** It is not a command's directive. It is the recovery channel (§5.9.4), and the render node applies it ahead of the gate, so the gate never drops it.
   - The control plane stamps a resync with its current version (§5.9.4 rule 1), which can equal the last command's. So a resync can share a connection and a version with that command's directive, and its acknowledgement is not that command's (§5.9.5 item 3).
   - The control plane has exactly two directive emitters: the command dispatcher, at most one directive per command, and the resync path, which sends `show.resync` on a connect and on rule 5's request.
   - *(§2c, 2026-10-14, the fresh pass on PR #43: the struck text forbade what the tree does by design with `show.resync`, and it read as if only the dispatcher sent directives.)*

---

# 6. Subsystem 2 — Media asset pipeline

## 6.1 Responsibilities

The asset pipeline prepares show packages before live load.

It MUST provide:

1. Ingest from source media.
2. Transcode/normalize to house format.
3. Cadence preservation.
4. Loudness normalization.
5. Thumbnail generation.
6. Contact-sheet generation.
7. Alpha/loop validation.
8. Preflight report generation.
9. Asset hashing.
10. Missing-asset detection.
11. Plugin package validation (Section 14).

It MUST NOT:

1. Use variable frame rate output.
2. Use motion interpolation unless asset explicitly declares `cadence: interpolate`.
3. Use VP9/WebM alpha as a live format.
4. Rely on live transcoding during playout.

## 6.2 Normalized video format

All normal video assets MUST be:

| Property | Requirement |
|---|---|
| Resolution | Show resolution, default `1920x1080` |
| Frame rate | House rate, default `30 fps` |
| Frame-rate mode | CFR only |
| Codec | H.264 High Profile |
| Pixel format | `yuv420p` |
| Keyframe interval | ≤ 1 second, i.e. ≤ 30 frames at 30 fps |
| Audio | AAC or PCM, 48 kHz |
| Loudness target | `-16 LUFS` integrated |
| True peak | `-1.5 dBTP` max |
| Container | MP4 or MOV |

Reference FFmpeg shape:

```bash
ffmpeg -i input.mov \
  -vf "scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2,fps=30,format=yuv420p" \
  -c:v libx264 -profile:v high -preset slow -crf 18 \
  -g 30 -keyint_min 30 -sc_threshold 0 \
  -c:a aac -b:a 192k -ar 48000 \
  -af loudnorm=I=-16:TP=-1.5:LRA=11 \
  output.mp4
```

The live engine MAY use hardware decode for H.264. The asset pipeline MAY use CPU encoding; the live path MUST NOT.

## 6.3 Alpha loops

Alpha loops MUST use one of:

| Format | Status |
|---|---|
| ProRes 4444 | Preferred on Apple Silicon |
| HAP Alpha | Preferred when supported by engine |
| PNG sequence | Fallback |
| VP9/WebM alpha | Forbidden live format |

Alpha assets MUST contain a real alpha channel. Preflight MUST fail if alpha is absent.

## 6.4 Audio assets

Audio assets MUST be:

| Property | Requirement |
|---|---|
| Sample rate | 48 kHz |
| Bit depth | 16-bit PCM minimum, 24-bit preferred |
| Channels | mono or stereo |
| Loudness | normalized to show target |
| Soundboard assets | fully preloadable into RAM |

## 6.5 Graphics and fonts

Graphics MUST be template-driven.

Required template classes:

1. Lower-third headline.
2. Lower-third name/location.
3. Breaking banner.
4. Ticker.
5. Clock.

Text requirements:

| Requirement | Mandatory |
|---|---|
| Unicode | yes |
| UTF-8 | yes |
| RTL scripts | yes |
| Multilingual fields | yes |
| Font packaging | yes |
| Ticker GPU texture scroll | yes |
| Per-frame full text relayout | forbidden except content change |

A graphic's text MUST be shown whole (v0.4.46 row 46). Its letters are as large as its box allows for the lines typed; when the words wrap to more lines than that, all of them are made smaller, as little as shows the last word inside the box, and never below 6 pixels. A ticker is one line as wide as its text and is not made smaller.

Ticker rendering MUST scroll by texture offset or equivalent GPU method. It MUST NOT re-layout the whole ticker string every frame unless ticker content changes.

*(v0.4.46 row 71)* A ticker's items are on a belt that goes by behind its box, each a picture of its own, made before it is seen and let go when it has gone by: no length of a line and no number of them is too much for the card. In a row, each frame MUST be the last one moved by the ticker's speed, in whole pixels, whatever is taken on the View under it. A list that changes is taken up behind what is on: what a viewer is reading MUST NOT move or go, unless the operator took it out, and then the ticker begins anew at once. A line that was not there before comes next. A line that reads from the right goes by to the right when most of them do. One at a time (`way: "flip"`), a line stands for five seconds, a longer one until it has gone by, and the next pushes it up. A `breaking` line has a red word before it.

## 6.6 Preflight

`preflight(show_package)` MUST be runnable locally and in CI.

It MUST produce:

```text
preflight_report.json
contact_sheet.jpg
thumbnails/*.jpg
```

It MUST validate:

1. Manifest JSON schema validity.
2. Manifest semantic validity.
3. Existence of every referenced asset. *(v0.4.46 row 44: each that is not there is named in `missing`, and `canOpen` says whether the show can be opened without them, §19.2.)*
4. SHA-256 match when provided.
5. First and last frame decode for every video/alpha asset.
6. Loop duration matches `loop.periodFrames`.
7. Constant frame rate.
8. Correct resolution.
9. Correct house frame rate.
10. Correct cadence pattern.
11. Audio sample rate.
12. Integrated loudness.
13. True peak.
14. Alpha presence for alpha assets.
15. Font availability for templates.
16. Template field completeness.
17. Fallback asset existence and decodability.
18. No forbidden formats.
19. No VFR assets.
20. No missing control binding command.
21. Effective loop metadata present for every `videoLoop` element (see Section 12).
22. Loop budget math (see Section 12 and AC-21).
23. Scene-reference integrity: every `sceneRef` resolves to a declared scene; every `pluginId` resolves to a declared plugin; every group `children` entry resolves within the scene.
24. Scene graph is a DAG: no circular sub-scene references.
25. Automation rules pass cycle detection (Section 13).
26. Plugin sandbox validation (Section 14).
27. **No contradictory Items** (Section 17.5): no Item carries a field belonging to a `kind` other than its own.
28. **Package resource demand** (Section 12.11): `vramDemandMib` and `audioDemandMib` computed and reported.
29. **No loop period beyond Section 12.4's absolute cap.**
30. **Input binding integrity** (new in v0.4.1): every `control.bindings[]` entry with a `trigger` maps one physical intent to one Section 16 command (`action` + `payload`). A binding whose `action` is not a registered Section 16 command (deprecated Assumption 17 aliases resolve first), whose `payload` is missing a key required by that command's Section 16 schema, whose trigger lacks a known kind or a non-empty key, or whose trigger identically shadows another binding's trigger fails preflight (`E_PREFLIGHT_FAILED`), naming the binding `id`. *[Narrowed 2026-09-13 from "fails that command's Section 16 schema": preflight is a fast structural check over required keys; full schema validation happens at dispatch on the bus.]* A missing trigger is allowed: the intent is API-only and the deck generator skips it.

Preflight MUST fail on seeded:

1. Missing asset.
2. VFR clip.
3. Incorrect resolution.
4. Broken loop period.
5. Missing fallback asset.
6. Loudness out of tolerance.
7. Invalid manifest field.
8. Circular sub-scene reference.
9. Self-triggering automation rule.
10. Plugin failing sandbox validation.

Preflight result MUST be machine-readable.

## 6.7 v0.2 → v0.3 migration rules

The migration from v0.2 to v0.3 MUST be mechanical and preflight-verified, performed by the `nbe-migrate` CLI:

1. A v0.2 `Segment` becomes a v0.3 `Sequence` (e.g., `SEQ_A`).
2. A v0.2 `Subsegment` becomes a v0.3 `Item` referencing a generated `Scene`.
3. A v0.2 `LayerStack` becomes a v0.3 `Scene` (e.g., `SCN_A1`).
4. A v0.2 `Layer` becomes a v0.3 `Element`, preserving the `id`.
5. Preflight MUST verify that a v0.2 package run through `nbe-migrate` produces a valid v0.3 package with identical visual and audio output.

Preflight in a v0.3 engine rejects v0.2 manifests (Assumption 18).

---

# 7. Subsystem 3 — Playout/compositor engine

## 7.1 Implementation constraints

The render node MUST be implemented in Rust.

It MUST use `wgpu` for GPU compositing.

Backend targets:

| Platform | Backend |
|---|---|
| macOS | Metal via `wgpu` |
| Linux | Vulkan via `wgpu` |
| Windows | DX12 via `wgpu`, future |
| Browser | WebGPU, future |

The render node MUST NOT:

1. Use OBS as the core compositor.
2. Use CPU x264 for live encoding.
3. Use screen/app mirroring as an ingest method.
4. Depend on the public internet for local playout.

## 7.2 Render model

The compositor MUST use a GPU scene graph.

Per frame:

```text
1. Read master clock frame number.
2. Resolve VIEW item/scene and PREVIEW item/scene.
3. Resolve scene elements (including extensions and sub-scenes).
4. For each visible element:
   a. obtain source texture,
   b. apply transform/crop/opacity/effects,
   c. assign z-order.
5. Composite elements from low z to high z (M/E level).
6. Apply transition interpolation if a transition is running.
7. Composite overlay (DSK) level.
8. Render VIEW target.
9. Render PREVIEW target.
10. Submit frames to display/encoder.
11. Emit telemetry.
```

The compositor MUST be frame-deterministic for a given master-clock frame and show state.

## 7.3 Element kinds

The engine MUST support the following element kinds:

| Kind | Source |
|---|---|
| `videoLoop` | looping normal or alpha video |
| `clip` | one-shot video |
| `camera` | local camera/capture device |
| `guest` | WHIP/WebRTC remote guest |
| `browser` | a real web page, by its `browserId` *(v0.4.46 row 28)*; `url`, if given, is the address the board offers to start from; `screen:` makes it a window, an app or a screen of this Mac *(row 50, §16.9a)* |
| `slideshow` | pictures of the show, one after the other *(v0.4.46 row 62, §7.17)* |
| `card` | words in a frame *(v0.4.46 row 69, §7.19)* |
| `chart` | a file of numbers, as lines *(v0.4.46 row 70, §7.20)* |
| `graphic` | template-generated graphic |
| `ticker` | scrolling ticker |
| `clock` | wall clock or show clock |
| `sceneRef` | sub-scene reference (Section 7.7) |
| `group` | named collection of elements (Section 7.6) |
| `plugin` | WASM/WGSL plugin element (Section 14) |

## 7.4 Element identity and state model

Elements have persistent identity across scenes. The same element `id` in two scenes is the same element.

Element state comprises:

```text
transform (x, y, w, h, crop)
opacity
visibility
effect parameters
audio parameters (bus, gainDb, muted)
```

Persistent identity is what makes Move-class transitions possible (Section 7.9).

**How an element comes and goes** (normative, new in v0.4.46 row 65).

1. An element's `entrance` is `{ kind, durationFrames }`: `cut`, `fade`, `slide` or `grow`, over 1 to 600 frames; a `cut` needs no length. It leaves the same way backwards, in the same time. One that says nothing fades for 0.3 s of the house rate; `enterAnimation.durationFrames` and `exitAnimation.durationFrames`, where a show has them, are its two lengths then.
2. It is drawn whenever an element that was not seen in a scene is, and the reverse, while that scene stays on its monitor: by its visibility (§16.5), by what is in the scene (§16.4a), by an undo of either, and when a file that was not ready is. What stands behind the change does not wait for it: `show.getState`, and the sound, have the new state at once.
3. A `slide` is over the edge of the frame that is nearest to what is seen of the element; of edges as near, the right one first. `grow` is out of the middle of what is seen of it. An element whose box is fixed (§16.5) does not grow: it fades.
4. An element that was taken out of its scene is drawn until it has left, under everything it was under. Its camera runs until then; one that stands when the show's clock does is closed at once. A file that was found for a missing one (§16.4a #11) and is taken back leaves so too, everywhere it is shown: its element is without a picture from then on, whatever the render node still holds of it.
5. A group comes and goes as one thing, by what is seen of what is in it. What comes with its group has no way of its own.
6. What has another box, crop or opacity gets there in `overFrames` (§16.5), or at once.
7. A take neither waits for what is on its way nor stops it. A load, a resync and a clock that stops leave nothing on its way: everything is where it is to be.

## 7.5 Scenes

A scene is a named, reusable visual composition: an element list plus per-element state plus optional audio state.

Scenes are declared top-level in the manifest and referenced by rundown items. A scene is self-contained.

## 7.6 Groups

An element of kind `group` names a collection of sibling elements (`children`). Group operations (move, toggle, opacity) apply to all children as one. Groups are scene-local.

*As built (v0.4.46 row 60):*

1. A group's children are drawn together, the lowest first, into a picture of the whole frame with nothing behind them; that picture is then drawn where the group is, at the group's opacity. So a child's box is a part of its group's box, and a group at half opacity shows none of its children through another.
2. A child is drawn in its group and nowhere else. It has the group's place among the scene's elements; its own `z` orders it among the group's children.
3. A group may be a child of another group. A child is in one group, and no group is in itself, at any depth: preflight and the load refuse either (§19.2.2).
4. `transform.crop`, `chromaKey` and `effects` *(row 66)* on a group, or on a sub-scene, are of that one picture: a part of it is shown, or a colour is taken out of all of it.

## 7.7 Sub-scenes

A scene may be referenced as an element inside another scene (`kind: "sceneRef"`), rendered once to a texture and reused N times.

Rules:

1. Recursion depth cap: 4.
2. Scenes form a directed acyclic graph. Preflight MUST reject circular references.
3. A sub-scene renders to its texture at the show resolution unless the element transform declares otherwise.
4. *(v0.4.46 row 60)* A scene, and an overlay, MUST have at most eight sub-scenes and groups in it, counting those in its sub-scenes, once for each time they are shown: each is a picture of the whole frame, held and drawn before it is used. Preflight MUST reject more.

~~Sub-scenes are strictly visual pre-compositions. Audio elements declared inside a sub-scene's element list MUST be ignored by the audio engine. If a sub-scene requires audio, it MUST be declared as a discrete audio element in the parent scene, or the sub-scene must be promoted to a full Scene reference on the time axis.~~ *(v0.4.46 row 60: a clip that is seen and not heard is a fault to whoever runs the show.)* **What a sub-scene shows is heard as it is in a scene of its own** (§8.7): its clips, its loops with sound, its guests and its web pages play on their buses while the scene it is in is on air. What the scene itself plays, or one of its sub-scenes does, MUST NOT be played a second time for a sub-scene that shows it too.

*(row 60)* A sub-scene is shown as it is now: a change of an element in it, or of what is in it (§16.4a), is seen wherever it is shown, and counts as a change of what is on air wherever that is. A `move` (§7.9) pairs a sub-scene with one of the same scene, and a group with the group of the same `id`; each moves as one picture.

## 7.8 Scene extension

The v0.2 layer-stack merge capability is preserved in scene terms. A scene MAY declare a base scene:

```json
{
  "id": "SCN_B2",
  "base": "SCN_B",
  "mergeMode": "inherit"
}
```

Merge modes:

| Mode | Behavior |
|---|---|
| `inherit` | Extending scene's elements merge over the base scene's elements. |
| `replace` | Extending scene's element list replaces the base scene's. |
| `merge` | Explicit merge by element ID. |

Merge rule for `inherit` and `merge`:

1. Start with base scene elements.
2. Replace any base element with the same `id` if present in the extending scene.
3. Append extending-only elements.
4. Sort final list by ascending `z`.
5. Apply visibility.

## 7.9 Transitions and the state-diff engine

A transition is an interpolation between two element-state maps keyed by element ID.

Given the outgoing scene state and the incoming scene state:

- Elements present in both: tween their properties (position, size, opacity, effect parameters).
- Elements only incoming: enter animation.
- Elements only outgoing: exit animation.

Named transition kinds are parameterizations of this engine:

| Kind | Definition |
|---|---|
| `cut` | zero-duration tween |
| `mix` | whole-frame opacity tween over `durationFrames` |
| `wipe` | mask tween: a hard edge crossing the frame in the take's `direction` (`right`, `left`, `down`, `up`), the incoming item whole behind it (as built, v0.4.43 row 1); *or the edge of a `shape`, or of a picture, as soft as `softness` says (v0.4.46 row 61, below)* |
| `sting` | alpha overlay + audio with a defined cut point: a clip of the package (`stingAssetId`) played once full frame over the View from the take, the View cutting under it to the incoming item at `cutPointFrame` (as built, v0.4.43 row 2) |
| `move` | transform tweens on shared elements: pairs by element id, then by source; the rest fades (as built, v0.4.46 row 18) |
| `slide` | both scenes whole, travelling in the take's `direction`: the incoming in from the edge behind, pushing the outgoing out ahead, joined at the edge, on the take's easing (as built, v0.4.46 row 20) |
| `swipe` | the incoming scene whole, travelling in over the outgoing scene, which stays where it is (as built, v0.4.46 row 20) |
| `dip` | whole-frame opacity tween through a colour (`color`, black by default): the outgoing scene to the colour over the first half, the incoming scene up from it over the second (as built, v0.4.46 row 20) |
| `dve` | transform tween on a single featured element (e.g., PiP spring-to-fullscreen) |

Easings: `linear`, `easeIn`, `easeOut`, `easeInOut`, `cubicBezier`, `spring`. Per-element duration, delay, stagger, and path.

v1 MUST support `cut` and `mix` (Section 20). The remaining kinds are schema-supported and post-MVP.

*(v0.4.46 row 61)* **What a scene has nothing in is black, in a transition as on the air.** In a `mix`, a `wipe`, a `swipe` and a `dip` the incoming scene is one picture of the whole frame, on black: the outgoing scene MUST NOT be seen through it but by the transition itself, so that the last frame of the transition and the first after it are the same.

*(v0.4.46 row 61)* **A wipe's shape** says when each point of the frame gives way, from 0 at the first frame to 1 at the last. `direction` turns it:

| `shape` | `right` | `left` | `down` | `up` |
|---|---|---|---|---|
| `edge` (the default) | from the left edge | from the right | from the top | from the bottom |
| `diagonal` | from the top left corner | from the bottom right | from the top right | from the bottom left |
| `circle` | a circle opens from the middle to the corners | one closes from the corners | as `right` | as `left` |
| `clock` | a hand from twelve, clockwise | the other way round | as `right` | as `left` |
| `doors` | open from the middle to the sides | close from the sides | open from the middle up and down | close from the top and the bottom |
| `blinds` | eight slats, each as `edge` | the same | the same | the same |

`matteAssetId` names an `image` of the package, or a picture put into the show (§16.4a), that the wipe goes by in place of a shape, stretched over the frame: a point gives way at its brightness (`right`, `down`: the dark parts first; `left`, `up`: the light ones). When that picture is not in the show the wipe goes by its `shape`. `softness`, 0 to 1, is the width of the edge as a part of the whole way: 0, the default, is hard; at any softness the first frame has nothing of the incoming scene and the last has all of it.

The state diff MUST be precomputable at arm time, so the take-latency guarantee holds for arbitrarily complex moves.

Transitions MUST be quantized to master-clock frame boundaries.

Default crossfade duration:

```text
15 frames at 30 fps = 0.5 seconds
```

Transition presets are named, reusable transition configurations bindable to hotkeys (manifest `transitions` array).

### 7.9.1 Take latency (normative)

For a command accepted on localhost:

```text
takeLatency = firstVisibleViewChangeFrame - commandAcceptedFrame
```

For `cut`:

```text
takeLatency <= 2 frames
```

For `mix`:

```text
first mixed frame MUST appear by commandAcceptedFrame + 1
full mix completion MUST occur by durationFrames + 1
```

This applies to the local VIEW compositor output, not to downstream stream latency. See AC-17.

## 7.10 Overlay level (DSK)

Composition order:

```text
View = overlay(transition(sceneA, sceneB))
```

Overlay elements (ticker, logo bug, breaking banner, clock) live on the overlay level, composited after the transition. They persist across scene transitions.

Overlays have independent `overlay.show` / `overlay.hide` commands with their own enter/exit animations.

**Overlays animate linearly, with no delay** (normative, v0.4.19 row 1).
- An overlay's enter and exit are linear alpha ramps over the animation's `durationFrames` (one frame when none is declared). The render node reads nothing else.
- The schema's `Animation` still permits `easeIn`, `easeOut`, `easeInOut`, `cubicBezier` and `spring`, and `delayFrames`, for when they are drawn.
- Until then, an overlay animation that declares another easing, or a nonzero `delayFrames`, is a preflight **warning** (`overlayEasing`, `overlayDelay`): it will be drawn linear and undelayed.
- Why: the schema and the implementation disagreed silently (the v0.5 outline's §1 item 5). Narrowing the schema would break packages that may yet be drawn as written, and implementing six easings is feature work. Stating it, and warning, is the honest middle.
- Scene transitions are unaffected: AC-23's move honours its declared easing.

**Overlays composite on the View only** (normative, v0.4.17 row 1).
- The overlay level is drawn on the View bus.
- The Preview bus shows its scene and no overlay.
- An overlay on air is on air on the View, whatever the Preview holds.

Why:
- The overlay level is the program's downstream keyer. The Preview is where the next scene is checked, not a second program.
- An overlay drawn on both buses would show the operator the same graphic twice and hide nothing they need to see.
- It is what the tree has done since Prompt 07 (`render.rs`'s overlay pass runs for `Bus::View` alone). Until v0.4.17 the spec was silent, and the silence was load-bearing (the v0.5 outline's §1 item 3).

**A take never disturbs an overlay (normative, new in v0.4.3).** "Persist across
scene transitions" above is stated for the scene change; this makes the stronger
guarantee the engine already provides, because the weaker reading permits a
visible artefact the implementation does not produce:

1. An overlay on air before a take is **pixel-identical** after it. A take
   changes the scene level; the overlay level is not redrawn, re-keyed, or
   re-composited on account of it.
2. A take **MUST NOT re-key an animation in flight**. An overlay mid-enter when
   a take lands continues on its original master-clock timeline and completes on
   the frame it would have completed on had no take occurred. `anim_start` and
   duration are untouched by the take path.

Guarded by `overlay_persists_across_take` and `animation_immune_to_take`
(`crates/nbe-engine/tests/prompt07_overlay.rs`), the second by pixel comparison
against a reference engine that received no take.

## 7.11 Chroma key

The chroma key effect MUST be GPU-shader-based.

Parameters:

| Parameter | Range | Default |
|---|---:|---:|
| `enabled` | bool | true |
| `color` | green/blue/custom | green |
| `customColorHex` | `#RRGGBB` | n/a |
| `tolerance` | 0.0–1.0 | 0.30 |
| `softness` | 0.0–1.0 | 0.20 |
| `spillSuppression` | 0.0–1.0 | 0.50 |
| `edgeFeather` | 0.0–1.0 | 0.10 |

The keyer MUST support a garbage matte.

Chroma key MUST run in real time at 1080p30 on Tier-1 hardware.

*(v0.4.46 row 57)* How this build takes a colour out, of a camera, a guest, a
web page, a screen share, a video or a still, declared or by `element.set`
(§16.5):

1. **A wall is told by its hue, whatever the light on it.** The colour of a
   pixel is measured without its brightness (BT.709), and against the wall's
   as it is at that brightness: a wall has less colour in the shade. Under a
   third of the light everything looks alike, and more and more is kept.
2. **Black, white and grey have no hue.** A `customColorHex` of one of them is
   taken out by its brightness instead, a luma key: what is about as bright
   and has no colour either. A `customColorHex` without a `color` is `custom`.
3. **`tolerance`** is how far from the wall's colour something may be and be
   gone, **`softness`** how wide the way is from gone to kept, and
   **`edgeFeather`** softens the edge by its neighbours, up to 4 pixels of the
   picture. **`spillSuppression`** takes the wall's colour out of what is kept.
4. **The garbage matte** is `garbageMatte: { x, y, w, h }`, in parts of the
   picture: what is outside it is gone, whatever its colour.
5. A picture with nothing taken out of it costs what it did.

## 7.12 DVE and PiP

The architecture MUST support DVE transforms.

v1 MVP only requires static PiP guest placement and cut between PiP/full layouts.

Normalized transform space:

```text
x: 0.0 = left
y: 0.0 = top
w: 1.0 = full canvas width
h: 1.0 = full canvas height
```

Example PiP:

```json
{
  "x": 0.66,
  "y": 0.05,
  "w": 0.30,
  "h": 0.30
}
```

## 7.13 Frame budget

For 1080p30:

```text
frame deadline = 33.333 ms
```

A frame is dropped if VIEW output is not submitted by its deadline.

Target budget on Tier-1:

| Stage | Target |
|---|---:|
| state resolution | < 1 ms |
| element graph eval | < 2 ms |
| GPU render | < 8 ms |
| encode submission | < 2 ms |
| OS/driver slack | remainder |

The engine MUST NOT block the render loop on:

1. control-plane WebSocket I/O,
2. thumbnail generation,
3. RSS fetch,
4. non-critical disk writes,
5. telemetry flush.

## 7.14 Fallback slate

The show manifest MUST define `fallbackAssetId`.

The fallback asset MUST be resident in memory/VRAM after show load.

On segment failure, the engine MUST cut to fallback slate no later than one frame after the failure deadline.

Fallback triggers:

1. Missing live asset.
2. Decode failure.
3. Camera device loss.
4. Guest source loss while live.
5. GPU render fault.
6. Watchdog miss.
7. Unrecoverable state error.

Fallback MUST be automatic and MUST NOT require operator action.

**The slate interrupts a show only when there is nothing else to show
(normative, new in v0.4.46, row 73).** Each automatic trigger waits until the
viewers would otherwise see a picture that has stopped: 3 s for a View that has
all but stopped (§10.3) and for a camera or a guest that fills the frame
(§11.5.3). Until then the last picture stays. A View that could not be drawn
goes to the slate at once, for there is no picture; the render node MUST try to
draw it again by itself, 30 frames later, and after twice as many each time it
fails, up to 900.

**The operator's slate comes off as it went on (normative, new in v0.4.46, row
73).** `view.fallback` with `on: false` takes it off. The item on air stays the
View's item under any slate and goes on by the master clock, so it is there as
it was. It takes off the operator's slate and a failed render's; never the
watchdog's or a lost source's, which go when their cause does. It is refused
with `E_FORBIDDEN_STATE` when the item on air is `MISSING` or `ERROR`: there is
nothing under the slate to go back to.

**Who holds it (normative, new in v0.4.46, row 73).** While it is up the §10.1
tick says why in `fallbackBy`, one or more of: `held` (the operator, or the file
of the item on air is gone), `late` (the watchdog), `draw` (the View could not
be drawn), `live:<source>` (that camera or guest is lost). The render node MUST
report a change of the slate at once, not at its next periodic report.

**The fallback slate composites above the overlay level (normative, new in v0.4.3).**
A fallback cut MUST cover the whole View — ticker, logo bug, breaking banner and
clock included. An operator seeing the slate is seeing that the show is off air,
and an overlay drawn on top of it would contradict that at exactly the moment
the contradiction is most expensive.

The rule binds the **View bus only**: Preview composites normally while the View
shows the slate, which is what lets an operator rebuild the next item while the
slate is up.

Recovery restores the pre-fallback on-air set exactly, and does so **because the
fallback path never mutates that set** — it substitutes what is drawn, not what
is on air. Overlay alpha is a pure function of the master clock, so an animation
that was in flight when the slate came up resumes at the position the clock says
it should occupy, not the position it held when it was interrupted.

Guarded by `fallback_covers_overlays` (`crates/nbe-engine/tests/prompt07_overlay.rs`);
`render.rs`'s `show_fallback` gates the entire scene-plus-overlay branch, and
forcing that gate to `false` fails the test.

## 7.16 Fade to black (normative, new in v0.4.20)

`view.ftb { on, durationFrames? }` fades the whole View to black (`on: true`), or back (`on: false`), mirroring a hardware fade-to-black.

**The View's last stage.** The black composites above the scene, the transition, the overlay level, the graphics and the fallback slate (§7.14). A View faded to black shows black whatever is under it, the slate included, because the operator's intent to go black is the latest stage of the program. The Preview is untouched.

**The ramp.**
- The black's level ramps linearly over `durationFrames` master frames (30 when absent; 1 to 600), from the level the View shows when the command applies.
- So a fade reversed midway turns back from where it was, with no jump.
- At the end the View is fully black, or fully clear.

**What lifts it.** Only `view.ftb { on: false }`, or a load or unload of the show. A take does not: the item changes underneath and stays black.

**Across a resync.** The control plane holds `ftbActive`. The resync snapshot carries it (§5.9.4), and the journal keeps it. A resynced render node lands at the faded state at once, with no ramp.

**Outputs.** The recording and the stream are the View's, so they fade with it.

Why: the fallback slate already composites above the overlay level (§7.14). A fade to black is the same topology with a ramp, and its absence beside a built fallback was conspicuous (the v0.5 outline's §3a).

---

## 7.17 Slideshows (normative, new in v0.4.46 row 62)

An element of kind `slideshow` shows pictures of the show, `image` assets, one after the other in its one box. `slides` says which, and how it goes:

| Field | Meaning | Unless said |
|---|---|---|
| `assetIds` | the pictures in their order, 1 to 100, each once | required |
| `seconds` | how long each is there, 0.5 to 3600 | 5 |
| `change` | how the next one comes: `cut`, `mix`, or `slide`, which pushes the other out from the right, and from the left on the way back | `mix` |
| `changeSeconds` | how long that takes, 0 to 10, within the next one's own time | 0.5 |
| `loop` | after the last one the first again | true |
| `hideWhenDone` | with no `loop`, nothing after the last one, which goes as the next one would have come | false |
| `byHand` | it goes on only by `slides.step` | false |
| `fill` | a picture of another shape fills the box, cut off at the edges, and is not shown whole in the middle of it | false |

1. **It is one element.** Its box, its opacity, its place in the scene and whether it is seen are §7.4's, and it moves (§7.9) as a whole. A picture never shows outside the box. `transform.crop` and `chromaKey` are not for it.
2. **A mix is of the two pictures and nothing else.** Where both have no transparency, what is behind the box is never seen through them; where one is not, beside a picture of another shape, it comes or goes as that picture does.
3. **Each showing begins with the first picture,** at the first frame of its scene on a bus, with no change into it. On the View it begins with the picture the operator last chose by hand for it in the Preview, when it comes from there.
4. **It goes by its pictures, not by how many have been.** One put in front of the one that is there, taken out from behind it, or moved, leaves that one where it is for the rest of its time. Taken out itself, the one that has its place is there at once. A picture that is still loading, that failed or that the show is without is passed over; with none there yet, it begins when the first is.
5. **It is on the show's clock** (§12.1): each picture's time is counted in frames of the house rate, and frames that were not drawn count.
6. **Which picture is there is no part of the show's state.** The render node says it (`slides`, §5.9.3), `show.getState` hands it on, and a resync brings it to a render node that starts anew (§5.9.4). No rule can name it (§13.4.1).

## 7.18 How a picture looks (normative, new in v0.4.46 row 66)

`effects` on an element is about its picture and not about where it is. Each is a number, and at 0, or not named, it does nothing:

| Field | From, to | What it does |
|---|---|---|
| `brightness` | -1, 1 | darker or lighter between black and white, which both stay: each colour to the power `2^-brightness` |
| `contrast` | -1, 1 | what is darker than the middle and what is lighter further apart, or nearer: `2^contrast` times as far from it |
| `saturation` | -1, 1 | from black and white to twice as full |
| `warmth` | -1, 1 | from colder to warmer; white has as much light as before |
| `sharpness` | 0, 1 | what is brighter than what is round it is more so, and the other way about |
| `blur` | 0, 1 | how far the picture runs into itself, at 1 a quarter of the shorter side of its box each way |
| `corners` | 0, 1 | how round the corners of its box are, at 1 half its shorter side: a square is a circle |

1. **The order is fixed:** the chroma key (§7.11), sharpness, the colours in the order of the table, blur, corners, then `opacity`. So a wall is told as the camera has it, and round corners are sharp on a blurred picture.
2. **A blur ends at the edge of the box.** Nothing of the picture is outside it, and nothing from behind it is inside.
3. **What is to be blurred MUST NOT be shown as it is.** A render node that cannot blur it in a frame leaves it out of that frame. And each effect is changed by itself: a change to one, in this scene or in every scene, leaves a scene's `blur` as it is, written or made by hand.
4. On a group and on a sub-scene (§7.6) they are of that one picture. A `graphic`, a `ticker` and a `clock` have none, and a slideshow shows its pictures as they are: preflight warns (§19.2.2), and `element.set` refuses it.
5. They go with the element from one place to the next: in a Move (§7.9) and in a change with `overFrames` (§16.5), each number a part of the way.

## 7.19 A frame (normative, new in v0.4.46 row 69)

`frame` on an element puts its picture in a box with an edge, a ground and words of its own: over a shoulder, two people beside one another with their names, or the whole screen. An element of kind `card` is words in a frame and no picture; while it has no words it is not seen, whatever its frame is. What is not named is not there:

| Field | What | Default |
|---|---|---|
| `color`, `width` | the edge, and how wide it is: at 1, 0.02 of the frame's height | `#ffffff`, 0 |
| `corners` | how round the box is, at 1 half its shorter side | 0 |
| `panel`, `opacity` | the ground, and how much of it there is | `#0b0e13`, 0 |
| `accent` | the band that the heading is on; `null`: it is on the ground | `null` |
| `shadow` | how far its shadow reaches, 0 to 1 | 0 |
| `heading`, `text` | its words, at most 160 and 800 characters | none |
| `whole` | all of the picture is seen; else it fills its place | `false` |
| `font` | `house` or `show` (assumption 11) | `house` |

1. **What is where follows from the box and from what is in it.** The words are under the picture, and beside it when there is a `text` and the inside of the box is more than 1.45 times as wide as it is high. The picture always keeps some of the box, and words that are too many for their place are made smaller. The author gives the box and the words and lays nothing out, so the same element is in place over a shoulder and over the whole screen. No word lies in the lowest 0.08 of the frame, where a ticker goes; what the words are on goes on to the box's own foot.
2. **A picture in a frame keeps its shape.** It fills its place, and what is over is cut off, or with `whole` all of it is seen on the ground. Without a frame it is drawn to its box, as ever.
3. **It goes as one thing.** `opacity`, a fade and a crossfade are of the frame with all that is in it: its ground is not seen through its picture. `effects` (§7.18) and `chromaKey` are of the picture alone.
4. **It moves part by part:** in a Move (§7.9) and in a change with `overFrames` (§16.5) the picture, the band, the words and the edge each go from where they were to where they will be. Words that are broken into the same lines grow or shrink on the way; those that are broken into others come while the old ones go.
5. **Words are shaped before they are seen.** `element.set` has new ones ready before it takes effect, within its limit for text; until they are ready the ones before them stay.
6. Each part is changed by itself, as an effect is: a new heading leaves the colours, and a scene's own heading stays when a colour is changed in every scene.
7. A `graphic`, a `ticker`, a `clock` and a `group` wear none, and a `card` has no picture to colour or to key: preflight warns (§19.2.2), and `element.set` refuses it.

---

## 7.20 A chart (normative, new in v0.4.46 row 70)

An element of kind `chart` shows an asset of kind `chart`: a file of numbers, as lines along the years or along anything else. The render node draws it for the box it is in, so its letters are read in a small box as on the whole screen. `chart` on the element says how:

| Field | What | Default |
|---|---|---|
| `look` | `panels`: each line on an axis of its own, in its own unit; `combined`: all of them on one | `panels` |
| `lines` | the ids of the lines that are shown, in the file's order; `null`: all of them | `null` |

**The file** is a table or a `.json`. Preflight and the render node read it with one reader, so what the one lets through the other shows.

1. **A table** (`.csv`), as a spreadsheet saves one, with commas, semicolons or tabs between its cells: the first column is what the lines go along, every other one is a line, named by its head; `Name (unit)` gives it a unit. A table with one row for each number is read too, when its heads say which column is the line, the case and the value. Lines of words before it, `# title: …`, `# label: …` and `# source: …`, are what the chart says.
2. **A `.json`** has `years` (or `along`, `x`, `dates`), `series: [{ id, label, unit?, axisMin?, axisMax?, values }]`, and, where a line has more than one case, `scenarios: [{ id, label }]` (or `cases`) with each `values` by the case's id; `title`, `onAirLabel` (or `note`) and `sourceLine` (or `source`) are its words. A place with no number is a gap in the line. **A line with `suggestedOnAir` (or `onAir`) `false` is left out where the file is read**: no board offers it and nothing can show it.
3. What the lines go along is numbers, days or names. Numbers and days go up, whichever way the file has them.
4. **A file is from anywhere.** It is a regular file of at most 8 MiB, with at most 8 lines, 3 cases of each, 20,000 places, and in a table 64 columns and 2,000,000 cells; this is counted before room is made for it. A number larger than 10^15 is refused. Preflight says what is wrong with a file in the package (`badChart`, §19.2.2); one that is put into a running show becomes `failed` (§16.4a (8)) and says it on the board.

**What is drawn:**

5. **Its words are not left out.** `label` and `source` stand under it in both looks. Its own title is over it, unless its frame (§7.19) has a heading, which is then the title. No word lies in the lowest 0.08 of the frame, where a ticker goes, nor, when it is over the whole screen, in the highest 0.1, where a clock and a logo are.
6. **An axis is honest.** It has round parts and starts at nothing, unless all the numbers are far from it; `axisMin` and `axisMax` are used when they take in every number. Together, lines of one unit are on that unit's axis; lines of different units are each shown as a percentage of their own highest number in any case, and the chart says so in words. There are never two axes.
7. **A colour belongs to a thing.** It is the line's own in both looks, by its place in the file; where a line has more than one case, a colour in panels is the case's: taking a line out changes no other's colour. Together, the last case is a whole line and the ones before it are broken ones. The colours are told apart by the colour-blind, and there is a second set for a light panel behind it. A legend names them wherever there is more than one.
8. In panels a line's highest point has a dot with where it is, or, when it only rises or only falls, its last point with what it is.
9. **It moves as one thing.** In a Move (§7.9) and in a change with `overFrames` (§16.5) the box, the axes and the lines go from where they were to where they will be, from panels to one chart too: a line of the one look becomes the same line of the other, and one that is only in one of them comes or goes. A chart that was not seen shortly before draws its lines from the left in 1.6 s.
10. `chart` is changed by parts: a new `look` leaves the lines. A `chart` is drawn whole and in its own colours: `transform.crop`, `effects` and `chromaKey` are refused by `element.set`, and preflight warns of a key. `lines` names one at least; an id the file does not have is passed over, and when none is left all are shown.

---

## 7.15 House rate reconciliation (normative, new in v0.4)

A package declares the rate it was authored at (`show.video.frameRate`); an engine runs at a rate of its own. Nothing compared them, so a 25 fps package loaded on a 30 fps engine mapped every non-house-rate asset against the wrong denominator — timed items running short, cadence conversion silently wrong — with no path detecting it.

1. On `show.load`, if the package's declared `show.video.frameRate` differs from the rate the engine is running, the control plane MUST **reject** the load with `E_PREFLIGHT_FAILED` and a message naming both rates. It MUST NOT load the package at the wrong rate and warn.
2. `nbe-preflight` MUST report the package's declared rate in `resources.declaredHouseRate` (§19.2.1) unconditionally, and MUST **warn** rather than fail when it is told a target rate that differs. A package is valid at the rate it declares; whether *this* engine can play it is a different question, and preflight validating a package in isolation cannot answer it. Preflight MUST NOT warn merely because a package declares a rate — that would make every package non-air-ready and teach operators to pass `--allow-warnings` by reflex.
3. The engine MUST log the declared rate and its own rate at load, **whether or not they match** — a match is evidence too, and an operator reading a log after a bad show needs to see that the rates were checked, not infer it from an absence.

The split is the point: **the side that knows both facts is the side that refuses.** Preflight knows the package; only the control plane knows the package *and* the running engine. Putting the refusal in preflight would require telling preflight what machine it is validating for, which changes its contract from "is this package valid" to "is this package valid here" — and that contract belongs to the control plane (§5.1 #1, #4).

# 8. Subsystem 4 — Audio engine

## 8.1 Core requirements

The audio engine MUST run at:

```text
48 kHz
float32 internal processing
```

Audio MUST be synchronized to the master show clock.

The audio graph MUST include these buses:

| Bus | Purpose |
|---|---|
| `mic` | anchor microphone |
| `clip` | clip/subsegment audio |
| `music` | music bed |
| `sfx` | soundboard effects |
| `guest` | remote guest audio |
| `master` | final mix |
| `guestReturn` | per-guest mix-minus return (see 8.6) |
| `ifb` | anchor monitor/talkback (see 8.6) |

## 8.2 Bus controls

Each bus MUST support:

| Control | Range |
|---|---:|
| gain | -60 dB to +12 dB |
| mute | boolean |
| meter | peak + RMS |
| solo | boolean, monitor only (PFL) |

The master bus MUST have:

1. compressor,
2. limiter,
3. loudness-safe output,
4. peak metering.

**The master limiter (normative, new in v0.4.8 row 14).**
- **The ceiling** is the show's `truePeakDbtp` (§6.2's −1.5 dBTP by
  default), in force from `show.load`.
- **It is measured as true peak:** 4× oversampled per ITU-R BS.1770-4.
- **It looks ahead 5 ms, so its gain moves no faster than §8.7.1's 5 ms
  minimum ramp.** §8.7.1 governs the limiter's gain as it governs every
  other.
- It releases with a 100 ms time constant, and it is stereo-linked: one gain
  for both channels.
- **Its lookahead delays program out, the record and the stream alike.** The
  engine reports the delay, and the device-audio build compensates it.
- ~~**Still unbuilt:** the compressor (#1) and loudness-safe output (#3), in
  the unbuilt-MUST register as U6 and U7. Peak metering (#4) folds into U7.~~
  *(§2c, v0.4.28 row 1: peak metering is built, and #3's meter.)*
- **Measured (v0.4.28 row 1):** the program's loudness per BS.1770-4
  (momentary, short-term, integrated) and its true peak, read on what leaves
  the limiter, on the tick. ~~**Still unbuilt:** the compressor (#1, U6) and
  #3's warning and auto-level (U7), as the operator ruled on 2026-12-06.~~
  *(§2c, v0.4.29 row 1: the compressor is built.)*
- **The master compressor (normative, v0.4.29 row 1)** runs before the
  limiter, `gentle` by default, from the show's `audio.compressor` (a
  preset, `gentle`, `medium`, `strong` or `off`, with any parameter
  overridden). ~~**Still unbuilt:** #3's warning and auto-level (U7), as the
  operator ruled on 2026-12-06.~~ *(§2c, v0.4.30 row 1: built.)*
- **The master auto-level and its warning (normative, v0.4.30 row 1):** a
  slow gain (~~±6 dB~~ *(§2c, v0.4.39 row 3: at most +6 dB up and 12 dB
  down)*, 0.5 dB/s, frozen in pauses) toward the show's
  ~~`loudnessTargetLufs`~~ *(§2c, v0.4.39 row 1: loudness target, its
  `loudnessTargetOverrideLufs`, else its `loudnessProfile`'s, else
  streaming-16's −16 labelled as the default, chosen once at `show.load`)*,
  before the compressor, ~~on unless the show's
  `audio.autoLevel` is false~~ *(§2c, v0.4.31 row 1: off unless the show's
  `audio.autoLevel` is true)*; and `audio.loudness` when the program sits
  more than 3 LU over the target for about 10 s.
- **The operator's switch (v0.4.32 row 1):** `audio.dynamics.set` bypasses
  the compressor (settings kept, released without a step) or turns the
  auto-level on or off; the tick says which (`audioCompressor.bypassed`,
  `audioAutoLevel`), and the board shows it.
- **Presets are starting points (v0.4.31 row 1):** the compressor's
  `gentle`, `medium` and `strong` numbers *(and, v0.4.33 row 1, the sound
  types' `voiceSoft`, `voice`, `voiceLoud` and `instruments`)* were chosen,
  not measured or tuned on real sources, and no text may describe them as
  measured or tuned until they are.

## 8.3 Ducking

The music bus MUST support ducking.

Default duck behavior:

| Parameter | Default |
|---|---:|
| depth | -6 dB |
| attack | 10 ms |
| release | 250 ms |
| trigger | manual `audio.duck` ~~or voice-detected mic~~ *(v0.4.46 row 55: under a voice, below)* |

Ducking MUST NOT affect `mic` or `guest` buses unless explicitly configured.

**Under a voice (normative, v0.4.46 row 55).** While somebody on the air
speaks, the music bus and every library sound of 15 s or more go down by
14 dB, or by the depth the operator chose: down within 150 ms, held for 1.2 s
after the last word, back within 1 s. It is on unless the operator turns it off.

1. **Who counts:** the microphone's bus and each connected guest's, each
   listened to by itself, before its fader. After its fader it must be over
   −50 dBFS; muted, or speaking to the guests alone (§8.7.2), it does not count.
2. **What is a voice:** a trained detector sure of it for 50 ms on end, and no
   level alone. Hiss, a fan and keys are none.
3. **What the microphone hears of the show is no voice.** For each voice the
   engine learns how loud it hears what the show plays, over the last 10 s with
   steady sound; a voice is at least 12 dB above that. While nothing plays,
   what was learnt stays.
4. **What does not go down:** shorter library sounds, clips, films, pages and
   every voice.
5. A `audio.duck` by hand (above) goes for the same sounds; the two add up.
6. The detector takes no memory and no lock while the show's sound is made
   (§8.9); the decision is one block old.

## 8.3a How the microphone sounds

*(v0.4.46 row 56.)* The show's microphone (`mic`, §16.9b) MAY be treated before
it is heard anywhere: in the program, in a guest's return, on its meter and by
§8.3's detector. In this order, each only when the operator chose it:

1. **A low cut** at 80 Hz, with any of the others.
2. **`hissOff`**: a trained network takes out what is no voice (20 ms late).
3. **`tone`**: `natural` (none), `clear` (−3 dB at 300 Hz, +4 dB at 4 kHz, +3 dB
   from 9 kHz up) or `warm` (+3 dB below 150 Hz, −2 dB at 400 Hz, +2 dB at
   3.5 kHz).
4. **`even`**: `off`, `gentle` (2:1 over −28 dBFS) or `firm` (4:1 over
   −32 dBFS), with the gain that leaves a voice of −18 dBFS as loud as it was.

With none chosen the samples MUST pass unchanged. A change MUST NOT click or
leave a gap. The numbers are starting points (§8.2's rule for presets).

## 8.4 Soundboard

Soundboard assets MUST be preloaded into RAM at show load.

Trigger latency MUST be under:

```text
20 ms
```

on Tier-1 hardware.

Soundboard playback MUST NOT cause dropped video frames.

## 8.5 Guest audio (inbound)

Guest audio from WHIP/WebRTC MUST pass through:

1. jitter buffer,
2. echo cancellation,
3. noise suppression,
4. automatic gain control,
5. loudness normalization toward house target.

Default jitter buffer:

| Condition | Target |
|---|---:|
| good network | 200 ms |
| variable network | 300–500 ms |
| hard maximum | 1000 ms |

If guest audio fails, the guest element MUST be muted automatically.

### 8.5.1 Backstage

*(v0.4.46 row 92)* A connected guest is **in the show** or **backstage**. Backstage they hear their return (§8.6.2) and can be talked to (§8.6.4), and the render node MUST have their voice in no output and in no other guest's return. Every guest is backstage when they connect.

1. A guest is in the show from the first moment the item on the View shows them: a guest element, in its scene or in one nested in it, that is visible, or the item's own source. It does not matter which command brought that about, and it includes a guest who connects while such an item is on the View.
2. They stay in the show when the View goes on to something else, until `guest.backstage` sends them back or they are disconnected.
3. When a take in the hand is given back (§16.2), or a command is refused by the render node (§5.4), a guest it let in is backstage again.
4. The control plane decides, and says so with the directive of the command that changed it: `letIn`, guest → boolean, beside that directive's own payload. The render node applies it after the directive itself, and not at all when it refuses the directive. A door opens and shuts over 10 ms; one that a mix or a wipe opens, over that transition and at most a second, so that they come in with their picture.
5. Being backstage is not a mute: `guest.mute` and the guest's level are kept as they are.

## 8.6 Guest return, mix-minus, and IFB

### 8.6.1 Guest return requirement

For every connected guest, the engine MUST create a return audio mix.

Guest return MUST be mix-minus:

```text
guestReturn(guestId) = programReturnMix - that guest's own inbound audio
```

The guest MUST NOT receive their own voice from the NBE return path.

This applies even if the guest is muted in program.

### 8.6.2 Default guest return mix

For guest `G`:

```text
guestReturn(G) =
    mic
  + clip
  + music
  + sfx
  + all guest buses except G
  + master insert effects where safe
```

It MUST exclude:

```text
guestBus(G)
```

It SHOULD exclude any effect return that contains `guestBus(G)`.

### 8.6.3 Guest return transport

The guest return mix MUST be sent as the outbound audio track of the guest’s WebRTC session.

Guest return MUST be independent from the master program mix.

Guest return MUST support:

| Control | Requirement |
|---|---|
| gain | -60 dB to +12 dB |
| mute | boolean |
| metering | peak/RMS |
| mode | `programMinusSelf`, `producerMix`, `mute` |

Default mode:

```text
programMinusSelf
```

### 8.6.4 Anchor IFB

An `ifb` bus is defined.

Default anchor IFB mix:

```text
ifb = program mix - anchor mic + talkback
```

If no talkback source exists:

```text
ifb = program mix - anchor mic
```

IFB is intended for anchor monitoring and producer interruption. It is not required in the public program output.

**What this Mac plays** *(v0.4.46 row 38)*: while the show has a microphone, the output device plays the anchor's IFB: the program without the `mic` bus, at the program's own master gains (auto-level, fader, compressor) and through a limiter with the same ceiling and the same delay, so it stays in sync with the picture. The recording, the stream and the guests' returns are not changed. With no microphone the device plays the program. *(Row 50)* An app of this Mac that the show has a window of is left out in the same way, by itself and not its bus: this Mac hears it from the app.

**Talkback** *(v0.4.46 row 11)*: the operator's microphone, talking to one guest or to every guest, privately. While it talks, the mic leaves the program and every guest's return but the talked-to ones, which hear it at full level, even with the mic muted on air (`audio.talkback`, §16.8). Each change ramps over 10 ms. Talk to a guest ends when that guest leaves, when the surface that began it disconnects, and on a resync. A guest's return is still that guest's mix-minus: their own voice never reaches them (AC-18). *(Row 92)* While the operator talks to a guest, the anchor's IFB has that guest at their own level even when they are muted or backstage (§8.5.1): what they answer is heard by the operator alone.

**The library's level in each scene** *(v0.4.46 row 17; sheet 1 A9: "the library itself is an element in the scene by default… with per-scene overrides (e.g. library audio louder in one scene, softer in another, transitioning accordingly)")*: the library (the `sfx` bus: the soundboard's voices and the sounds the show's items play) has one level for every scene, the operator's fader, and each item may set its own (`audio.sceneLevel.set`). A take moves the library to the incoming item's level (its own, or every scene's), fading over the take's transition: a cut moves it in a 10 ms ramp, a mix over the mix's length (at most 10 s). A change to the item on the View is heard now. The fader moved while an item has its own level changes every scene's level, not the one heard. The levels live with the loaded show: every load clears them.

### 8.6.5 Echo prevention

The engine MUST guarantee that a guest’s own audio does not enter their own return path.

If a guest is connected through WHIP/WebRTC:

1. inbound guest audio enters `guestBus(guestId)`,
2. `guestBus(guestId)` may enter program mix,
3. `guestBus(guestId)` MUST NOT enter `guestReturn(guestId)`.

A failure of this rule is an `E_AUDIO` fault.

## 8.7 Audio behavior during transitions

### 8.7.1 Click-free rule

All audio gain changes MUST be click-free.

Minimum ramp:

```text
5 ms
```

Default ramp:

```text
10 ms
```

Maximum default ramp:

```text
50 ms
```

Hard sample-step cuts are forbidden.

### 8.7.2 `view.take` audio behavior

`view.take` payload includes an optional `audio` object (see Section 16).

### 8.7.3 Audio transition modes

| Mode | Behavior |
|---|---|
| `follow` | Follow the item's `audioPolicy` (AFV). |
| `crossfade` | Crossfade outgoing and incoming audio over `audio.durationFrames`. |
| `cut` | Cut audio at boundary, but apply click-free ramp. |
| `mute` | Incoming audio muted; outgoing audio ramped out. |

### 8.7.4 Interaction with `audioPolicy`

When `audio.transition = follow`:

| Item `audioPolicy` | Behavior |
|---|---|
| `clip` | Clip audio is active and crossfaded or ramped according to transition. |
| `bed` | Clip audio is muted; music bed continues. |
| `mute` | Incoming clip audio is muted; outgoing audio ramped out. The show's microphone is off while the item is on the View (v0.4.46 row 38). |

### 8.7.5 Video `mix` default

If video transition is `mix` and no audio override is given, audio MUST crossfade over the same duration.

Crossfade curve:

```text
equal-power crossfade
```

Linear crossfade is allowed, but equal-power is recommended.

### 8.7.6 Video `cut` default

If video transition is `cut`, audio MUST follow `audioPolicy` and MUST apply at least a 5 ms ramp at any start/stop boundary.

### 8.7.7 Live camera and guest audio

For live camera and guest sources:

| Transition | Audio behavior |
|---|---|
| `cut` | 10 ms ramp by default |
| `mix` | crossfade over transition duration |
| `mute` | ramp out and mute |

**The show's microphone** *(v0.4.46 row 38)* is not a source of the item: it is
on the `mic` bus from the show's load to its unload, in every item, until the
operator mutes it (`audio.bus.set`) or an item has it off (§8.11). A take
between items that have it at the same level does not touch it: the voice goes
on through the cut. To an item that has it off, and back, it moves over the
transition's length. It is the first microphone `NBE_MICS` names, whether or
not a scene shows a camera; a further one comes with its camera's scenes, as
the rest of this section says.

**A microphone's own clock** *(v0.4.46 row 41)*. A device counts its samples by
a clock of its own, at a rate of its own. The render node MUST read a
microphone at the show's pace: from the device's rate to 48 kHz with a
band-limited filter, and faster or slower than the device's word by as much as
keeps what is waiting at one length (0.4 % at the most). So a voice stays as
far behind the picture as it began, however long the show runs, and nothing is
skipped or left out to get there. Where a device gives nothing for a moment,
the sound fades out and in over 5 ms. A microphone that nothing on the air had
in it for a while, as a camera's own has between two of its scenes, MUST be
heard from what it gives now: nothing of what was said meanwhile, and no later
than it would have been.

**Before the show starts** *(v0.4.46 row 41)*. While the show's clock stands,
live inputs go on: their levels move as somebody speaks, and a guest who waits
hears the operator, as they will on the air.

**One microphone on two inputs** *(v0.4.46 row 41)*. A device with more inputs
than one is heard as one voice, on both sides: the sum of its first two inputs,
turned down to the level of the louder. A microphone on one input is heard at
its own level, and so is one that a device gives on both.

---

## 8.9 Audio and the master clock (normative, new in v0.3.3)

Section 8.1 requires audio to be synchronized to the master show clock, and
Section 11.5.1 sets the tolerance. This section says how, because the audio
device does not run on the show's clock and cannot be made to.

**There is one clock.** The master show clock (Section 11) is authoritative for
what should be heard, exactly as it is for what should be seen. The audio
device's callback is a *cadence*, not a clock: it asks for N samples whenever
the hardware is ready, at a rate that drifts against every other clock in the
machine.

The mapping is the same discipline Section 12.1 applies to video:

```text
sampleForMasterFrame(F) = (F - t0) * sampleRate / houseFrameRate
```

A clip's audio is read at the sample offset its item's position implies — never
from a playback cursor that advances on its own. A source that has been on air
for `F - t0` frames is heard at exactly that offset, so a video frame and its
audio cannot disagree about where they are.

**Drift is measured, not assumed.** ~~Each callback records the master frame it
was serving.~~ The difference between the samples the device has consumed and the
samples the master clock implies is the drift, and it is reported
(Section 10.1). Correction follows Section 11.5.1: adjust audio presentation, or
drop/hold non-critical frames, within ±1 frame over a 30-minute show. Unbounded
drift is forbidden.

*(As built, v0.4.8 row 15; §2c: the struck sentence described no mechanism,
since a callback serves no master frame.)* Each callback marks the ring frame its
buffer starts on and the instant that frame is heard: cpal's playback instant
plus the output stream's latency, which cpal omits. The audio thread logs which
master samples every pushed block carries, so the drift is the instant a sample
is heard against the master time it belongs to. The audio thread renders ahead
of the master clock by the device's output latency, the ring's fill and the
master limiter's lookahead, so that difference is near zero. A block whose
predicted skew passes **0.5 ms** is re-spaced one sample short or long, end to
end, by 4-point cubic interpolation (a *slip*); past **4 ms** the cursor
re-anchors. The device-referenced skew is held within **±1 ms**. With the null
sink, which no device consumes, `audioDriftMs` stays the render cadence's slip.

**Thread discipline (Section 7.13 applied to audio).** The audio callback runs
on the device's real-time thread, at a higher priority than the render loop and
with a harder deadline: a late video frame is a dropped frame, a late audio
callback is an audible hole. Therefore:

1. The callback MUST NOT allocate, lock, block, or perform I/O.
2. The render loop MUST NOT call into the audio graph, and the audio callback
   MUST NOT call into the renderer. Neither may wait on the other.
3. Control reaches the callback through lock-free structures; meters and
   counters leave the same way.
4. Everything expensive — decode, resampling, soundboard preload — happens at
   load or arm time, on other threads.

## 8.10 Audio faults (normative, new in v0.3.3)

An **underrun** is a callback the engine could not fill in time: the device
asked for samples and the graph had none ready, so the hardware emitted silence
or repeated its buffer. It is the audio equivalent of a dropped frame, and it is
counted the same way (Section 10.1).

| Condition | Meaning | Response |
|---|---|---|
| Underrun | a callback deadline was missed | count it; log the first of each episode |
| Sustained underruns | the audio graph cannot keep up | raise the `E_AUDIO` condition in status (Section 10.4) and log loudly |
| Device loss | the output device disappeared | `E_AUDIO`; attempt reopen with backoff; never block the render loop |

**As built (v0.4.8 row 15).**
- **Underrun:** with a device open, a device callback the ring could not fill,
  or an overload the device reports. The device's silence before the audio
  thread's first block is a stream not yet started, not an underrun. Underruns
  closer together than 1 s are one episode, and its first is logged.
- **Sustained underruns** raise the control plane's `audio.underrun` alert
  (§10.1.2), `E_AUDIO` in status: the count rose in 3 consecutive fresh engine
  reports with a device open. It clears after 10 quiet reports.
- **Device loss** (the device reports itself gone, or calls back for no 1 s):
  the tick's `audioDevice` reads `lost`, the engine continues silent on the null
  sink's cadence and never blocks the render loop, and the control plane raises
  `audio.device`, `E_AUDIO`. **The reopen with backoff (U5, built 2026-12-04):**
  a thread off the audio thread tries the default output device again after
  250 ms, doubling to 4 s between attempts; the audio thread takes a device
  that opens between two cycles, the tick reads `open` again with its name,
  the alert clears, and the engine logs `audio device reopened (U5): program
  audio on air again` with its attempts. Seen on 2026-12-04: a closed lid lost
  the device, and only an engine restart brought it back.

**An audio fault MUST NOT trigger the video fallback slate.** The Section 10.3
watchdog exists to keep a broken picture off air; a glitch in the audio graph
does not make the picture wrong, and cutting the View to a slate because a
soundboard sample underran would turn a small fault into a visible one. The two
subsystems fail independently and report independently.

## 8.11 What is heard (normative, new in v0.4.8 row 15)

A take plays **every audible element of the scene its item shows**:
- the element is drawn, by the same walk that resolves the picture, so it is
  never an element the renderer does not show;
- it is a `clip` or a `videoLoop`, *or a `browser` whose page is open (v0.4.46
  row 45)*;
- it does not declare `audio.muted`, *or was turned on in this scene; nor was it
  turned off (`element.set`, §16.5, v0.4.46 row 67)*;
- its asset can carry audio: `video`, `alphaVideo` or `audio`. *A page plays
  what it plays.*

Each plays on the bus its `audio.bus` declares, at its `audio.gainDb`, and the
sources on one bus sum. *(v0.4.46 row 67)* The level `element.set` gives a video
in a scene takes that one's place there. A change to how loud a video on the
View is MUST NOT begin its sound anew: it gets there in 30 ms, where the sound
is. What `element.set` says of a sound is a video's (`clip`, `videoLoop`): a
camera's, a guest's and a page's stay as declared, whatever element has their
name. *(v0.4.46 row 45)* A page plays on the clip bus, at its
own level (§16.8) under the element's, and one that opens on the View is heard
from its first sound. A page's sound is its own processes' and no other's, it is
clamped to full scale, and it is read by the show's clock, whatever clock it
came by. A page that is on no scene of the View is not in the program. A
`videoLoop` loops its audio. An item whose
`audioPolicy` is `mute` plays none of them. The take's audio mode (§8.7.3) sets
the clip bus. Any other element bus returns to the level the operator set
(`audio.bus.set`, §16.8), and a take never resets it. *(v0.4.46 row 38)* The
show's microphone is heard with every item, at unity or at the `audio.gainDb`
of the camera the scene shows it with. It is off with an item whose
`audioPolicy` is `mute`, or whose scene shows cameras and has `audio.muted` on
every one of them; the tick's `micClosed` is then true. So §12.10 #5 (a loop's
audio gaps) and §12.11.1's `audioDemandMib` count audio that plays.

Program audio goes to the **default output device** (selection by name is out
of this era). The audio thread renders ahead of the master clock by the
device's output latency and the ring's fill (about 100 ms), so what is heard is
in sync with the picture. The price is stated: a take that lands on the next
frame is heard from the master sample due when its first audio reaches the
device. The roughly 70 ms of its audio before that point were already rendered
as the previous item's, and are not heard.

---

# 9. Subsystem 5 — Output/distribution

## 9.1 Outputs

The engine MUST support:

1. Local full-screen view display.
2. Local preview display.
3. Local crash-safe recording.
4. One live streaming output in MVP: RTMP or SRT.
5. WHIP output as future/contribution output.

**Narrowed to RTMP for v1 (normative, new in v0.4.5).** ~~"RTMP or SRT"~~ left
the transport undecided, and an undecided transport is not buildable: §2c keeps
the original wording above because the *ceiling* it states — one live streaming
output — is unchanged and still law. What v0.4.5 settles is which one.

**RTMP is the v1 streaming transport.** SRT is **deferred, not withdrawn**, and
the reason is a policy question rather than a preference: most SRT
implementations are bindings to libsrt, and this workspace denies `unsafe_code`
with exactly one exemption (`crates/nbe-decode`, for Objective-C FFI) enforced
by a CI gate. Admitting an FFI transport is a change to that policy, and a
policy change is the user's word, not an implementer's. SRT returns to the
buildable set when that word is given or a pure-Rust implementation is adopted.

WHIP stays deferred by item 5 above, unchanged.

**A manifest declaring a transport this revision does not implement MUST fail
schema validation** — see §9.4's refusal rule.

MVP hard ceiling:

```text
1 local display output
1 preview output
1 recording output
1 RTMP or SRT output
```

## 9.2 Hardware encoding

Live encoding MUST use hardware encoders only.

| Platform | Encoder |
|---|---|
| Apple Silicon | VideoToolbox H.264 or HEVC |
| Linux/NVIDIA | NVENC H.264 or HEVC |

CPU x264 in the live path is forbidden.

If no hardware encoder is available, output start MUST fail with:

```text
E_NO_HARDWARE_ENCODER
```

## 9.3 Recording

Recording MUST be crash-safe.

Default container:

```text
fragmented MP4
```

Allowed alternative:

```text
Matroska
```

Recording MUST remain playable if the process is killed with `SIGKILL`.

Fragment policy:

| Property | Requirement |
|---|---:|
| fragment interval | ≤ 1 second |
| moov placement | fragmented/init segment safe |
| audio interleaving | yes |
| finalization required | no |

Recording MUST include:

1. ~~program video,~~ program video, or the clean feed when the take's
   `outputs.record.source` is `clean` (§9.3.1, v0.4.22 row 1),
2. master audio,
3. *(v0.4.46 row 91)* a sound track for each part of the show: the `mic`,
   `clip`, `music` and `sfx` buses, each guest known as the take begins, and
   one for all other guests, each after its bus's gain, mute and ducking and
   the master's mute, and before the master's other stages. They follow the master's track, are named in
   `hdlr` and `udta`, are not enabled, and share its alternate group,
4. timecode metadata if available.

Markers (Section 10.6) SHOULD be written as recording chapters where the container supports them.

**A take's tracks cover the same span** (v0.4.9 row 8; the parts' too, row 91). Video
presentation times are the take's master frames less its first, so a frame the
take skipped is a held frame, never a shift of everything after it. The audio
the master bus pushes is placed on the master clock as it was pushed, and the
take's audio is cut to `[first video frame, last video frame + 1)` in master
audio frames, padded with silence where the tap fell short; the tap stays
attached through the stop's finish. A file's audio is then its video's length
plus the AAC encoder's rounding to whole packets.

### 9.3.1 Clean feed (normative, new in v0.4.22)

`show.outputs.record.source` is `"program"` (the default) or `"clean"`, read at
each `record.start`.

1. A clean take records the View **without** its overlay elements (§7.10) and
   graphics. Everything else on the View is on the clean feed: the scene stage
   (the transition output), the fallback slate when it is up (§10.3), and the
   fade to black (§7.16). The slate and the fade are the program's state, not
   graphics laid over it: an archive of a faded or failed View is black or the
   slate, as the View was.
2. The View, the stream and preview carry the program throughout a clean take.
3. The clean feed is a second composite pass of the scene-stage layers, encoded
   in the View's own submission, so its completion is the View's (the record
   thread waits on nothing new). It reuses the View's uploaded textures and
   re-decodes nothing. Its added cost is one pass's encoding on the render
   thread; ~~it is not yet measured against §10.2's budget~~. Measured
   on the normative machine (i7-9750H, 2026-11-29, `measure_the_clean_pass_cost`,
   three runs of 300 frames each way): `render_frame` median +0.43 to +0.48 ms,
   p95 +0.5 to +0.7 ms, about 1.4% of a 33.3 ms frame. This is render-thread
   time to submit; the pass's GPU execution time is not in it.
4. A take with no `source` records the program, so every package written before
   v0.4.22 keeps its meaning.

### 9.3.2 The record directory and free space (normative, new in v0.4.41 row 5)

**At `record.start` (admission, before the take owns anything).** The record
directory is `outputs.record.directory`, resolved against the package root when
relative. The render node:

1. refuses when the path names a volume under `/Volumes/<name>` and that entry
   is on the same device as `/Volumes` itself: a plain folder an unmounted disk
   left on the startup disk, where a take would fill the system volume;
2. refuses when the directory's parent does not exist, or is not a directory.
   **It never creates a parent**: a missing parent is a typo or an absent
   volume;
3. creates the directory itself when it is missing (the final component only);
4. refuses an unwritable target (a probe file is created and removed);
5. refuses when the volume has under **2048 MiB** free (`MIN_RECORD_FREE_MIB`,
   about thirty minutes of a take at its 8.192 Mbps).

Every refusal is `E_DISK`, logged at error level with the path, and sent to
the control plane as `directiveRefused` (§5.9.3). Nothing is written.

**During a take.** The record thread measures the volume's free space once a
second:

| Free | What happens |
|---|---|
| under **1024 MiB** | the render node warns once in its log; the control plane raises `record.lowSpace` (§10.1.2) from `recordSpaceMib`, with the minutes left at the take's rate |
| under **256 MiB** | the take **stops itself**: the same finish a `record.stop` runs (the last fragment, the audio, the sidecar), so the file is finalised before the disk fills. The take then reads `recordTake.state` `failed`, with the reason "stopped before the disk filled: N MiB free on the record volume (a take stops itself under 256 MiB); <file> finalised" (or, if the finish failed, why), so §10.1 shows `recordState` `failed` and `record.failed` raises. A `record.stop` afterwards succeeds |

A volume whose free space cannot be measured is logged, and the take goes on:
a failed measurement is not a reason to stop recording. The 256 MiB floor is
about four minutes of the take, room for the finish.

### 9.3.3 A guest's own file (normative, new in v0.4.46 row 94)

1. While a take runs, each connected guest (§9.6) has a file of their own in
   the take's folder: the take's name, `_`, and theirs as a file name
   (`Guest` where there is nothing of it to use). Names are compared without
   case, and one that is taken gets `-2`, `-3` and so on. No recording,
   the take's own included, is ever written over a file that is there.
2. Its picture is what arrived of theirs, 1280x720, or the card that stands for
   a guest without a camera, and nothing the show does to it. Its sound is what
   arrived of theirs: before gain, mute, the door of §8.5.1 and every stage
   after them. It has no markers and no captions: those are the take's.
3. It covers the take's span (§9.3): from the take's first master frame to its
   last. A picture is placed at the master frame of its arrival. Where none
   comes for a second it is black until one does, and where no sound comes it is
   silent. A guest who leaves and comes back during the take goes on in it.
4. The take comes first. Handing a guest's picture or sound to their file MUST
   NOT wait: what it cannot take is left out. A file is not begun with less than
   4096 MiB free on the record volume, and ends under 2048 MiB. A file that
   cannot be begun, or that fails, ends alone: `recordTake.guests` (§10.1.1) says
   why, and the take goes on.
5. It ends with the take, however the take ends, and is finalised after it.
6. A guest MUST be told: the portal's page says before JOIN that the show may
   record them, and while a take has them, that they are being recorded (§9.6.1).

## 9.4 Streaming

Default MVP stream:

| Property | Value |
|---|---|
| Protocol | RTMP or SRT |
| Video | H.264 High |
| Resolution | 1920x1080 |
| Frame rate | 30 fps |
| Video bitrate | 6–12 Mbps recommended |
| Audio | AAC 48 kHz |
| Audio bitrate | 192 kbps |
| Keyframe interval | 1 second |

Stream failure MUST NOT stop local playout.

Stream reconnect MUST be automatic.

### The stream endpoint is declared in the manifest (normative, new in v0.4.5)

`show.outputs.stream.url` is the publish target, and it is **declarative**: the
package says where the show goes, the same way it says where the recording is
written (`outputs.record.directory`). A show is a package plus a machine, and an
endpoint that lived only in a command would make the package incomplete —
`stream.start`'s `url` is an *override* for the run, not the only source.

Before v0.4.5 there was no field at all: `OutputDefaults.stream` carried
`protocol` and two bitrates with `additionalProperties: false`, and §16.14's
`stream.start` carried an optional `url`. A stream could therefore not be
started from a package at all, and no sentence said so. That gap is what this
revision closes.

| Field | Meaning |
|---|---|
| `outputs.stream.url` | The RTMP (`rtmp://`) or RTMPS (`rtmps://`, v0.4.42 row 1) publish target, complete. Optional: a package that declares no `url` is startable only by `stream.start` carrying one, and `stream.start` with neither is `E_BAD_PAYLOAD` |

**One field, deliberately, and a consequence stated plainly.** RTMP platforms
issue a server URL and a stream key separately, and the key is a credential. The
schema does **not** get a separate `streamKey` field: a second named slot would
imply the two halves have different handling, and in a manifest they do not —
a manifest is a file meant to be copied between machines, so anything in it is
as exposed as everything else in it. **A stream key placed in `url` is a
credential in a shared artifact.** Operators who cannot accept that use
`stream.start`'s `url` override and leave the manifest's field absent; the spec
supports both and recommends neither, because which is right depends on how the
package travels.

### RTMPS (normative, new in v0.4.42)

A publish target `rtmps://host[:port]/app/key` is RTMP inside TLS: the same
session, dialog and media as `rtmp://`, carried over TLS 1.2 or 1.3. The port is
443 when absent (the platforms' convention); `rtmp://` keeps 1935. The scheme
matches case-insensitively, as `rtmp://` does.

- **The server is verified, always.** Its certificate MUST chain to a root in the
  system's trust store (on macOS, the roots the system itself trusts, through the
  platform's verifier) and MUST name the URL's host, which the client also sends
  as SNI. There is no switch that skips verification and no certificate pinned in
  the package: a package is a file copied between machines (above), and a trust
  decision carried in one would travel with it.
- **A certificate that fails is a failed dial.** The publisher treats it as a
  refused connection: it redials with its backoff, no RTMP byte is sent, and the
  stream is never shown live, so §16.14's start timeout shows it FAILED. The
  TLS failure's own reason does not yet travel past the engine: the operator sees
  "not live", not "certificate". *(Known limit; a later row may carry it.)*
- **`outputs.stream.protocol` stays `"rtmp"`.** RTMPS is RTMP's transport, chosen
  by the URL's scheme; the enum does not widen (§9.4's refused-transports rule is
  about transports, and this is not a new one).
- The stream key travels inside TLS for `rtmps://`; what is said above about a
  key in a manifest is unchanged.

### The places a stream goes to (normative, new in v0.4.46 row 42)

A `stream.start` that names no `url` goes to every **place** that is on:
`youtube`, `twitch` and `custom` (a server of the operator's own). With none
on, it goes to `outputs.stream.url` when that is this Mac's own server, and is
refused when it is someone else's (§16.14).

1. **One encoder, one stream.** Every place is sent the same pictures and
   sound with the same timestamps. The video is encoded at the least of what
   the package asks for and what the platforms that are on take (Twitch 6 Mbps,
   YouTube 51 Mbps). A change of places while it runs changes it without a gap;
   the encoder takes about ten seconds to come down to a lower one.
2. **Each place has a connection and a queue of its own.** A place that is
   slow, away or refusing MUST NOT delay another or cost it a picture, nor the
   recording or the View. It redials by itself, as one stream does.
3. **A place's trouble is told by its kind** (`streamPlaces[].trouble`, §10.1):
   `unreachable` (no connection: the name, the network or the certificate),
   `refused` (it answered and did not take the stream, or let go of it within
   5 s: what a platform does with a key it does not know), `lost` (it had the
   stream, and the connection went).
4. **Places are changed while the stream runs** (`stream.place.set`, §16.14).
   One that stays keeps its connection and what it has yet to be sent. One that
   comes is sent the codecs' headers first and then begins with a keyframe, at
   the stream's own time and behind by the stream's delay. A stream that runs
   to the places keeps at least one: to leave the last is to end the stream. A
   stream that was started with a `url` of its own stays there.
5. **The package's own address stays beside the places when it is this Mac's**
   (a loopback host), so that the feeds made from it (§9.6.4) go on. It then
   has no say in `streamTransportState`, which is `live` while any place that
   the operator chose is.
6. **DUMP and END STREAM are for every place** (rows 14 and 15).

**A stream key is a credential.** The control plane keeps the places in a file
of their own, mode 0600, written whole or not at all. A key MUST NOT be in the
journal, the state, a snapshot, the audit log, any other log, a refusal or a
reply: a client is told that a place is `ready`, and of `custom` its server's
name. It goes to the render node in the directive that needs it, over the
control channel, and nowhere else. An address with a name or a password before
its server is not taken. The key file of v0.4.45 row 6 is the `custom` place,
on, until one is set; its key is not copied.

### Refused transports fail schema validation (normative, new in v0.4.5)

A manifest whose `outputs.stream.protocol` names a transport this revision does
not implement **MUST fail schema validation** — before load, before preflight's
semantic checks, before any command. The `protocol` enum is therefore narrowed
to what is buildable, and widens again as transports land.

**Validation, not preflight, and not `stream.start` — and the reason is where
the permitted set lives.** §9.1 item 4 states which transports an NBE engine
MUST support; that is a *spec-level* statement about the format, not a report of
what one build happens to implement. Narrowing it is therefore a spec act, and
the schema follows the spec as it always does (alignment flows schema → code,
never the reverse). And the narrowing cannot quietly reverse itself: SRT's
return requires the `unsafe_code`-exemption word, itself a spec-level decision,
so the enum widens again *as a revision* by construction rather than as a build
detail drifting under a fixed schema.

§17.5's precedent — a schema-legal but semantically contradictory item is a
*preflight* failure — is genuinely a different case, and the difference is worth
naming: a `{"kind":"slate","sceneRef":…}` item is **self**-contradictory, asking
for two incompatible things at once. A manifest declaring `whip` is perfectly
coherent; what it names is outside the format's permitted set. Self-contradiction
is preflight's; the permitted set is the schema's.

*Amended 2026-09-22 (§2c). This paragraph read:* ~~"a package declaring a
transport the engine cannot speak is malformed, not merely unsatisfiable on this
machine … §17.5's precedent … does not apply, because after this revision such a
manifest is not schema-legal at all."~~ *PR #29's two-key pass found that
circular — "§17.5 does not apply because the manifest is not schema-legal" is
true only because this revision made it so, which is the consequence of the
choice and not a reason for it — and supplied the argument above, which is the
one now given. The decision is unchanged; only its justification is.*

**This narrows the enum, and that is a compatibility change**, stated rather
than buried: `schemas/manifest.v0.4.json` previously accepted
`["rtmp", "srt", "whip"]` and now accepts `["rtmp"]`. A v0.3 manifest declaring
`srt` or `whip` was valid under v0.4 and is not under v0.4.5. The v0.3 statement
— "a v0.3 manifest that does not use `sequenceRef` is a valid v0.4 manifest" —
gains a second exception, and it is a narrowing the engine could not honour
anyway: nothing in the tree has ever spoken SRT or WHIP.

## 9.5 Local network survivability

Local playout MUST continue if:

1. WAN is lost,
2. RTMP endpoint is unreachable,
3. WHIP guest connection drops,
4. RSS ticker feed fails.

In those cases:

| Component | Behavior |
|---|---|
| local playout | continue |
| recording | continue |
| stream | retry/backoff |
| guest element | placeholder or fallback if live |
| RSS ticker | last cached items or manual items |

## 9.6 WHIP auth, TURN vending, NDI feature flag, WHEP preview

### 9.6.1 WHIP authentication

WHIP ingest endpoints MUST require bearer authentication.

Example:

```http
POST /nbe/v0.3/whip/guest/GUEST_ID
Authorization: Bearer <guest-token>
```

If token is missing or invalid, the endpoint MUST return HTTP 401.

Guest links are JWT-signed, expiring, limited-use, and revocable by `jti` (Section 10.7).

**As built (v0.4.40 row 7).** The WHIP endpoint is the media server's (MediaMTX), at `/<guestId>/whip`, so a guest's name is letters, numbers, dots, dashes and underscores, as the manifest writes its ids, and does not end in `-return` *(v0.4.46 row 81: `guest.connect` and `guest.link` refuse any other, `E_BAD_PAYLOAD`)*; the media server asks the control plane whether to admit each publish, at `POST /nbe/v0.3/media/auth` (its `authMethod: http` hook), and refuses with HTTP 401 on any answer but 200. The control plane admits:

| Request | Admitted when |
|---|---|
| a publish over WebRTC (a guest's WHIP) | its bearer token is a guest link that verifies (HS256 only; any other `alg`, `none` included, is refused), was issued by this control plane, is not revoked or expired, has a use left, and names this path. One use is spent per admitted publish. |
| RTSP or RTMP, read or publish, from this machine | always: the engine's guest pull and return, and the program's publish. Every listener is loopback. |
| a read over WebRTC from this machine | always: the board's program picture. A remote read is §9.6.4's, behind its own token. |
| a read over WebRTC that carries a link *(v0.4.46 row 19)* | only a read of that guest's return (`<guestId>-return`), when the link verifies, was issued here, is not revoked or expired, and has admitted that guest's publish from the same address: the guest hears the show through the guest portal. No use is spent; before the guest has published, it is refused. A link that fails is refused from any address, loopback included: this row is decided before the loopback read above, and a read that carries a link never falls through to it. |
| a question to the media server's own API *(v0.4.46 row 81)* | only the control plane's, from this machine, with the secret it made at its start |
| anything else | never |

A link is issued by `guest.link` (§16.9) and revoked by `guest.revokeLink`; revocation refuses the next admission at once and ends the calls that came in with the link *(v0.4.46 row 81)*. `guest.disconnect` revokes every link of its guest *(v0.4.46 row 79)* and ends their calls at the media server, publish and return *(v0.4.46 row 81)*: a call stays only while the link it came in with has not been withdrawn. An ended call is audited (`event: "media.callEnded"`); one that the media server does not end is tried again, at most 30 s apart, and until it has ended `guest.connect` for that guest is refused. The signing secret is 32 random bytes made when the control plane starts, never logged, returned or stored: links die with the run, and a restarted control plane issues new ones. A link's expiry governs admission only: a guest on air is not cut when its link expires. Every guest admission and every refusal is audited (`kind: "auth"`, `event: "media.admission"`), naming the link by a hash of its `jti` and never by its token (§10.7.1). `scripts/nbe up` starts the media server with its hook at the control plane's own port, and its RTMP, RTSP and WebRTC listeners at the launcher's, as `MTX_` overrides of the shipped file; its check refuses a busy listener port.

**The guest portal (as built, v0.4.46 row 19).** A guest is invited with one URL, `<origin>/guest#g=<guestId>&t=<link>`: the control plane's guest listener (`NBE_GUEST_LISTEN`; the launcher's `127.0.0.1:8464`), which serves the portal's page and these routes and nothing else:

| Route | What it does |
|---|---|
| `GET /guest` (and its `portal.js`, `portal.css`) | the page; this origin only (content security policy), no referrer |
| `GET /nbe/v0.3/guest/<guestId>/config`, `Authorization: Bearer <link>` | whether the link has a join left from this address, spending nothing; its posture and ICE servers. A dead link: 401 |
| `GET /nbe/v0.3/guest/<guestId>/stand?was=<tag>`, the same header *(v0.4.46 row 93)* | where that guest stands: `{ air, next, heard, muted, talk, recorded, message, tag }`. `air`: the item on the View shows them, and neither the slate nor black covers it; `next`: the Preview's item does; `heard`: the viewers and the other guests hear them (§8.5.1, and no mute of theirs or of the whole show); `talk`: the operator talks to them (§8.6.4); `recorded` *(row 94)*: a take has them, the show's own or theirs (§9.3.3); `message`: the operator's words, or null. Answered at once when it is not as `tag` said, else when it changes, and after 25 s at the latest; no more than four are held for a guest. Only for a link a call came in with, and from the address that call came from: 401 otherwise, and the page goes on without it; 410 once the link is withdrawn, and the page ends. It MUST NOT say anything of the show beyond that |
| `POST /nbe/v0.3/guest/<guestId>/whip` | the guest's WHIP offer, passed to the media server's `<guestId>/whip` with the link and `X-Forwarded-For: <the guest's address>`; the answer's `Location` under the portal |
| `POST /nbe/v0.3/guest/<guestId>/return` | the guest's WHEP offer for `<guestId>-return`, passed the same way |
| `PATCH`, `DELETE` on a session either answer named | passed through |

A guest id no link was issued for is a 404 before the media server is asked. The media server trusts this machine alone as a proxy (`webrtcTrustedProxies: [127.0.0.1/32]`), so its hook sees the guest's address and a link binds to the guest. Behind a tunnel, `NBE_GUEST_TRUST_PROXY=1` makes the guest's address the last `X-Forwarded-For` entry (the one the tunnel appended); without it, a request bearing a proxy's headers (`X-Forwarded-For`, `Forwarded`, `X-Real-IP`, `CF-Connecting-IP`) is refused (403) before the media server is asked, since behind an untrusted proxy every guest would be this machine. A `relay` link's answers keep only relay and loopback candidates; a `direct` link's are whole. The board's invite reads `NBE_GUEST_ORIGIN` (a tunnel's https address) or the portal's own loopback address (`NBE_GUEST_PORT`).

### 9.6.2 TURN credential vending

The control plane MUST vend time-limited TURN credentials.

Credentials MAY be returned by:

```text
guest.connect
guest.getTurn
```

Credential response shape:

```json
{
  "uris": [
    "turn:turn.nbe.local:3478?transport=udp"
  ],
  "username": "1768000000:guest1",
  "credential": "redacted",
  "ttlSec": 600
}
```

TURN credentials MUST expire.

Failure to vend credentials MUST return `E_TURN`.

ICE failure MUST return `E_ICE`.

Self-hosted TURN (e.g., coturn via environment configuration) is the default posture. Managed TURN provider integrations are a later option (Section 25).

**Credential derivation (normative, new in v0.3.2).** The shape above is not enough to produce a credential that a TURN server will accept. Vended credentials MUST follow the long-term-credential REST convention:

```text
username   = <unixExpiry> ":" <guestId>
credential = base64( HMAC-SHA1( sharedSecret, username ) )
ttlSec     = <unixExpiry> - now
```

where `sharedSecret` is the TURN server's configured static-auth secret, held by the control plane and never returned to a client.

A control plane with no TURN secret configured MUST fail `guest.getTurn` with `E_UNSUPPORTED_FEATURE` and MUST NOT return placeholder or randomly generated credentials. Fabricated credentials are worse than an explicit failure: they defer the error to ICE, mid-show, where it is indistinguishable from a network fault.

### 9.6.3 NDI feature flag

NDI is optional.

The core build MUST be NDI-free unless explicitly enabled.

Manifest or node config MAY declare:

```json
{
  "features": {
    "ndi": {
      "enabled": false
    }
  }
}
```

If NDI is disabled:

1. NDI camera sources MUST NOT initialize.
2. Preflight MUST fail or warn according to target profile.
3. Runtime commands referencing NDI sources MUST fail with `E_UNSUPPORTED_FEATURE`.

### 9.6.4 WHEP preview for iPhone and remote operators

Preview and View MUST be served over WHEP.

Endpoints:

```text
POST /nbe/v0.3/whep/program
POST /nbe/v0.3/whep/preview
```

Authentication:

```http
Authorization: Bearer <controller-token>
```

MJPEG fallback:

```text
GET /nbe/v0.3/mjpeg/program
GET /nbe/v0.3/mjpeg/preview
```

MJPEG MUST be disabled by default and enabled only in dev mode.

This is the remote-operator path (Section 5.8): the producer sees what the audience sees, hardware-decoded, with no virtual-camera detour.

*As built (v0.4.42 row 5):* `POST /nbe/v0.3/whep/program` takes any controller token and hands the offer to the local media server's WHEP endpoint for the stream's path; the session's trickle and teardown are at the `Location` it answers. `POST /nbe/v0.3/whep/preview` answers 503 until the engine publishes a Preview feed (B3b). On the LAN only when asked: `NBE_WHEP_LISTEN` (`scripts/nbe up --lan`) is a listener that serves these routes and nothing else. No MJPEG endpoint is built. *As built (v0.4.42 row 6):* `POST /nbe/v0.3/whep/preview` serves the engine's Preview the same way, video only at 960x540, when the engine publishes it (`NBE_PREVIEW_PUBLISH`) and the control plane names its path (`NBE_WHEP_PREVIEW_PATH`); `scripts/nbe up --lan` sets both.

## 9.7 Multi-output unification (normative)

One composite produces one GPU frame. Display, recording, streaming, and preview outputs are hardware-encoder sessions sharing those rendered frames via GPU texture sharing (Metal `IOSurface`, Vulkan external memory).

Running record + stream concurrently MUST NOT add CPU load beyond encoder-session overhead, and MUST NOT recomposite. *(v0.4.22 row 1)* The one exception is a clean take (§9.3.1): it composites the scene stage a second time, in the same submission. The stream then draws into its own surface, because the record surface holds the clean feed rather than the program.

## 9.8 The show as a camera of this Mac (normative, new in v0.4.46 row 51)

`webcam.set` (§16.9c) makes the show a camera that other programs on the render node's Mac can choose.

1. **It is the View**, as the viewers have it: every scene, transition, overlay and graphic, the slate and black, at 1920x1080 and the show's frame rate. A clean take (§9.3.1) does not change it.
2. **The show MUST NOT wait for it.** The View is drawn once more, into a picture of the camera's own, in the same submission; a frame for which no picture is free is not shown there, and the next one is. A picture another program still shows MUST NOT be drawn into.
3. **The camera is OBS's.** macOS takes a camera only from a developer it knows. The render node writes to the *sink* stream of the camera extension that OBS installs ("OBS Virtual Camera"); OBS need not run, and MUST NOT feed it at the same time.
4. A Mac without it is `missing`; one that does not start, or has taken no picture for a second of the show, is `failed`, with the reason. Both are tried again every 3 s, and the show is a camera again without a press.
5. The switch is the Mac's and not the show's: it holds for the next show, and after a restart of either side.
6. The sound does not go with it.

---

# 10. Subsystem 6 — Monitoring, reliability, abuse, degradation

## 10.1 Telemetry

The engine MUST emit telemetry at least once per second.

Telemetry fields:

```json
{
  "ts": 1768000000000,
  "showState": "RUNNING",
  "masterClockFrame": 54000,
  "masterClockState": "RUNNING",
  "viewItem": "B2",
  "previewItem": "B3",
  "droppedFramesTotal": 0,
  "renderGpuTimeMs": 4.7,
  "decodeSessions": 4,
  "vramUsedMib": 1830,
  "textureCacheUsedMib": 512,
  "streamState": "live",
  "streamFailure": null,
  "commandedStreamState": "live",
  "streamBufferMs": 210,
  "streamTransportState": "live",
  "recordState": "recording",
  "recordFailure": null,
  "commandedRecordState": "recording",
  "recordSpaceMib": 512000,
  "recordMinutesLeft": 7817,
  "engineRefusal": null,
  "masterClockDriftMs": 0.2,
  "fallbackActive": false,
  "qualityProfile": "consumer",
  "degradationRung": 0,
  "watchdogTripsTotal": 0,
  "watchdogClearsTotal": 0,
  "readAheadMissesTotal": 0,
  "decodeFailuresTotal": 0,
  "unattributableDecodeFailuresTotal": 0,
  "automationHold": false,
  "audioUnderrunsTotal": 0,
  "audioDriftMs": 0.4,
  "busPeakDbfs": { "master": -12.3, "mic": -18.0 },
  "micClosed": false,
  "audioUnderVoice": { "depthDb": -14, "nowDb": 0 },
  "audioDevice": { "state": "open", "name": "MacBook Pro Speakers", "rateHz": 48000, "reason": null },
  "audioLimiterCeiling": { "dbtp": -1.5, "source": "show" },
  "browsers": [
    { "browserId": "web", "state": "open", "url": "https://example.com/story", "title": "A story", "loading": false, "canGoBack": true, "canGoForward": false, "filled": false, "controlsShown": false, "restarts": 0 }
  ],
  "soundboardVoices": [
    { "playbackId": 4, "assetId": "bed_news", "elapsedMs": 12133, "durationMs": 60000 }
  ],
  "recordTapPath": "zeroCopy",
  "recordTapReason": "Table",
  "alerts": [],
  "health": { "auditSinkOk": true },
  "directivesDropped": 0
}
```

The three audio fields are new in v0.3.3. Before them a show could glitch
audibly with nothing in telemetry to show for it: `audioUnderrunsTotal` counts
missed callbacks (Section 8.10), `audioDriftMs` is the measured audio-to-master
drift (Section 8.9), and `busPeakDbfs` carries per-bus peak levels so an
operator can see which bus is hot without opening a meter bridge.

**The output device and the limiter's ceiling (normative, new in v0.4.8 row
15).**
- `audioDevice` says which device carries program audio. Its `state` is
  `"open"` (`name` at `rateHz`), `"null"` (the silent sink by configuration),
  `"absent"` (wanted and missing; `reason` says why: none found, the open
  failed, or the rate guard refused it) or `"lost"` (§8.10).
- `audioLimiterCeiling` is the master limiter's ceiling in force: `dbtp`, and
  `source`, `"show"` (the show's `truePeakDbtp`) or `"default"` (§8.2's note).
  It is read-only.
- Both are engine-owned and always emitted. The engine stubs `audioDevice`
  as `"none"` before its audio driver reports; with no fresh engine report,
  the control plane stubs `audioDevice` as `"none"` and emits
  `audioLimiterCeiling` as `null`, because it must not claim a ceiling it has
  not been told (§10.1.1).

**What the soundboard is playing (normative, new in v0.4.23 row 1).**
`soundboardVoices` lists the voices playing now, oldest first: `playbackId`,
`assetId`, and `elapsedMs` of `durationMs`. A voice is on the list from the
block it starts to the block it ends (a stop ends it within one block);
`elapsedMs` refreshes at least once a second. Engine-owned and always
emitted, `[]` when none play; with no fresh engine report the control plane
emits `[]` (§10.1.1).

**The open web pages (normative, new in v0.4.46 row 28).** `browsers` has one
line for each page open in a `browser` element, by `browserId`. `state` is
`"opening"` until its helper first answers, `"open"`, or `"restarting"` while a
helper that ended is started again (`restarts` counts them). `url` and `title`
are where the page is now: its links move it. `error` is there when the page
did not open, in plain words. `filled` says a clip in the page fills the
picture, `seeThrough` that it is shown without its background *(row 88)*, and
`controlsShown` that the operator's window onto it is showing.
*(v0.4.46 row 45)* `sound` is macOS's word on whether viewers may hear the
page: `"heard"`, `"ask"` (nobody has answered yet) or `"refused"`; it is absent
where macOS does not say. `playing` says the page plays something now. While
the programme reads a page, `busPeakDbfs` has its peak as `browser:<browserId>`,
after the page's own level and before the clips' fader.
*(v0.4.46 row 53)* While the microphone is muted, `busPeakDbfs` has what it hears
as `micIn`, before its fader and its mute; nothing plays it. *(Row 92)* So it has a
guest who is muted or backstage, as `guestIn:<guestId>`.
Engine-owned and always emitted, `[]` with none open; with no fresh engine
report the control plane emits `[]` (§10.1.1).

**The watchdog's counters (normative, new in v0.4.7).** `watchdogTripsTotal`
is §10.3's fault counter: the watchdog's trips since the engine started, one per
trip. `watchdogClearsTotal` counts its recoveries. While the watchdog holds the
slate, trips − clears is 1. Both are engine-owned; with no fresh engine report
the control plane emits `0` (§10.1.1's stub). They ride the tick beside
`degradationRung`, which is §10.5's reporting shape for the ladder. The audit
log (§10.7) is the control plane's, and the engine keeps none.

**`readAheadMissesTotal` (normative, new in v0.4.8 row 12).** The clip
read-ahead's misses since the engine started (§12.8.1): one per frame the View
draws of a clip layer whose source frame was not yet resident, held rather than
drawn. A Preview miss is held and not counted (§10.2).
It is engine-owned, with §10.1.1's stub of `0` when no fresh report is held,
and it rides the tick beside the watchdog's counters. A run with misses is a
degraded run, and a miss is never silent.

**`masterClockState` (normative, new in v0.4.15 row 1).** This is the master
clock's state as the render node reports it (§11.4): `RUNNING` or `STOPPED` in
v1.
- `masterClockFrame` reads `0` while the clock is `STOPPED`, so only this field
  tells a stopped clock from a running clock's first frame.
- On the tick, in §10.4's status (item 2, `masterClockState`) and in
  `renderNode.clockState`, the control plane reports the render node's own
  clock from a fresh report, and `UNKNOWN` without one.
- From an engine older than this field, it reports its own `showState`, as
  every version before v0.4.15 did. That is the control plane's belief, not
  the clock.

**`decodeFailuresTotal` and `unattributableDecodeFailuresTotal` (normative, new
in v0.4.14 row 1).** These count the video assets that failed to decode at
`show.load` since the engine started.
- `decodeFailuresTotal` counts every one, after §12.8.1 rule 1's load-time
  retry.
- `unattributableDecodeFailuresTotal` counts the subset that no rundown Item
  uses.
- A failure an Item uses is also that Item's `itemEvent: decodeError`
  (§5.9.3), which turns it `ERROR` (§17.3).
- A failure no Item uses has no Item to turn `ERROR`, so its count is the only
  evidence it happened.

Both are engine-owned, with §10.1.1's stub of `0` when no fresh report is held,
and both ride the tick beside `readAheadMissesTotal`.

**`streamBufferMs` and its NO-SESSION sentinel (normative, new in v0.4.6).**
While a stream session exists, `streamBufferMs` is the stream transport's
buffered bytes — admitted but not yet written to the socket — through the
stream's envelope bitrate, in milliseconds: it grows while the peer stalls and
reads `0` when the buffer is empty. **With no stream session it is `-1`: no
measurement exists.** Negative milliseconds are impossible, so the sentinel can
never collide with a measurement. `streamState` on the same tick carries idle
against live, but it is the control plane's and *as commanded*, not measured;
the sentinel exists so that "no measurement exists" is diagnosable from "the
buffer is empty" by this field alone. A control plane with no fresh engine
report emits `-1` too (§10.1.1's stub): it has no measurement either.

Before v0.4.6 no sentence here gave the field a value with no session. PR #30
shipped `-1` inside its feature PR; the repair round reverted it to `0`, calling
that "§10.1 law" in code comments — but §10.1 carried only the sample above and
the ownership row, so the law those comments cited was an inference. v0.4.6
writes the sentence.

**The record tap's frame path (normative, new in v0.4.4).** `recordTapPath`
carries which path the recording output's frames take from the compositor to the
encoder — `"zeroCopy"` when the engine and the encoder share one surface,
`"cpuReadback"` when the View is read back to CPU memory — and
`recordTapReason` carries why that path was chosen: `"Table"` for the published
selection table's own answer, `"ProbeUnavailable"` for the fallback taken when
the zero-copy probe reports the chain unavailable, `"Override"` for an operator
override.

Both fields are **always emitted, stubbed `"none"` before any take has selected
a path**, per §10.1.1. An absent field and a stubbed field are different
failures and only one of them is diagnosable; `"none"` is also not a path, so a
machine that has never recorded stays distinguishable from one that fell back.
The selection is per take: written once when `record.start` chooses, and read by
every tick after, so after a take these fields report the path that take used.

This is the reporting half of §0.1 assumption 24's ratified rescope — *"the
engine MUST report which path is live"* — and without it that rule has no
observable. A silent fall from `zeroCopy` to `cpuReadback` is the event these
fields exist to expose: the machine still records, the file is still correct,
and the only visible difference is a telemetry field. `docs/soak-protocol.md`
§1 records their values every soak for that reason.

**The stream transport's state (normative, new in v0.4.6).**
`streamTransportState` carries what the stream's transport socket is doing:
`"live"` when the publish dialog is complete and media is flowing,
`"reconnecting"` while a dial or redial is in progress, `"closed"` when the
transport is gone. It is **always emitted, stubbed `"none"` before any stream has
started**, per §10.1.1 — the `recordTapPath` precedent: `"none"` is not a
transport state, so an engine that has never streamed stays distinguishable
from one whose transport closed. After a stream stops the field reads
`"closed"`.

`recordTake` (v0.4.9 row 6) carries the render node's take:
`{ "state": "recording" | "failed" | "none", "reason": string | null }`.
`"failed"` means a take was started and not stopped, but its record thread has
ended on its own (a write to the file failed, or the thread panicked): nothing
more is recorded, the file keeps what was written, and `reason` says why. It
reads `"failed"` until a `record.stop` or `show.stop` ends the take. `"none"`
is the §10.1.1 stub with no take running, never a take state. Before this field
the render node reported no record state, and a take that died mid-show was
invisible until its `record.stop`.
*(v0.4.46 row 94)* `guests`, left out when empty, has an entry for each guest
the take began a file for (§9.3.3): `{ "guestId": string, "ended": string |
null }`, where `ended` says why that file ended before the take or was never
begun.

~~It is a separate field from `streamState`, deliberately, and the split is
§9.5's survival shape. `streamState` is the control plane's, *as commanded*: it
stays `"live"` through a redial, because local playout — and the operator's
intent — do not follow the socket. `streamTransportState` is the render node's
and says what the socket is actually doing. Before v0.4.6 a redial existed only
inside the engine; no telemetry consumer, and no soak, could see one. On a
healthy stream the two read `"live"` together; a redial shows as `streamState:
"live"` beside `streamTransportState: "reconnecting"`, and that pair is the
event this field exists to expose.~~ *(§2c, v0.4.41 row 1: the commanded
belief is `commandedStreamState` now; the paragraph below replaces this one.)*

**What the operator is shown, and what was commanded (v0.4.41 row 1).**
`commandedStreamState` and `commandedRecordState` are the control plane's
belief, *as commanded*: `commandedStreamState` stays `"live"` through a redial,
because local playout and the operator's intent do not follow the socket, and
it is what §13.2's `stateChange` triggers and the §10.1.3 / §10.1.4 belief rules
read. `streamTransportState` is the render node's, and says what the socket is
doing (v0.4.6). `streamState` and `recordState` are what the operator is shown,
derived from the two, so neither claims an output the render node does not
report:

| `streamState` | When |
|---|---|
| `idle`, `held` | the belief reads `idle` / `held` |
| `starting` | the belief reads `live`, the render node has not applied this `stream.start` or its transport is not `live` yet, and the start timeout (10 s) has not passed |
| `live` | the belief reads `live`, the render node has applied this `stream.start`, and a fresh report's `streamTransportState` is `live` |
| `reconnecting` | the belief reads `live`, the stream was `live` since this start, and the transport is not `live` now |
| `failed` | the belief reads `live`, and the render node refused this `stream.start` (`engineRefusal`), or the timeout passed with the stream never `live`; `streamFailure` says which, in words |

| `recordState` | When |
|---|---|
| `idle` | the belief reads `idle` |
| `starting` | the belief reads `recording`, no fresh report reads this take `recording` yet, and the timeout has not passed |
| `recording` | the render node has applied this `record.start` and a fresh report's `recordTake.state` is `recording` |
| `failed` | the render node refused this `record.start`, its take ended on its own (`recordTake.state` `failed`, the reason quoted), or the timeout passed; `recordFailure` says which |

A late report still moves the shown state on: a publisher that connects after
the timeout reads `live`. With no render node ever attached (a control plane
alone), nothing reports, and the shown state never claims `live` or
`recording`: it reads `failed` once the timeout passes. `streamFailure` and
`recordFailure` are `null` unless the state is `failed`.

Implementation note (v0.4): `busPeakDbfs` is a **peak-hold across a meter
window**, not an instantaneous sample. The engine's audio graph meters every
block (~33 ms) and holds the loudest value until the window closes, so a
transient shorter than a telemetry interval still reaches the operator — it did
not before, and a 0.4 s soundboard stab was reported about 3% of the time. Two
consequences for anyone reading these values *(v0.4.9 row 9: the second is amended)*: a peak may be up to one window old
by the time a tick carries it, and the window is closed on the engine's own
audio-block count rather than on the tick's wall clock, so the two can slide
relative to each other under load. ~~(so a window could close and be replaced
before any tick read it)~~ When two windows close between ticks, the tick
carries the loudest of both, so no window's peak is lost; a tick with no window
closed since carries the latest again (v0.4.9 row 9). The field answers "did
this bus peak, and how hot" — it is not a source of timing.

**`streamBaseFrame` (normative, new in v0.4.42 row 3).** While a stream
session exists and has encoded its first video frame, `streamBaseFrame` is the
master frame that frame was drawn for: the stream's PTS 0, from which every
later frame's timestamp counts. It is absent with no stream session and before
the first frame. It does not move on a redial (the stream's timeline continues
across one, §9.5). The live caption sidecar (§10.6) is timed from it.

### 10.1.1 Field ownership and the merge (normative, new in v0.3.2)

Two processes hold the truth for different fields, and the control plane is the single emitter. Ownership:

| Owner | Fields |
|---|---|
| Control plane | `showState`, `viewItem`, `previewItem`, `automationHold`, ~~`streamState`, `recordState` (as commanded)~~ `commandedStreamState`, `commandedRecordState` (as commanded), `streamState`, `recordState`, `streamFailure`, `recordFailure` (derived from the belief and the render node's report, v0.4.41 row 1), `engineRefusal` (the render node's last `directiveRefused`, held by the control plane, v0.4.41 row 2), `recordMinutesLeft` (derived from `recordSpaceMib`, v0.4.41 row 3), `directivesDropped` (directives a connected render node did not take since the control plane started, v0.4.44 row 2), `alerts` and `health` (§10.1.2, v0.4.8 row 8), `notThere` (v0.4.46 row 73: the items that would put the slate up now, §11.5.3) |
| Render node | `masterClockFrame`, `masterClockState`, `droppedFramesTotal`, `renderGpuTimeMs`, `decodeSessions`, `vramUsedMib`, `textureCacheUsedMib`, `streamBufferMs`, `streamBaseFrame` (v0.4.42 row 3), `streamDelayMs` and `streamDumps` (v0.4.46 row 14: while a stream runs delayed, its delay and its DUMPs; absent otherwise), `streamDrainLeftMs` (v0.4.46 row 15: after END STREAM on a delayed stream, ms until its audience has been sent the end and it closes; absent otherwise), `streamPlaces` (v0.4.46 row 42: while a stream runs, each place it goes to: `id`, its own `state`, its `trouble` while it has one, and `dropped`, the pictures it had no room for; absent for a stream on a `url` of its own), `recordSpaceMib`, `masterClockDriftMs`, `fallbackActive`, `fallbackBy` (v0.4.46 row 73: who holds the slate, §7.14; absent when nobody does), `degradationRung`, `qualityProfile` (effective), `audioUnderrunsTotal`, `audioDriftMs`, `busPeakDbfs`, `micClosed` (v0.4.46 row 38), `recordTapPath`, `recordTapReason`, `streamTransportState` (new in v0.4.6), `watchdogTripsTotal`, `watchdogClearsTotal` (new in v0.4.7), `readAheadMissesTotal`, `decodeFailuresTotal`, `unattributableDecodeFailuresTotal` (new in v0.4.8) |

**`qualityProfile` has two sources and one winner (clarified in v0.3.2).** The manifest declares a profile and Section 10.5 has the engine probe the hardware. These are different statements:

| Source | Meaning |
|---|---|
| `manifest.qualityProfile` | The **requested** profile — what the show asks for. |
| The render node's startup probe (Section 10.5) | The **effective** profile — what this hardware can actually sustain. |

The effective profile MUST NOT exceed the requested one: a show asking for `consumer` never gets promoted to `pro` because the machine is fast. The engine reports the effective profile in `engineTelemetry`, and the control plane emits that value when the engine report is fresh, falling back to the requested profile when it is stale or absent (with `engineConnected: false` already signalling why). A control plane running with no render node reports what the show asked for, which is the only honest answer available to it.

The render node reports its fields over `engineTelemetry` (Section 5.9.3) at 1 Hz. The control plane caches the last report with its arrival time and merges. When no report has arrived within the staleness threshold (default 2 seconds), the engine-owned fields report stub values and the tick carries `engineConnected: false`.

The emitted field shape is always complete. A telemetry consumer MUST never see a missing field, whatever the engine's state — an absent field and a stubbed field are different failures and only one of them is diagnosable.

### 10.1.2 The operator-signal lane (normative, new in v0.4.8 row 8)

The control plane holds beliefs about its outputs (`streamState`, `recordState`), and the render node reports what it is doing (`streamTransportState`). The two can contradict each other, and before this section nothing announced it. **The lane is the control plane's single list of what needs an operator.** It carries an alert for every contradiction and every unconfirmed command the control plane can see.

**Where it rides.** `alerts` and `health` are fields of the control plane's status snapshot. So the `stateChange` frame (§5.4.1), `system.status`, `GET /status` (§10.4) and the §10.1 tick all carry the same list. Both are control-plane-owned (§10.1.1) and always present: `alerts` is `[]` when nothing needs anyone, and an empty list means the conditions below were evaluated and are clear.

**An alert** is `{ id, severity, reason, since, auditEvent }`:
- `id` is stable for the episode, and the same condition never raises twice at once.
- `severity` is `info`, `warning` or `critical`.
- `reason` states what the control plane saw.
- `since` is the Unix time in milliseconds when the episode raised.
- `auditEvent` is the event its audit rows carry.

| `id` | Raised when | `severity` | `auditEvent` |
|---|---|---|---|
| `command.unacknowledged.stream`, `command.unacknowledged.record` | (b) below: an output command was not acknowledged within the window | `warning` | `command.unacknowledged` |
| `stream.divergence` | (a) below: a standing contradiction between belief and report | `critical` | `stream.divergence` |
| `outputs.held` | `show.stop` was not acknowledged, and its outputs are held (§5.9.5) | `warning` | `show.stopHeld` |
| `engine.notReporting` | no engine report within §10.1.1's freshness threshold. Measured from the latest of the last report, the last render registration and the control plane's start, once a render node has registered or while the show runs | `critical` | `engine.notReporting` |
| `audit.sinkFailed` | the audit sink, or the state journal, cannot be written (R18's fallback, below; v0.4.9 row 2) | `critical` | none |
| `audio.device` | a show is loaded and no output device carries program audio: the tick's `audioDevice` reads `absent` or `lost`. A configured null sink is not a fault. It never refuses a load (v0.4.8 row 15; the device-audio record's D6) | `warning` (`absent`), `critical` (`lost`) | `audio.device` |
| `audio.underrun` | with a device open, the engine's underrun count rose in 3 consecutive fresh reports (§8.10's sustained underruns); it clears after 10 quiet ones (v0.4.8 row 15) | `warning` | `audio.underrun` |
| `audio.loudness` | a show loaded, the program's short-term loudness more than 3 LU over the show's target (the tick's `audioAutoLevel.targetLufs`) in 10 consecutive fresh reports; it clears after 5 at or under that line (silence, at or under −70 LUFS, counts as under it: v0.4.39 row 2), or with no show loaded; a report with no reading counts neither way (v0.4.30 row 1, v0.4.39 row 2) | `warning` | `audio.loudness` |
| `audio.quiet` | a show loaded, the program's short-term loudness more than 6 LU under the show's target (the tick's `audioAutoLevel.targetLufs`) in 30 consecutive fresh reports (about 30 s); a report with no reading, or ~~under~~ at or under −70 LUFS (silence: nothing playing; v0.4.39 row 2: the report's `alertCountsReading` is false), counts neither way; it clears after 5 at or over that line, or with no show loaded (v0.4.36 row 1) | `warning` | `audio.quiet` |
| `audio.silent` | a show RUNNING, the program's short-term reading silence (at or under −70 LUFS, the tick's `alertCountsReading` false) in 15 consecutive fresh reports while the item on the View plays audio of its own (the tick's `viewItemHasAudio`; live inputs count); never while the View's item has none or `audio.device` is raised; it clears on the first counted reading, a take of an item with no audio of its own, `audio.device`, or the show leaving RUNNING (v0.4.39 row 4) | `warning` | `audio.silent` |
| `audio.settingsReset` | a new engine instance said hello (a restart) after the operator changed audio since the show's load (~~`audio.bus.set`~~, ~~`audio.duck`~~ *(re-applied, v0.4.46 row 55)*, ~~`guest.mute`~~, `audio.dynamics.set`, `audio.compressor.set`, `audio.analyzer.set`): ~~the resync carries no audio state, so~~ the engine plays the show's audio settings *(the faders and the mutes are re-applied, v0.4.46 row 38)*; the reason names each command and its count; it clears once each has been sent again, or at `show.load`/`show.unload`. Nothing is re-sent automatically (v0.4.38 row 1) | `warning` | `audio.settingsReset` |
| `item.failed` | The item on the View failed mid-play after the render node's retries, and the View holds its last frame: an `itemEvent decodeError` whose `detail` begins `held:`. Cleared when a take or a cut moves the View on, or the item is reset. | `critical` | `item.failed` |
| `ticker.notOnAir` | 2 s after the ticker last changed (a `ticker.*` command, `show.load`, `show.unload`, a TTL expiry or news) and after the render node registered, a fresh engine report's `overlayState.tickerOverrideItems` differs from the control plane's ticker count: a ticker change the render node did not apply. The reason names both counts. Cleared when they agree, or when the engine stops reporting (v0.4.9 row 5) | `critical` | `ticker.notOnAir` |
| `record.failed` | Believed `recording`, no record command or `show.stop` pending, and a fresh report received after the record anchor (the record command's acknowledgement or expiry, a resync's acknowledgement, the registration, `show.stop`'s acknowledgement or hold) reads `recordTake.state` `failed` (the take's record thread ended without a stop; the reason quotes the render node's) or `none` (no take at all: an engine restart). Nothing more is being recorded. Cleared when the take is stopped, or a fresh report reads the take recording (v0.4.9 row 6) | `critical` | `record.failed` |
| `record.lowSpace` | Believed `recording`, and a fresh report's `recordSpaceMib` is above 0 (0 is unmeasured) and under 1024 MiB. The reason gives the free space and the rough minutes left at the take's rate, and says the render node stops and finalises the take itself under 256 MiB. Cleared when the take is stopped or the space is back above 1088 MiB (v0.4.41 row 3) | `warning` | `record.lowSpace` |
| `record.guest` | Believed `recording`, and a fresh report reads the take `recording` with an entry in `recordTake.guests` whose `ended` is not null: that guest has no file of their own any more, or never had one. The reason names each and quotes why. The take itself goes on. Cleared when the take is stopped or fails, or no entry has ended (v0.4.46 row 94) | `warning` | `record.guest` |
| `engine.unidentified` | The render node runs a show this control plane cannot identify, and its resync is held (§5.9.4, case C; v0.4.10 row 2): the reason says why (another package or load generation, the journal not `RUNNING`, no package, an unreadable package, no journal). Cleared by the operator's `show.load` or `show.unload`, or the render node's disconnect | `critical` | `engine.unidentified` |
| `render.directiveDropped` | A connected render node did not take a directive: its connection was backed up (§5.9.4 rule 4; v0.4.44 row 2). The reason names the command and its `stateVersion`; what is on air may not match the control plane's belief until the node is resynced, which the control plane does as soon as the socket drains. Cleared when a render node applies a `show.resync` at or past the highest dropped `stateVersion` | `warning` | `render.directiveDropped` |
| `controlPlane.restarted` | The control plane restarted and adopted the running show (§5.9.4; v0.4.10 row 3): the reason names the show, the automation actions dropped, the rundown items marked `DONE`, and any recording disagreement. Cleared by the adopted show's end (`show.stop`, `show.load`, `show.unload`) | `info` | `controlPlane.restarted` |

**Two mechanisms, one question each.** Both are needed:
- **(b) Command confirmation.** `stream.start`, `stream.stop`, `record.start` and `record.stop`, when given no exact acknowledgement within §5.9.5's window (2000 ms), raise `command.unacknowledged`. A refused or skipped directive is never acknowledged: the render node acknowledges only a directive it applied. So the absence is the signal. `show.stop` is excluded, because it has its own exact wait and `outputs.held` is its surface.
  - The alert clears when the command is acknowledged late; when a later acknowledgement proves the command was processed (see below); on the operator's next command for that output; or when the render node stops reporting, whose alert then takes over.
  - A later acknowledgement proves processing because the render node applies directives in arrival order and the control plane sends at increasing versions (§5.9.6). A resync's acknowledgement proves nothing about a command, since the resync carries no output state.
  - A proof that arrives inside the window raises nothing, and (a) takes the episode over.
- **(a) Standing contradictions.** With no stream command or `show.stop` pending, the control plane compares its belief with a **fresh** engine report that **postdates the anchor**.
  - The anchor is the latest of two moments: when the engine is known to have processed the latest stream command or `show.stop`, and the connect or resync acknowledgement.
  - "Fresh" is §10.1.1's freshness threshold. "Postdates" means the report was received after the anchor.
  - This is the postdate witness of v0.4.8's R16 fix, held in-process: the control plane knows each report's receipt time and compares it directly.
  - ~~The comparison covers the stream only: the render node reports no record state.~~ *(§2c, v0.4.9 row 6: the render node reports its take, `recordTake`, and `record.failed` is the record's contradiction.)*

**The mapping** (CP belief × engine report × freshness × pending command):

| CP `streamState` | Engine `streamTransportState` | Report | Pending | Alert |
|---|---|---|---|---|
| any | any | any | an output command whose window elapsed unprocessed | (b) `command.unacknowledged.<output>` |
| `live` | `none` | fresh, postdating the anchor | none | (a) `stream.divergence`: the start did not take, or the render node lost the stream (a restart; a resync carries no output state) |
| `live` | `closed` | fresh, postdating the anchor | none, and no held stop | (a) `stream.divergence`: a refused restart. After its first stream the render node reports `closed`, not `none`, once the stream is gone; its publisher closes only on a stop |
| `live` | `closed` | fresh | a `show.stop` not acknowledged | `outputs.held`, not a divergence |
| `idle` | `live` or `reconnecting` | fresh | the stop not yet processed | (b) primarily: the stop did not take |
| `idle` | `live` or `reconnecting` | fresh, postdating the anchor | none | (a) `stream.divergence`: on air while believed idle |
| `live` | `live` or `reconnecting` | — | — | none: `reconnecting` beside `live` is §9.5's survival shape |
| `idle` | `none` or `closed` | — | — | none |
| any | any (the stale stub) | stale (`engineConnected: false`) | — | no divergence; `engine.notReporting` instead |

**`outputs.held`'s clearing rule (normative, new in v0.4.8 row 11).** The user's rule of 2026-10-17, verbatim:

> D2a, amended — the outputs.held clearing rule (both recommendations adopted):
>
> Part 1 — the real ack: the command's own late acknowledgement, or the acknowledgement of a later stop at-or-above — including the operator's stream.stop or record.stop from held. The engine acks a stop only while that output is still live, so either ack witnesses an actual stop.
>
> Part 2 — when no ack can come: the next accepted show.load or show.unload clears the alert, with a clear row that names the cause. Until then, it stands. The lane is not persisted, so a control-plane restart also clears it, as it clears everything.
>
> The relay's earlier option (iii) — a fresh report clearing the alert — is WITHDRAWN. Corrections still move belief (D2 unchanged); they do not clear alerts. Two failure modes: with the engine quiesced, no report ever comes and the clear never fires; with the engine healthy, a single transient none would correct held → idle and clear the alert while the stream stays live against the operator's intent — the witness dying to a blip. Belief answers "what is true"; the alert answers "is a command outcome unresolved". This rule keeps them separate.
>
> Amended clearing set for outputs.held: (i) the command's own ack; (ii) a later stop's ack at-or-above; (iii) an accepted show.load or show.unload, cause named in the clear row; (iv) control-plane restart, as for the whole lane. It stands in every other case — persistence is the witness working.

**Auditing on edges.** Every alert except `audit.sinkFailed` has an audit row (§10.7) when it raises and one when it clears, never one per evaluation.
- Each row is kind `command`, `command: "alert"`, and the alert's `auditEvent`.
- Its detail carries the alert's `id`, `edge` (`raised` or `cleared`), `severity`, `reason` and `since`, and a clear's `cause`.
- The lane is the live view; the audit file stays the record.

**Restart semantics.** The lane is never persisted.
- After a control plane restart it starts empty and is rebuilt as the conditions are evaluated. A condition that persists raises again, with a new raise row.
- An episode that outlived the process keeps its raise row and gets no clear row.

**R18's fallback.** When the audit sink itself cannot be written, the failure cannot be recorded there. `audit.sinkFailed` is the one alert with no audit row, neither raised nor cleared; its `auditEvent` is `null`. Its other surfaces are:
- the snapshot's `health: { auditSinkOk: false }`;
- one line on the control plane's stderr per failure episode.

It clears when the sink accepts a write. ~~What the control plane does after a failed write is unchanged here: that is R18's queued question.~~ *(§2c, v0.4.9 row 2.)*

**After a failed write** (R18's question; the user's ruling of 2026-11-16 23:45; v0.4.9 row 2):
- An on-air command (`view.take`, `view.cut`, `view.tbar` *(v0.4.46 row 9: its first move is a take)*, `show.stop`, `item.stop`, `record.start`, `record.stop`, `stream.start`, `stream.stop`, `stream.dump` *(v0.4.46 row 14)*, every `guest.*`, `audio.talkback` *(v0.4.46 row 11)*) whose audit row cannot be written is not rejected. It takes effect, its reply is the one it would have had, and `audit.sinkFailed` raises.
- A row with no command behind it (an engine item event, a belief correction, a resync, an automation outcome) is lost the same way, and never stops what it records.
- Any other command's reply is `E_ENGINE`.
- A new connection whose auth row cannot be written is refused with HTTP 503 and `E_DISK`; one already open is unaffected.
- A state journal (§5.1) that cannot be written raises `audit.sinkFailed` with its own `reason`; `health.auditSinkOk` stays the audit sink's.

**Additive.** The lane changes no belief field, no enum value, and no automation rule's input. `alerts` and `health` are not rule-nameable (§13.2). Promoting `held` into `streamState` ~~and `recordState`~~, and correcting a belief from a fresher report, are a later row's. *(§2c, v0.4.8 row 9: `held` joins `streamState`'s domain (§13.2), and `recordState`'s stays `idle` and `recording`, by the user's scope ruling of 2026-10-16; §13.2's exception 2 names its owner. Producing `held`, and the correction, remain spine B's implementing work.)* *(v0.4.8 row 10: the order the correction follows is §10.1.3's, below.)*

### 10.1.3 Belief precedence (normative, new in v0.4.8 row 10)

The control plane's belief about an output (`streamState`, `recordState`) and
the render node's report (`streamTransportState`) can disagree, and §10.1.2
announces it. This section says which one the belief follows. It is ratified
ahead of its implementation: R17 spine part B's implementing prompt owns it.
Until that lands, the belief follows accepted commands only, as it always has,
and the lane announces every contradiction. *(v0.4.8 row 11 builds it: §10.1.4.)*

**Two orders, split at dispatch** (the user's ratification of 2026-10-16).
- **Authority, before dispatch: an explicit operator action outranks an
  automation action.** The hold enforces it. While `automationHold` is true no
  trigger fires (§13.5), so no rule can answer the operator's hold, and an
  automation action meets the operator's preconditions and no more (§13.1).
- **Belief, after dispatch, in three tiers:**
  1. the latest accepted command for the output holds the belief until its
     acknowledgement. The operator's command and automation's are alike here:
     an automation action runs on the operator's command path (§13.1), and its
     directive is sent like any other;
  2. then a fresh engine report (§10.1.1's freshness threshold) that
     postdates that acknowledgement;
  3. then the stale belief.

  A belief that ranked an earlier operator command above a later accepted one
  would name an output the render node was told to leave. "Acknowledgement" is
  what §10.1.2's (b) accepts as proof that the command was processed: its own
  acknowledgement, or a later one.

**A window that ends a claim** (the user's pick (a), 2026-10-16). A refused or
skipped directive is never acknowledged (§10.1.2's (b)). So a command that gets
no acknowledgement within §5.9.5's window (2000 ms) loses its claim on the
belief when the window ends, and the belief resolves by the remaining tiers: a
fresh report, then the stale belief. The precision clause, verbatim (signed off
2026-10-17):

> Window expiry ends the command's claim on belief and raises the expiry
> alert where §10.1.2's (b) raises one, and does nothing else. The alert
> announces the fallback; it does not act on the claim. Expiry is not an
> acknowledgement: Amendment 4's "the command's own ack" stays exact, and the
> alert never auto-clears at window end. No engine change, no wire change, no
> ratified row amended.

*"Amendment 4" is PR #46's two-key amendment, recorded in
`docs/prompt-map-07-13.md`: §10.1.2's (b) names the command's own
acknowledgement "exact" and generalizes processing to a later one.*

- **Where (b) raises one.** At the window's unacknowledged end, (b) raises
  unless `engine.notReporting` owns the case. There the claim still expires,
  and with no fresh report to resolve to, the stale belief stands.
- **Outside the clause.** A command acknowledged inside its window, by its
  own acknowledgement or by a later one, was confirmed, not expired: the
  clause's trigger never fires. A command superseded inside its window by a
  newer command for the same output gave its claim to the newer one at that
  acceptance.

**A re-issue's claim** (v0.4.11 row 2). An output owed a re-issue to a
restarted engine (§5.9.4) is claimed from that engine's hello until the
re-issue goes out, as by a pending command: a restarted engine reports no take
and no stream until the starts reach it, after its resync, and those reports
describe outputs not yet re-sent, not outputs that failed. Under the claim no
report corrects the belief (§10.1.4), (a) compares nothing for the stream, and
`record.failed` waits. The claim passes to the re-issued start at its
acceptance (whose own window then runs), ends with an operator command on that
output or the show's lifecycle (`show.stop`, `show.load`, `show.unload`), and
expires after 10 s as a command's claim does at its window's end: the expiry
alert (`command.unacknowledged.<output>`, its reason naming the unapplied
resync) unless `engine.notReporting` owns the case, and only a report after
the expiry may correct the belief. The restart e2e measured 1.6 s from the
hello to the re-issue on the reference machine.

**A late acknowledgement cannot reclaim the belief** (signed off 2026-10-17),
verbatim:

> An acknowledgement arriving after its window's unacknowledged expiry is
> inert to belief: logged where the alert-clear writes its audit row, not
> applied. The dead claim cannot reclaim the belief. It still clears the
> expiry alert by §10.1.2's ratified late-acknowledgement rule.

**Not in this row.** Engine refusal acknowledgements would converge the belief
in milliseconds and give the audit lane cause attribution. They are a named
hardening candidate, at the price of a wire change, an engine change and a
§10.1.2 mapping-table amendment, with a row of their own sequenced after work
order 2.

### 10.1.4 Belief correction (normative, new in v0.4.8 row 11)

**The mapping.** With no live claim on the stream (§10.1.3), a fresh engine report (§10.1.1) that postdates the anchor (§10.1.2's (a)) sets `streamState` to:

| Engine `streamTransportState` | Belief |
|---|---|
| `live` | `live` |
| `reconnecting` | `live`: a redial is §9.5's survival shape, and the belief stays stable through a blip, as the lane does |
| `none` | `idle` |
| `closed` | `idle` |

**The landing.** A correction is a detection transaction: one `stateVersion` bump and one audit row, `belief.corrected`, whose detail is the field, `from`, `to`, the report's token and the report's age. It broadcasts no `stateChange` frame (§5.4.1: one per accepted command) and fires no automation `stateChange` trigger. Automation reacts to committed intent, through command-path transitions: acceptance, acknowledgement and window expiry. A rule meaning "the stream left the air" (`from: "live"`) therefore fires on live→held and on an accepted `stream.stop`, and never on a correction.

**`held` gives way on the precision clause's schedule.** The stop's claim stands inside its window. At expiry the claim ends, and a fresh report rules. The belief never insists on a state the engine contradicts after the claim has expired. The `outputs.held` alert is not the belief: it clears only by §10.1.2's clearing set for it (below), never by a correction.

**`held` is output-active.** `stream.stop` accepts `live` and `held`; `stream.start` refuses `held` with `E_FORBIDDEN_STATE`, naming the state. Every consumer of the belief enum handles `idle`, `live` and `held` explicitly, with no default fall-through.

## 10.2 Dropped-frame definition

A dropped frame is any VIEW frame not presented/submitted by its master-clock deadline.

Preview-only misses are not counted as live dropped frames but MUST be logged as preview misses.

## 10.3 Watchdog

The render node MUST implement a frame watchdog. It watches **video** frames:
an audio fault is reported through Section 8.10 and never activates the
fallback slate.

*Rewritten in v0.4.7 (§2c), on the user's decision (b) of 2026-09-27, which
followed Prompt 11 WU5's finding. The section read:*

> ~~If the render loop misses a deadline by more than: `1 frame` the watchdog
> MUST: 1. log fault, 2. increment fault counter, 3. activate fallback slate if
> the fault affects VIEW.~~

*The tree never read it that way, and it differed in both directions (WU5,
pinned by prompt04's `one_frame_late_by_one_and_a_half_budgets_does_not_trip_the_watchdog`
and `three_frames_each_late_by_under_one_budget_trip_the_watchdog`). A frame late
by 1.5 budgets did not trip, and three frames each late by under one budget did.
There was also no fault counter, and the slate never came down. The text below
writes the accumulation as built and adds the two missing mechanisms.*

**The trip (normative, rewritten in v0.4.46, row 73).** For each View frame that
misses its deadline, the watchdog counts `ceil(late ÷ budget)` missed frames.
`late` is how far past the deadline the frame was submitted, and `budget` is one
house frame. It looks back over the last **3 s** of the show, in frames drawn
and missed. When at least **5 of 6** of them were missed, the View has all but
stopped: it moves less than five times a second. The next late frame then trips
the watchdog. One frame counts for at most a third of the 3 s, so a single frame
never trips it, however long it took: it is over when it is drawn. A show that
only looks poor, at ten pictures a second for as long as it may be, goes on.

*What stood here until v0.4.46 row 73 (the counts summed over consecutive late
frames, tripping above 2) put the slate up for a tenth of a second of trouble,
and held it for a second or more: worse for the viewers than what it covered.
It read:* ~~The counts are summed over consecutive late frames, and an on-time
frame resets the sum to zero. When the sum exceeds **2**, the watchdog trips.
Both directions follow, and both are pinned:~~

- ~~A single frame late by more than two budgets trips on its own.~~
- ~~A single frame late by more than one budget and at most two does **not**
  trip: it counts 2, and 2 is not above 2.~~
- ~~Three consecutive frames, each late by at most one budget, trip on the third,
  although none misses its deadline by more than a frame.~~

**A machine that stood still (normative, new in v0.4.46, row 43).** Time in
which the whole engine stood still is not part of `late`. Such a frame counts
one missed frame, as any late frame does, and what it did not draw is counted
as dropped (§10.2). The program was as good after that moment as before it,
and a slate would only take it away for the second the recovery needs. The
engine tells the two apart by a thread that does nothing but sleep: a frame
whose own work is too long leaves that thread running. Without that thread
nothing is left out, and the frame is late by all of its time.

**On a trip** the watchdog MUST:

1. log the fault;
2. increment its fault counter, `watchdogTripsTotal` on the §10.1 tick, once
   per trip;
3. activate the fallback slate on the View.

A trip is one fault until it clears. Late frames while the watchdog holds the
slate do not trip it again.

**Recovery (normative).** After **K = 30 consecutive on-time View frames**, the
watchdog MUST clear the slate it activated, log the recovery, and increment
`watchdogClearsTotal`. K is one second at 30 fps, and it is the same evidence
on which §10.5's ladder restores to nominal. Any late frame restarts the run,
and one on-time frame clears nothing. ~~The clear threshold sits an order of
magnitude above the trip, so the slate cannot alternate with the program at
frame rate.~~ What went before is then forgotten: another trip takes 3 s again
(v0.4.46 row 73).

**The watchdog releases only its own slate.** A slate held by another source —
the operator's `view.fallback`, a resync snapshot that says so, or a View render
failure — stays on air through the watchdog's recovery.

**Release parity (normative, new in v0.4.7, PR #34's fix round).** When the
control plane clears `fallbackActive`, the operator's slate (`view.fallback`, a
resync that says so, or a render failure) is released wherever that clear
reaches the engine. The engine has ~~three~~ ~~four~~ five release points:

1. a take or a cut (§13.4.1);
2. a `show.load`;
3. a resync that reports `false`;
4. a `show.unload` (v0.4.44 row 3);
5. a `view.fallback` with `on: false` (v0.4.46 row 73).

A resync is a replay of the control plane's state, not a place where the
control plane clears the flag. It is how a take or a load the engine missed
reaches it.

~~**The gap, stated.** The control plane also clears `fallbackActive` in
`unloadPackage` (`state.ts`, line 417 at `99586ee`, on `show.unload`), and that
clear does not reach the engine: `show.unload` has no engine route, so the
directive is ignored. After an unload with no following load:~~

- ~~The old View stays on air: the last item, or the slate if one was held.~~
- ~~The engine's tick keeps reporting its `fallbackActive`.~~
- ~~With no package loaded there is nothing to take. Recovery is the next
  `show.load`, or a resync that reports `false`.~~

~~Routing `show.unload` to the engine is queued (`docs/prompt-map-07-13.md`,
Prompt 11): *"route `show.unload` to the engine, clearing its package, View,
preview and `Held`, so an unloaded show goes off air."*~~

**The gap, closed (v0.4.44 row 3).** `show.unload` has its engine route: the
engine drops its package, clears the View, the preview and the overlays,
releases the operator's slate and lifts the fade, so an unloaded show goes off
air. A resync that names no package does the same for an unload the engine
missed.

The watchdog's slate has exactly one release path, its recovery (K on-time
frames), and none of the operator's releases touches it: new content does not
cure lateness. A render failure that persists re-engages the slate on its next
failed frame, after any release.

*Reworded before ratification (§2c), twice.*

- **First,** in PR #34's fix round. The paragraph read: ~~"**Each slate source
  has exactly one release path** … The operator's slate … is released by a take
  or a cut (§13.4.1), exactly as the control plane's `take` clears
  `fallbackActive`."~~ The two-key pass of 2026-09-29 found the control plane
  clearing the flag in two more places the engine did not follow,
  `loadPackage` / `unloadPackage`, and a resync did not release it. A new show
  aired under the old show's slate.
- **Then,** in the last round. The rewrite read: ~~"… is released exactly
  where the control plane clears `fallbackActive`: a take or a cut (§13.4.1),
  a `show.load`, or a resync that reports `false`."~~ The re-pass (T-1) found
  "exactly where" false for `unloadPackage`. A resync is a replay, not a clear
  site.

**A panic on one engine thread does not take the others with it (v0.4.44
row 10).** The engine's threads (render, tick, audio, record, stream,
commands, telemetry) share its state through locks. A lock held by a thread
that panics is poisoned, and every later taker that unwraps it panics too:
one panic on any thread spread, lock by lock, until the render thread went
down and the show went black. Every lock in the engine's own code is taken
so that a poisoned one is taken all the same, as the panicking thread left
it; the poison is cleared, and the recovery is counted and logged at `error`
with where it was taken. The panic itself is still logged where it happened.
And the record path's CPU readback of the View (§12) can fail without a
panic: a copy not mapped within its bounded waits (5 s each) skips that
frame of the take, counted at its own skip path (`readback`) with its wait
charged to the take, where it used to panic the render thread.

## 10.4 Health endpoint

The control plane MUST expose:

```text
GET /nbe/v0.3/status
```

Response MUST include:

1. show load state,
2. master clock state (`masterClockState`: the render node's own, §10.1, v0.4.15 row 1),
3. render node health,
4. stream health,
5. recording health,
6. preflight state,
7. ~~last error.~~ the operator-signal lane, `alerts` (§10.1.2), and `health`. *(§2c, v0.4.8 row 8: "last error" was a single slot that only preflight writes, one error overwriting another. The lane is the general surface. `lastError` stays in the response for compatibility, written by preflight alone.)*

## 10.5 Quality profiles and the degradation ladder

The engine probes hardware at startup and selects a named quality profile:

```text
potato | consumer | pro | reference
```

The probe selects the **effective** profile, capped by the manifest's requested profile (Section 10.1.1). The engine reports it in `engineTelemetry`; the control plane does not second-guess it.

Normative yield order under sustained load:

1. Preview frame rate.
2. Loop caches evict to streaming.
3. Effect quality.
4. Multiview tiles.

The View MUST NOT be degraded. Telemetry MUST expose the current ladder rung as `degradationRung`.

**Rung 2's domain: loops not on air (normative, new in v0.4.7).** "Loop caches
evict to streaming" evicts only loops that are **not feeding the View**. The
clause above is why: evicting the loop on air would freeze the View, and no
eviction may. An off-air loop — the preview's, a prerolled one — sheds its
cache under rung 2. It is re-acquired on the next take that puts it on air, or
on preroll once the pressure has cleared. Each shed and each re-acquire is
observable: `degradationRung` reports rung 2 on the §10.1 tick, and the engine
records and counts each shed and re-acquire.

The ladder is climbed in order. Rung 2 is reached only from rung 1, when rung 1
was in force and the View kept missing deadlines. That pressure is sustained
but not necessarily consecutive: under consecutive misses the §10.3 watchdog
puts the fallback slate on air before rung 2 could act.

~~Rung 2 does not stream: this build has no runtime streaming decode.~~ Rung 2
does not stream a loop: a loop has no runtime streaming decode. *(§2c, v0.4.8
row 12: clips now stream, §12.8.1.)* A shed loop
is re-uploaded from its decoded frames, which is why the domain is off-air
loops only.

**Rung 2 and clips (normative, new in v0.4.8 row 12).** An off-air clip's head
and window are shed as an off-air loop's ring is, and its read-ahead stops. A
take or a preroll re-acquires it: the head is re-uploaded from its decoded
frames, and the window is re-primed by the read-ahead. The View's clip is never
shed, by the same clause. A policy that shrinks a clip's K under pressure is
deferred, and not part of this row.

## 10.6 Coverage additions

- **Multiview**: operator grid render target composited from existing textures: view, preview, source thumbnails, meters, tally borders.
- **Snapshots**: named, recallable state of the entire View, including overlay visibility.
- **Markers**: rundown bookmarks that double as recording chapters.
- **Tally**: live-source indication (borders/labels), operator- and talent-facing.
- **Captions**: WebVTT-class sidecar output alongside the stream. Later burn-in uses a dedicated Overlay element on the DSK level (Section 25). *v0.4.42 row 2:* `caption.cue` (§16.11) puts a caption up while a take records; the take's cues are written as WebVTT to `<take>.vtt` beside the take's file, timed from its first frame, one cue on screen at a time. *v0.4.42 row 3:* alongside the stream, the control plane serves the show's cues as WebVTT at `GET /nbe/v0.3/captions.vtt`, timed from the stream's first frame (`streamBaseFrame`, §10.1). *v0.4.42 row 4:* an item's `captions[]` (the schema's `Item.captions`) air with the item: each at `atFrame` frames from the item's start, ending where the item leaves the View (the next take, the operator's fallback, `item.stop`) or where a timed item ends, if that is sooner than its own length. Both documents carry them. *v0.4.46 row 83:* and the stream itself, for its viewers, when `captions.set` has them on: CEA-608 channel CC1 in the pictures' SEI user data, put in as each picture leaves for its place. What a DUMP dropped is in neither the stream nor the live document. *v0.4.46 row 85:* and what the operator says, written down as it is said (§10.6.1).

### 10.6.1 What is said, in words (normative, new in v0.4.46 row 85)

1. Speech is written down only while `captions.set` has `hear` and the show runs. `hear` is off until the operator turns it on, and is kept as the rest of `captions.set` is. It is theirs alone: a show's rules and its deck keys may have captions on, and are refused with `hear`, by preflight, by the control plane (`E_AUTH`) and by the bridge (§16.9b). The words themselves go to a client that may send `captions.set`, and to no other.
2. What is written down is the microphone's bus after its fader, its mute and talkback, and nothing else: not what is said into a muted microphone, not what is said to a guest alone, not a clip, a guest or a web page.
3. A program of its own does it, named by `NBE_SCRIBE_BIN`, on the show's Mac and behind everything the show does (`nice`). No speech leaves the Mac for it: a service elsewhere would have heard what a DUMP takes out. It reads 16-bit samples, one channel, 16 kHz, from its standard input until that closes, and writes a JSON line for each thing: `{"on":"ready"}`; `{"on":"word","word","at","len"}`, in samples since the first it was given; `{"on":"pause"}`; and once a second or more often `{"on":"heard","at"}`, how far it is. Other lines are not read.
4. The mixer waits for nothing here. A program that takes nothing in loses the oldest of what waits. One that has not said how far it is for 10 s (60 s at its start) is ended, and one that ended is started again, after 1 s and then after twice as long each time, up to a minute.
5. A word's time is the show's sample it began at. Words are captions of at most two rows of 32 letters: whole at the end of a sentence, at a pause, when the next does not fit, or 3 s after its first word. Each is a `caption.cue` with its `words` (§16.11), of no `stateVersion` of its own, and while neither a take nor a stream runs there is none.

## 10.7 Abuse and moderation model (first-class)

This is a worker-network broadcast system; assume hostile attention.

1. **Guest links**: JWT-signed, expiring, limited-use, revocable by `jti`. Revocation takes effect on the control plane immediately.
2. **Ticker**: rate limiting on RSS and manual injection (flood protection). RSS text remains sanitized display text, never markup (Assumption 13).
   Limits are per connection and per command family: 10 at once, 5 a second. A control held by a hand (`view.tbar`, `audio.bus.set`, `audio.sceneLevel.set`, `element.set`) is a family of its own, 60 at once and 60 a second *(v0.4.46 row 32)*: twice what an operator surface sends while it is dragged, so a drag is not refused and does not use up the room of the command that follows it. What a board reads by itself as the show changes (`show.getState`) has the same room of its own *(v0.4.46 row 40)*.
3. **Call-ins**: guest admission is always producer-gated; there is no anonymous path to air.
4. **Audit log**: append-only structured JSON log of all control-plane actions and auth events, retained locally.

### 10.7.1 Audit record shape (normative, new in v0.3.2)

"Structured JSON" is not a contract for an artifact that exists to be read after an incident. One JSON object per line, append-only:

| Field | Required | Meaning |
|---|---|---|
| `ts` | yes | Unix milliseconds. |
| `kind` | yes | `command` \| `auth` \| `automation` \| `engine`. |
| `outcome` | yes | `ok` \| `rejected`. |
| `role` | yes | The role the token resolved to; `null` for a failed handshake. |
| `tokenId` | yes | A stable non-reversible token identifier (e.g. a truncated hash). The token itself MUST NOT be logged. |
| `remote` | auth records | Peer address. |
| `requestId` | command records | The envelope `id`. |
| `command` | command records | The canonical command name. |
| `rawCommand` | when aliased | The deprecated name as sent (Assumption 17). |
| `errorCode` | rejected records | The Section 16 code. |
| `stateVersionBefore` / `stateVersionAfter` | command records | The version either side of the attempt. |
| `intentSource` | no | `adapter/profile:intent` (e.g. `companion/xl-a:take-1`), format-enforced by the server. Records which physical intent produced a command; two identical state changes from different sources differ only in this field. Absent means a software/direct command. New in v0.4.1. |
| `reason` | rejected auth | Why the handshake failed — this detail belongs here, never in the response to the peer (Section 5.3). |

Every attempt is recorded, not every success: **rejected commands, role denials, and failed handshakes MUST be written**. An audit log that contains only permitted actions cannot answer the question it exists for. Automation actions are recorded with `kind: "automation"` (AC-25 §4).

Retention is local and operator-controlled. The log MUST be durable across a control-plane crash to the same degree as the show state: an implementation that buffers audit records in memory and loses them on abnormal exit does not satisfy this section. If the configured destination is unavailable at boot, the control plane MUST refuse to start rather than run unaudited.

## 10.8 Failure UI

Operator UI MUST show:

| State | Color/indication |
|---|---|
| READY | neutral/gray |
| ARMED | yellow |
| LIVE | red |
| PLAYING | green |
| MISSING | flashing red outline |
| ERROR | red banner |
| FALLBACK | full-screen warning |

---

# 11. Cross-cutting concern — Master clock

## 11.1 Authority

There MUST be one master show clock.

All of the following MUST derive timing from it:

1. video playout,
2. audio playout,
3. graphics animation,
4. ticker scroll,
5. transitions,
6. recording timestamps,
7. telemetry frame numbers,
8. loop phase.

## 11.2 Clock source

The master clock MUST be based on a monotonic system clock.

It MUST NOT use wall-clock time as its primary source.

Wall-clock time MAY drive the `clock` element, but not frame scheduling.

## 11.3 Clock epoch

The master clock epoch is set by:

```text
show.start
```

After start:

```text
masterTimeSeconds = monotonicNow - epoch
masterFrame = floor(masterTimeSeconds * houseFrameRate)
```

For 30 fps:

```text
masterFrame = floor(masterTimeSeconds * 30)
```

## 11.4 Clock states

| State | Meaning |
|---|---|
| `STOPPED` | no frame advancement |
| `RUNNING` | normal show clock |
| `HELD` | operator freeze, emergency |
| `SLAVE` | optional future sync to external timecode |

v1 MUST implement `STOPPED` and `RUNNING`.

## 11.5 Drift policy

### 11.5.1 Local deterministic sources

For local sources:

```text
audio/video sync MUST remain within ±1 frame of the master show clock over a 30-minute show.
```

Local sources include:

1. preloaded clips,
2. background loops,
3. alpha loops,
4. graphics,
5. local camera capture,
6. soundboard audio,
7. music bed,
8. recording output.

If drift exceeds one frame, the engine MUST log and correct by adjusting audio presentation or dropping/holding non-critical frames. It MUST NOT allow unbounded drift.

### 11.5.2 Remote guest sources

Remote guest sources are asynchronous.

For guest sources:

```text
guest audio and guest video MUST be internally synchronized to the guest ingest timeline within ±1 frame.
```

But:

```text
guest stream offset relative to the NBE master clock MAY be arbitrary.
```

Guest sources MUST NOT be forced to the master clock in a way that breaks guest A/V lip-sync.

### 11.5.3 Guest video frame-selection policy

Guest video MUST use:

```text
hold-latest-complete-frame
```

At each VIEW frame deadline, the compositor MUST use the most recent completely decoded guest frame available.

If no new complete frame has arrived, the compositor MUST repeat the previous guest frame.

If no guest frame has arrived for more than:

```text
3000 ms
```

(500 ms until v0.4.46 row 73: a cable that is touched, or a phone that dozes,
is back within a second or two; its last picture stays until then)

the guest element MUST display a placeholder.

If the guest element is the only meaningful view source and no placeholder is available, the engine MUST activate fallback slate.

**These 3 s are the show's (normative, v0.4.46 row 43).** For a camera as for a
guest, they are counted while the render loop runs and looks for a frame: one
look counts for 100 ms at the most. A machine that stands still takes the
capture with it, so time in which nothing was drawn MUST NOT count as a source
that is lost. A source that gives nothing off the View is counted there too, and
is lost at once when it is taken.

*As built (v0.4.45 row 1):* a guest layer that fills the frame is the only meaningful source, and its loss takes the slate; a guest in a box draws nothing until frames arrive, and the View stays on air. No placeholder picture is drawn yet. *v0.4.46 row 73:* a camera goes by the same rule: one that fills the frame takes the slate, one in a box keeps its last picture. The §10.1 tick's `liveInputs` lines say `lost` for each source that gives no picture by this judgement, on the View or not.

**A source that is not there is not taken by accident (normative, v0.4.46 row 73).** The control plane knows from those lines which items would put the slate up at once: those whose picture is filled by a camera or a guest that is lost, or by a guest who has not joined. The client tick lists them in `notThere`, `{ itemId, sources }` each. `view.take`, `view.cut` and the first move of `view.tbar` MUST refuse such an item with `E_FORBIDDEN_STATE` and `details.notThere`, unless a take or a cut says `anyway: true`. Without a report of the render node nobody knows, and nothing is refused.

Guest video SHOULD sync to guest audio presentation time, not to master clock.

## 11.6 Command timing

Commands take effect at the next safe frame boundary unless the command specifies immediate emergency behavior.

TAKE MUST begin no later than the next frame boundary after acceptance.

## 11.7 The Mac stays awake (normative, new in v0.4.46 row 47)

The engine MUST hold macOS's `PreventUserIdleDisplaySleep` assertion, which
keeps the display on and the Mac from idle sleep, while any of these is so:

1. the show's clock runs,
2. a stream or a recording is open, also after the show has stopped,
3. a web page is open (§16.9a), on the air or not.

It MUST let go of it within seconds after none is. It MUST NOT change a power
setting of the Mac. A refusal by macOS is logged and stops no show. Sleep that
somebody asks for (the lid, the Apple menu) and an empty battery are not held
off.

---

# 12. Cross-cutting concern — Deterministic loops

## 12.1 Loop function

All loops MUST be pure functions of the master clock.

For a loop with:

```text
periodFrames = P
t0Frames = t0
```

the source frame index for master frame `F` is:

```text
sourceIndex = (F - t0) mod P
```

If negative in pre-roll, use mathematical modulo producing non-negative index.

No loop restart event is permitted.

No loop boundary may be distinguishable from any other frame unless the source content itself differs.

## 12.2 Loop cache policy

Each loop asset MAY define:

```json
{
  "periodFrames": 300,
  "t0Frames": 0,
  "cachePolicy": "auto",
  "vramBudgetMib": 128
}
```

Cache policies:

| Policy | Behavior |
|---|---|
| `auto` | engine decides |
| `vram` | attempt full VRAM residency |
| `stream` | stream from disk/decoder |

## 12.3 Cache texture formats

The loop cache MUST declare a texture format.

Default formats:

| Content | Default format | Bytes per 1080p frame | Approx MiB/frame |
|---|---|---:|---:|
| opaque video loop | NV12 / equivalent 4:2:0 | 3,110,400 | 2.97 |
| alpha loop conservative | RGBA8 | 8,294,400 | 7.91 |
| alpha loop planar | NV12 + alpha | 5,184,000 | 4.94 |
| optional compressed | BC7 | 2,073,600 | 1.98 |

Alpha loops require an alpha plane. Relative to opaque NV12, planar alpha roughly doubles memory cost. RGBA8 is the conservative default.

BC7 is optional and MUST only be used if:

1. the asset was precompressed offline,
2. the GPU supports BC7 sampling,
3. the engine validates quality acceptable for broadcast.

Implementation note (v0.2.1): literal NV12 texture support in `wgpu` is limited. Implementations SHOULD use two-plane YUV — `R8Unorm` for Y and `Rg8Unorm` for UV — with a shader-side BT.709 conversion matrix. "NV12" in this document means that or an equivalent 4:2:0 planar representation.

Implementation note (v0.4): the ladder is normative but not yet built. The engine decodes to RGBA8 on every path, so **every loop is held as RGBA8** — the ones declaring `nv12`, `nv12Alpha` or `bc7`, and equally the ones declaring nothing, which take `auto` and would otherwise land on the NV12 rung. ~~Preflight's §12.11.1 arithmetic plans the format the manifest asked for, because a resource report answers the question the manifest asked — which means **any loop whose planned format is not RGBA8 makes `vramDemandMib` an under-estimate of what this engine will actually hold, and may report a loop as VRAM-resident that the engine will stream.** Two worked cases: a 200-frame 1080p loop declaring `bc7` with `vramBudgetMib: 512` reports 396 MiB resident where the engine holds RGBA8 and streams; a 60-frame 1080p loop declaring **no** `textureFormat` reports 178 MiB as NV12 where the engine holds 474 MiB. The undeclared case is the default case, so this applies to most loops, not to an exotic few. Until the ladder is implemented, the smaller number is not the safe one. Closing this is the format ladder's own work, tracked with §12.6's clamp.~~ *(§2c, v0.4.8 row 13. The struck passage was true of preflight until that row. Its 474 MiB holds only at a budget of 475 MiB or more: at §12.4's default the engine holds 32 of those 60 frames, 253.1 MiB, and plans the loop as streamed. Its `bc7` case, by the same plan's cap, holds 64 frames, 506.3 MiB.)*

**Implementation note (v0.4.8 row 13): until the ladder lands, every loop is held and planned at RGBA8.** Preflight plans each loop at the format the engine holds, not the one it declares, so §12.5's verdict and §12.11.1's charge describe this engine. A loop declaring `nv12`, `nv12Alpha`, `bc7` or nothing is planned as RGBA8. The report says so in words (`resources.residencyNote`, §19.2.1). The worked case, the 60-frame 1080p loop declaring no `textureFormat`, measured on the engine and now reported as it holds: 474.6 MiB at `vramBudgetMib: 512`, where preflight reported 178 MiB; 253.1 MiB at the default budget, the 32 frames the engine holds, where preflight reported 178 MiB VRAM-resident. With `cachePolicy: "vram"` at the default budget it now fails §12.5, which it passed, and at the default budget it is refused whatever its `cachePolicy` (§12.5's note, R23). The ladder, when it lands, restores declared formats, and this note goes with it. Closing it is the ladder's own work, tracked with §12.6's clamp.

## 12.4 Budgets

Default MVP budgets:

| Budget | Value |
|---|---:|
| absolute short-loop frame cap | 900 frames |
| default per-loop budget | 256 MiB |
| default total short-loop budget | 512 MiB |

The 900-frame cap is necessary but not sufficient.

A loop is VRAM-resident only if all of the following are true:

```text
periodFrames <= 900
periodFrames <= maxFramesByBudget
totalShortLoopCache <= totalBudget
device working set allows allocation
```

## 12.5 Frame budget formula

For a selected texture format:

```text
frameCostBytes = textureBytesPerFrame
frameCostMiB  = frameCostBytes / (1024 * 1024)

maxFramesByBudget = floor(effectivePerLoopBudgetMiB / frameCostMiB)
```

A loop is VRAM-resident only if:

```text
periodFrames <= maxFramesByBudget
```

Otherwise it MUST be streamed, unless `cachePolicy: vram` is mandatory, in which case preflight MUST fail.

*Implementation note (v0.4.8 row 13, R23; the user's ruling of 2026-10-19).* This engine does not stream loops (§10.5's note), so "it MUST be streamed" has no implementation here. A loop its budget cannot hold freezes: the engine holds its budget's frames and draws the last of them for the rest of every period. Until loop streaming or §12.3's ladder lands, preflight refuses such a loop whatever its `cachePolicy`, never with a warning, and the refusal names the freeze and the remedies: raise the budget (when some budget holds the loop; §12.4's total caps every declaration), shorten the loop, or wait for the ladder or loop streaming. A mandatory `vram` loop keeps its §12.5 refusal, which names the freeze too.

Example caps at 1080p with 256 MiB per loop:

| Format | Max frames | Approx duration at 30 fps |
|---|---:|---:|
| NV12 opaque | 86 | 2.87 s |
| RGBA8 alpha | 32 | 1.07 s |
| NV12 + alpha | 51 | 1.70 s |
| BC7 | 129 | 4.30 s |

The 900-frame allowance is dead code for full-screen RGBA loops and MUST NOT be interpreted as sufficient.

## 12.6 Apple unified-memory rule

On Metal/Apple Silicon:

```text
effectivePerLoopBudgetMiB =
    min(
      manifest perLoopBudgetMib,
      engine default perLoopBudgetMib,
      deviceSafeBudgetMib
    )
```

`deviceSafeBudgetMib` MUST be derived from:

```text
MTLDevice.recommendedMaxWorkingSetSize
```

The engine MUST reserve working set for:

1. view/preview render targets,
2. live camera textures,
3. guest textures,
4. fallback slate,
5. encoder interop surfaces.

Loop cache MUST NOT exceed the remaining safe budget.

If `vramBudgetMib` exceeds device safe budget, the engine MUST clamp it and log a warning.

## 12.7 VRAM ring buffer

VRAM-resident loops MUST use a texture ring buffer or texture array.

Frame selection:

```text
textureSlot = sourceIndex mod P
```

There MUST be no decoder restart at loop wrap.

## 12.8 Long-loop streaming

Long loops MUST use double-buffered read-ahead.

Minimum read-ahead:

```text
max(2 * GOP length, 60 frames)
```

Wrap policy:

1. Before loop end, pre-stage decoder/seek for frame 0.
2. Maintain next-window buffer.
3. Wrap MUST NOT block the render thread.
4. If wrap read-ahead fails, the loop element MUST fall back to frozen frame or fallback slate if live.

### 12.8.1 Clip read-ahead (normative, new in v0.4.8 row 12)

§12.8 governs loops. A **plain clip**, a video asset with no declared loop,
plays once, and it MUST play its full length:

1. **The head.** The engine decodes a clip's first `H = 30` frames at
   `show.load` and keeps them resident for the life of the load. A take draws
   frame 0 at once, and a re-take never waits on a decoder.
2. **The window.** Past the head, the engine keeps a read-ahead window of
   `K = 2 × GOP` frames, in frames, where GOP is the house format's keyframe
   bound (§6.2: at most 30 at 30 fps), so `K = 60` at house format. The window
   is primed at `show.load` with frames `[H, H + K)` and is refilled as the clip
   plays. A clip no longer than `H + K` frames is wholly resident and never
   streams.
3. **Pacing by occupancy, never by the wall clock.** The decoder may produce
   frame `j` only once its window slot is free, that is once the draw has
   passed `j − K`. Which frame shows remains a pure function of the master
   clock (§12.1). The read-ahead decides only whether that frame is resident.
4. **The miss policy, `readAheadMiss`.** If source frame `i` is not resident
   when the layer is drawn, the layer shows the highest-indexed resident frame
   below `i`, the last frame drawn in steady play. A miss on the View is
   counted (`readAheadMissesTotal`, §10.1). A Preview miss holds the same way
   and is not counted, as §10.2 counts no preview miss as a dropped frame. The
   render thread MUST NOT block on the
   decoder, and a clip layer MUST NOT draw black before the clip's end. The
   hold is the miss policy, not playback.
5. **The end.** A clip's length is its video track's duration times its
   nominal frame rate, rounded, from the container's metadata at load. It is
   not the count of frames decoded. At a source index at or past the length,
   the clip has ended: on the View its layer holds the clip's last frame while its item stays on the View (a take or a cut releases it; its audio ends with the clip), and on the Preview it is not drawn. *(v0.4.46 row 84:* a clip can say otherwise, §12.8.2.*)*
6. **Audio is unchanged.** A clip's audio is decoded whole at `show.load`
   (§8.4). The read-ahead governs picture only, and with it picture and sound
   agree for the clip's full length.
7. **Bytes.** K is fixed in frames. A YUV window would cut each frame's bytes
   (1080p: 7.91 MiB as RGBA8, 2.97 MiB as NV12) and change nothing else; it is
   not part of this rule.
8. **A found loop** *(v0.4.46 row 44)*. A video found in the place of a missing
   loop (§16.4a (11)) is read ahead as a clip is, and goes round: at its last
   frame it is read from its first again, which the head has. It holds no
   decoder while nothing on either monitor shows it. `loop.periodFrames` and
   `cachePolicy` were the missing file's, and do not count for it.

### 12.8.2 When a video begins, and its end (normative, new in v0.4.46 row 84)

1. **A video plays from its first picture each time it is shown.** With its
   scene, it begins with its scene (§12.1). Switched on in a scene that is on a
   monitor already, by itself, with its group or with the scene it is in, it
   begins with the first frame that shows it, picture and sound, and so does
   one that has another file from now on. How much of it is to be seen
   (`opacity`, `transform`) is another thing: one faded to nothing plays on.
2. One that is switched off is neither read nor heard, and nothing of it goes
   on in secret.
3. On the Preview a clip waits on its first picture (§7.9, v0.4.46 row 4), and
   so does one switched on in a scene that is stopped (`item.stop`).
4. **`atEnd` is what a clip does after its last picture:** `stay`, that picture
   stands (§12.8.1 rule 5, and what a clip does that says nothing); `hide`, it
   goes as it leaves a scene (§7.4), in that time, with the frame it is in;
   `again`, it is played again from its first picture, picture and sound
   together, though its sound be shorter or longer. On the Preview none of
   these is to be seen before the clip is played there. No other kind has an
   `atEnd`.
5. One that has gone at its end is still switched on: the control plane knows of
   it by the render node's `clips` (§5.4.1). `element.toggle` without a
   `visible` shows it again, and `visible: true` on a clip that is over plays it
   once more, whatever it does at its end. On one that still plays, it changes
   nothing.
6. An item made on the board is as long as the clip it is of (§16.4a); one whose
   clip is played `again` has no length, and comes to no end by itself. A length
   that the package gives an item stands.
7. A render node that starts anew has each clip where it was: `show.resync`
   carries `clips` as the last one said them.
8. A clip whose file does not say how long it is has no end that anybody knows:
   its last picture stays whatever its `atEnd` says, and it is not among `clips`.

## 12.9 Loop metadata precedence

If both `asset.loop` and `element.loop` exist:

```text
element.loop overrides asset.loop
```

If `element.loop` is absent:

```text
asset.loop is used
```

If neither exists and element kind is `videoLoop`, preflight MUST fail.

Preflight MUST validate the effective loop against the actual asset duration.

Effective loop texture-format resolution order:

```text
element.loop.textureFormat
asset.loop.textureFormat
engine default
```

## 12.10 Loop preflight

Preflight MUST verify:

1. `expectedDurationFrames == loop.periodFrames` if both present.
2. first frame decodes,
3. last frame decodes,
4. wrap index is valid,
5. no audio gap if loop has audio,
6. no VFR.

Preflight MUST report per loop:

```json
{
  "assetId": "globe_loop",
  "periodFrames": 300,
  "selectedTextureFormat": "bc7",
  "frameCostMib": 1.98,
  "effectiveBudgetMib": 256,
  "maxFramesByBudget": 129,
  "cachePolicySelected": "stream",
  "vramResident": false,
  "reason": "periodFrames exceeds maxFramesByBudget"
}
```

*v0.4.40 row 4:* this build reports every loop with these fields plus `seamless`, from the plan the engine holds (`selectedTextureFormat` is `rgba8`; `cachePolicySelected` is the plan's, `vram` or `stream`; a refused loop's reason starts `refused:`, since loops are not streamed, §12.8). The total-budget condition of §12.4 is checked: resident loops over 512 MiB together are refused `loopTotalBudget`.

---

## 12.11 Package resource model (normative, new in v0.4)

§12.5 bounds a *single* loop against a per-loop budget. Nothing bounded the *package*. A schema-legal, preflight-passing manifest could therefore demand an order of magnitude more memory than the reference target has: `vramBudgetMib` has a minimum of 1 and no maximum, `assets` and `scenes` have no `maxItems`, and preflight performed no resource arithmetic at all. Forty ten-second RGBA8 loops passed preflight and reported `airReady: true`.

### 12.11.1 Package demand

Preflight MUST compute the worst-case resident demand of a package:

```text
loopDemandMiB    = Σ over loops of (min(lengthFrames, max(maxFramesByBudget, 1)) × frameCostMiB)
clipDemandMiB    = Σ over plain clips of (min(lengthFrames, H + K) × frameCostMiB)
imageDemandMiB   = Σ over image assets of (width × height × 4) / 1MiB
slateDemandMiB   = fallback slate at house resolution, RGBA8
targetsDemandMiB = view + preview render targets, RGBA8

vramDemandMib    = loopDemandMiB + clipDemandMiB + imageDemandMiB + slateDemandMiB + targetsDemandMiB

audioDemandMib   = Σ over audio-bearing assets of
                   (durationSeconds × 48000 × 2 ch × 4 B) / 1MiB
```

`loopDemandMiB` is amended in v0.4.8 row 13 (§2c). It read ~~Σ over VRAM-resident loops of (periodFrames × frameCostMiB)~~, which charged a loop over its budget nothing. A loop is now charged the frames the engine holds, at the format it holds them in (§12.3's note): its length when it fits its budget, else its budget's `maxFramesByBudget` (at least one: §2c, the second key's ruling 2 on PR #59, below). This engine does not stream loops (§10.5's note), so a loop over its budget still holds its budget. `lengthFrames` is the probed frame count, else the declared `periodFrames`.

*(§2c, the second key's ruling 2 on PR #59, 2026-10-20: the formula takes the code's floor. It read ~~`min(lengthFrames, maxFramesByBudget)`~~. A loop whose single frame exceeds its whole budget is still held, one frame (`loop_frame_cap`), and must be charged.)*

`clipDemandMiB` is new in v0.4.8 row 12: a clip's head and window (§12.8.1) are resident from `show.load`, at the engine's RGBA8 cost for the clip's own dimensions. The engine also keeps each clip's head in system memory, to re-acquire it after rung 2 (§10.5).

Audio is included because §8.4 makes soundboard and clip audio RAM-resident from `show.load`: one hour of declared audio is 1.32 GiB of system memory, which is not negligible against a 16 GB machine.

### 12.11.2 The two memory models

The envelope depends on the target's memory architecture, and the contract MUST speak both:

| Model | `vramCeilingMiB` | Where it comes from |
|---|---|---|
| **Discrete** (the reference target, §0.3) | the selected adapter's dedicated VRAM | adapter report; `docs/hardware-baseline.txt` records it for the reference machine |
| **Unified** (Apple Silicon) | `deviceSafeBudgetMib` per §12.6 | `MTLDevice.recommendedMaxWorkingSetSize`, minus the reservations §12.6 lists |

On a discrete target, `audioDemandMib` competes for system RAM and `vramDemandMib` for adapter memory, and they MUST be checked separately. On a unified target they compete for the same pool and MUST be checked against it jointly. An implementation that hard-codes either model is wrong on the other.

### 12.11.3 The check

1. Preflight MUST report `vramDemandMib` and `audioDemandMib` in its report (§19.2), **always** — a number an operator can read is the point, not only a threshold that trips.
2. Preflight MUST NOT warn or fail merely because a package declares a demand. A warning every package earns is a warning operators learn to pass `--allow-warnings` past, which is how a warning stops meaning anything — the same reasoning as §7.15 #2, and it applies for the same reason.
3. **When, and only when, a resource ceiling is supplied to preflight**, it MUST warn if demand exceeds that ceiling, naming the offending assets. Preflight validating a package in isolation cannot know what machine it will play on, so it reports the number and says nothing further.
4. The **refusal** belongs to whoever knows both the package and the machine. §7.15 puts that at `show.load` for the house rate; the resource ceiling is the same shape of question, and v0.4 deliberately stops at reporting: no component in this revision knows the running engine's adapter budget. Wiring that is Prompt 07's, and the trigger is the §12.6 clamp's — the first Apple Silicon machine or the first package declaring more than 1 GiB of loop budget.
5. The engine MUST clamp per §12.6 on unified memory, and MUST log the selected adapter's ceiling on discrete memory, so the two numbers can be compared after the fact.

The asymmetry in 2 and 3 is deliberate and mirrors §7.15's house-rate rule: **the side that knows both facts is the side that refuses.**

# 13. Cross-cutting concern — Automation engine

## 13.1 Rule model

An automation rule is:

```text
trigger + conditions → command
```

The command is any command-bus command. Automation actions face the same preconditions as a human operator's commands.

## 13.2 Triggers

| Trigger | Fires when |
|---|---|
| `mediaEnd` | a timed item completes |
| `mediaStart` | a timed item starts |
| `timer` | a show-clock elapsed time is reached |
| `timeOfDay` | a wall-clock time is reached |
| `audioLevel` | a bus crosses a level threshold |
| `hotkey` | a binding fires |
| `rssKeyword` | an RSS item matches a keyword rule. **Refused at load in this build (v0.4.7):** ~~no RSS item is ever fetched~~ no headline is compared with a rule's words, though the ticker reads the news now *(v0.4.46 row 71)*, so preflight refuses a rule with this trigger rather than accept one that can never fire (params table below) |
| `streamHealth` | stream state changes (e.g., reconnecting) |
| `stateChange` | a specified state transition occurs |

**Trigger params and conditions (normative, new in v0.4.7).** The schema types
`trigger.params` and `conditions` as free objects, and the table above names
each trigger without its parameters. A rule's params MUST read as follows, with
no keys beyond those named. This is what preflight enforces
(`nbe_core::automation::validate_rule`), and the control plane's read at load
holds the same verdicts:

| Trigger | `trigger.params` | Preflight refuses the rule when |
|---|---|---|
| `mediaEnd`, `mediaStart` | `{ itemRef? }` | `itemRef` is not an item in the rundown |
| `timer` | `{ atMs }` | `atMs` is not a finite number greater than 0 (show-clock milliseconds after `show.start`) |
| `timeOfDay` | `{ at }` | `at` is not `"HH:mm"` or `"HH:mm:ss"` — two digits each, hour ≤ 23, minute and second ≤ 59 (local wall clock) |
| `audioLevel` | `{ bus, thresholdDbfs, direction? }` | as the `audioLevel` note below |
| `hotkey` | `{ bindingId }` | `bindingId` is not a `control.bindings` entry, or that binding's trigger kind is not `hotkey` |
| `rssKeyword` | — | **always**: it has no source in this build — ~~`ticker.refreshRss` mutates nothing (§13.4.1)~~ no headline starts a rule |
| `streamHealth` | `{ state }` | `state` is not `live`, `reconnecting` or `closed` (a `streamTransportState` token, §10.1; `none` is a stub, not a state) |
| `stateChange` | `{ field, itemRef?, from?, to? }` | `field` is not one of `showState`, `viewItem`, `previewItem`, `streamState`, `recordState`, `automationHold`, `fallbackActive`, `itemState`; or `field` is `itemState` without an `itemRef` naming a rundown item; or `itemRef` is given with any other field; *or (v0.4.8 row 9) `from` or `to` is given with a value outside `field`'s domain (the table below)* |

**`stateChange` field domains (normative, new in v0.4.8 row 9).** Each field a
`stateChange` trigger names has its own domain: the values the field can take,
and so the only values its `from` and `to` may name. A rule naming a value
outside its field's domain could never fire, so preflight
(`nbe_core::automation::validate_rule`) and the control plane's read at load
refuse it, by name and in the same words:
``automationRule: automation rule `<id>`: stateChange trigger `to` "held" is outside recordState's domain (idle, recording) (SPEC §13.2)``.
No field borrows another's vocabulary: the record's on-air value is
`recording`, not `live`. Each domain is the set of values the tree writes,
with the writer named; none is pinned without one, and the exceptions below
name their owners.

| `field` | Domain | Written by |
|---|---|---|
| `showState` | `"UNLOADED"`, `"LOADED"`, `"RUNNING"`, `"STOPPED"` | `UNLOADED` at start, by `show.unload` and by crash recovery; `LOADED` by `show.load`; `RUNNING` by `show.start`; `STOPPED` by `show.stop` (§16.1) |
| `viewItem` | `null`, or a rundown item id | an item id by a take (`view.take`, `view.cut`); `null` by `show.load` and `show.unload`; either, restored, by `snapshot.recall` |
| `previewItem` | `null`, a rundown item id, or a scene id | an item id by `preview.set`; **a scene id by `scene.arm` into an empty preview** (§13.4.1); `null` by a take of the previewed item, by `show.load` and by `show.unload`; any of them, restored, by `snapshot.recall` |
| `streamState` | `"idle"`, `"live"`, `"held"` | `live` by `stream.start`; `idle` by `stream.stop` and by `show.stop`'s acknowledgement (§5.9.5). **`held` has no writer yet**: exception 1. `"reconnecting"` is not in it: no handler ever wrote it, and a redial is `streamTransportState`'s (§10.1), while `streamState` stays `live` through one |
| `recordState` | `"idle"`, `"recording"` | `recording` by `record.start`; `idle` by `record.stop` and by `show.stop`'s acknowledgement. No `held`: exception 2 |
| `automationHold` | `true`, `false` | `automation.hold`, and `snapshot.recall` restoring it (§13.5) |
| `fallbackActive` | `true`, `false` | `true` by `view.fallback`, and when the view item goes `MISSING` or `ERROR` (§17); `false` by a take, by `view.fallback` with `on: false` (v0.4.46 row 73), by `show.load` and by `show.unload` |
| `itemState` | `"READY"`, `"ARMED"`, `"LIVE"`, `"PLAYING"`, `"DONE"`, `"MISSING"`, `"ERROR"` | §17's item state machine; an item never written reads `READY` |

**The exceptions, each named with its owner.**

1. **`held` is in `streamState`'s domain before any writer produces it.** A
   rule naming it loads, and it cannot fire until spine B's implementing work
   lands (R17's queue position 5, its owner): the belief takes `held` for a
   stop the engine never acknowledged (§5.9.5's hold). It is the one rule this
   section admits that cannot yet fire. The vocabulary ships complete, not as
   a later alias (the user's ruling of 2026-10-16).
2. **`recordState` has no `held`** (the user's scope ruling of 2026-10-16).
   §5.9.5 holds both outputs on an unacknowledged `show.stop`, and meanwhile
   the record belief stays `recording`. Nothing could detect or heal a record
   hold: the engine reports no record state. That report is work order 2's
   (queue position 5), and a record `held`, if one is ever ruled, is its
   owner's.
3. **A condition's `equals` is not read against the domain by this row.** The
   row's scope is `from` and `to`. A condition names the same fields, so an
   `equals` outside its field's domain can never hold; ~~whether this section
   refuses it too is the user's word~~. *The principle is adopted and the scope
   deferred (the user's ruling of 2026-10-16, §2c): a named follow-up row, "the
   `equals` domain row", refuses it in the same shape on both readers. Its
   owner is R17 spine B's design record (`docs/prompt-map-07-13.md`, queue
   position 5).*

**Transitions are reported as they are** (the user's ruling of 2026-10-16). A
`stateChange` carries the field's actual values, once per change: a stream
going from `live` to `held` fires `{ from: "live", to: "held" }`, never `"idle"`,
and no alias or second event stands in for it. A rule written `to: "idle"`
does not match a hold, by design: idle is terminal, ~~held is a suspension~~
*held is §5.9.5's limbo, a stop commanded and the output's state unknown (the
user's ratification of 2026-10-16, §2c)*. A
rule meaning "the stream left the air" is written `from: "live"`, which matches
every departure from `live`. *(v0.4.8 row 11: on the command path. A correction (§10.1.4) fires no trigger.)*

A condition is `{ field, itemRef?, equals }`, with no other keys: `field` and
`itemRef` read as `stateChange`'s do, and `equals` is required. A rule's
conditions must all hold (AND), read when the trigger fires. A rule's action
names a registered command with its required payload keys, checked as a
control binding's action is; the control plane also validates the whole payload
against the command's §16 schema at load. Preflight names the rule and the
reason: ``automationRule: automation rule `<id>`: <reason> (SPEC §13.2)``, where
a trigger's reason begins `<kind> trigger`.

**`audioLevel`: its parameters, and where the crossing is computed (normative,
new in v0.4.7).** An `audioLevel` rule's `trigger.params` are
`{ "bus": string, "thresholdDbfs": number, "direction"?: "rising" | "falling" }`,
and no other keys:

- `bus` names a metered bus as `busPeakDbfs` does (`mic`, `clip`, `music`,
  `sfx`, `guest`, `master`, `guestReturn`, `ifb`, or `guest:<guestId>`);
- `thresholdDbfs` lies in (−120, 0], because −120 dBFS is the meter's floor and
  a threshold at or below it could never be crossed from below;
- `direction` defaults to `rising`.

Preflight MUST refuse a rule whose params do not read this way, naming the rule
and the reason. A rule that can never fire is not accepted and left inert.

**The crossing is computed in the engine.** The §10.1 tick carries
`busPeakDbfs` once a second, and AC-25 #1 gives a rule one frame. The engine
therefore compares each watched bus's measured peak with its threshold on every
audio block — one block per house frame — and on a crossing sends an
`audioLevelCrossing` frame (§5.9.3) in that block. `rising` fires when the peak
goes from below the threshold to at-or-above it; `falling` fires on the
reverse. A watch starts below, so a level already present when the package
loads does not fire a `rising` rule. There is no hysteresis: a level hovering on
a threshold crosses on each block it changes side, and §13.3 #3's once-per-frame
limit is what bounds the firing. The control plane's evaluator matches the
crossing to its rules; one evaluator, as §5.9.3's `itemEvent` already is for
`mediaEnd`.

**A crossing is a moment, not a state.** Crossings the engine queued while no
control plane was connected MUST NOT be delivered when one connects: a rule
would fire late, on a level that may already have fallen back. This is
§5.9.4's rule 4 in the other direction. Acknowledgements and `itemEvent`s are
unaffected, because they report states that are still true.

## 13.3 Execution semantics

1. Rules evaluate against state changes, not per frame.
2. Every automation action is written to the audit log (Section 10.7).
3. Automation actions are rate-limited; a rule MUST NOT fire more than once per frame.

**Rule actions and the command limiter (normative, new in v0.4.7).** The control
plane rate-limits commands per connection per command family: 10 per burst,
refilled at 5/s (`RateLimiter`, `server.ts`). This is flood protection for
sessions. The tree applies it to every family, which is wider than §10.7's
ticker sentence, and the tree wins. **A rule's actions are exempt.**
Automation's rate limit is #3's once per frame per rule, and its other bounds
are §13.4's cycle refusal and the runtime's self-trigger suppression. The "same
preconditions as a human operator's commands" of §13.1 are the command's own —
role, state and payload — not a session's flood protection. Before v0.4.7 the
limiter bound a rule too, because a rule dispatches on its own connection
(`automation:<ruleId>`). A rule could therefore sustain only 5 actions a second
in a family, below once per frame, and its 11th action in a burst was refused
(Prompt 11 WU7's finding).

## 13.4 Cycle detection

Preflight MUST statically reject rules whose action can re-trigger themselves directly or transitively. The runtime MUST also suppress a rule that fires itself.

### 13.4.1 Command → trigger effects — ~~**UNRATIFIED** (candidate, drafted in v0.4.6)~~ **RATIFIED 2026-09-29** (the user's word; rides PR #34's merge)

~~*Not normative. Drafted 2026-09-25 from the user's decision B4 on Prompt 11
(`agents/prompts/11-watchdog.md` §3). It is a **candidate**: its mechanism —
preflight's transitive cycle check — is Prompt 11's WU5, and it is ratified by
the user as its own change, never inside that feature PR (§4's
counter-precedent). Until then it is a derivation, not law.*~~ *(§2c, struck in
the flip.)*

**Ratified by the user's word of 2026-09-29, riding PR #34's merge (normative;
v0.4.7 row 9).** The table was drafted 2026-09-25 from the user's decision B4
as a candidate. The struck note planned its ratification as its own change,
never inside the feature PR. The user's word has it ride PR #34's merge
instead, and that is recorded here rather than smoothed over.

**What is ratified.** The table as written at this commit: 55 commands in 19 row
groups. That includes its conditional edges, such as `scene.arm`'s
`previewItem`, which it writes only when the preview is empty. It also includes
its deferred cells: `audioLevel` and `streamHealth` are marked deferred, and
those marks are ratified with the table.

**What stands behind it.**

- **Counted two ways:** 55/55 commands, set-equal with the §16 parse and with
  the effects data (`crates/nbe-core/src/automation_effects.json`, the table as
  data).
- **Read against the tree:** every row, across PR #34's two-key pass and
  re-pass (2026-09-29).
- **Guarded by three tests:**
  - `effects-static.test.ts` — scanned == registry == data, three ways, with
    the server's dispatch table as its key set;
  - the runtime row check (`automation.test.ts`, "§13.4.1, row by row"), which
    now takes the two paths it had missed;
  - the preflight missing-edges pins (`nbe-preflight` `automation`).

**What ratification means.** A row change is now a spec change and rides a
revision. The guards fail CI when the table's data drifts from the tree: the
static scan covers every `stateChange` cell, and the runtime row check covers
every same-dispatch cell a probe reaches. The rows below mirror that data file,
and their prose is kept in step with it by hand, as every row of this spec is.

The rule above asks preflight to reject *transitive* re-triggers, which needs to
know which commands can cause which §13.2 triggers. No section said. This table
is derived from the tree by enumerating §16's 55 commands — the set
`nbe-protocol`'s mirror test parses from §16's tables — and reading each one's
§16 transition cell, its control-plane handler (`packages/control-plane/src/
commands/`), and its engine directive route (`crates/nbe-engine/src/
directive.rs`, `apply`'s match — a command absent from it ~~is "directive ignored
(no engine effect)"~~ is refused, `directiveRefused`, v0.4.44 row 1).

**Reading it.** A cell says whether executing the command can cause the trigger
to fire. *Same dispatch* means within the command's own application; *deferred*
means later, as its consequence. Where the tree is ambiguous the cell says
*can*: for a static cycle check, over-approximation is the safe direction — a
spurious edge rejects a rule that would not loop, a missing edge admits one that
does. The trigger readings the cells assume:

- **`stateChange`** — "yes" means the command performs a transition §16 names on
  control-plane state. Separately, the tree broadcasts a `stateChange` push frame
  for **every** accepted command, read-only ones included (`dispatch.ts`, step 7:
  "exactly one bump per accepted command"; `server.ts`, "exactly one stateChange
  per accepted command"). An evaluator matching rules on that frame rather than
  on a named transition would make all 55 commands `stateChange` sources; "frame
  only" marks the commands where that is the only effect.
- **`mediaStart`** — B3's definition: control-plane-side, the take whose item
  goes on air applied.
- **`mediaEnd`** — "a timed item completes", read as the control plane's
  `PLAYING → DONE` transition (`state.ts` `markDone`). That is the only point at
  which completion is true in the tree: the engine's raw `itemEvent end` also
  arrives for an item that was stopped, and `markDone` drops it.
- **`timeOfDay`, `hotkey`** — no command causes them (the wall clock; operator
  input). **`rssKeyword`** — no command causes it today (~~no RSS fetch exists;~~ no headline is compared with a rule; see
  `ticker.refreshRss`), and since v0.4.7 no `rssKeyword` rule loads: preflight
  refuses it (§13.2's params table; `nbe_core::automation::validate_rule`, the
  `RssKeyword` arm: "has no source in this build"). *Amended in Prompt 11
  (§2c): the reading stopped at "no command causes it today", which left a rule
  that could never fire free to load.*

| Commands | `stateChange` | `mediaStart` | `mediaEnd` | Other triggers | Derived from |
|---|---|---|---|---|---|
| `view.take`, `view.cut` | yes — the item goes `LIVE` (untimed) or `PLAYING` (timed), the previous live item returns to `READY`; `view.cut` arms a `READY` item first. *Amended in Prompt 11 WU5 (§2c), from the tree:* the take also clears `previewItem` when the previewed item is taken, and clears `fallbackActive` (`state.ts` `take`: `if (this.previewItem === itemRef) this.previewItem = null; this.fallbackActive = false`). *And on the engine (PR #34's fix round, §2c): this sentence was written ahead of the engine. Until `5942305`, the engine kept the operator's slate on air after a take, and its tick kept reporting `fallbackActive: true`. Now `on_take` (`directive.rs`), which handles both `view.take` and `view.cut` and is where the control plane's cut arrives as `view.take`, releases `FallbackSource::Held`. It does not release the watchdog's slate (§10.3)* | **yes**, same dispatch | **yes, deferred** — a timed item's `end` is scheduled for its duration; the take also *cancels* the previous item's pending end | `audioLevel`, **deferred** — the take swaps the clip bus's source, and the crossing arrives on a later engine frame (`server.ts`, `audioLevelCrossing` → `NO_CAUSE`). *~~`audioLevel` —~~ amended in WU5 (§2c): the cell did not say deferred* | §16.2 cells; `state.ts` `take`; `commands/view.ts`; `directive.rs` `on_take` (incl. its `release_fallback(Held)`) → `playing.begin` + `schedule_done`, whose generation check drops a superseded end |
| `item.stop` | yes — `PLAYING → READY` | no | **no** — a stop is not a completion: the item leaves `PLAYING` for `READY`, never `DONE` | — | §16.4 cell; `state.ts` `stopItem`, `markDone` (accepts only `PLAYING`); `directive.rs` routing (`item.stop` is not routed) |
| `show.start` | yes — show `LOADED → RUNNING`, clock `STOPPED → RUNNING` | no | no | `timer`, deferred — the show clock starts | §16.1 cell; `commands/show.ts`; `directive.rs` `on_show_start` |
| `show.stop` | yes — show `RUNNING → STOPPED`, outputs quiesced: **`showState`, `streamState`, `recordState`**. The last two are set idle unconditionally (`commands/show.ts`), so they change whenever an output was active. *Amended in PR #34's fix round (§2c): the effects data listed `showState` only, and WU5's probe stopped a show whose outputs were already idle* *(v0.4.8 row 11: unacknowledged, a `live` stream's belief becomes `held`, not its prior state)* | no | no — pending ends are dropped while the show is not running | `streamHealth`, **deferred** — quiescence closes a live stream's transport (`streamTransportState` → `closed`, §10.1), observed on the next §10.1 tick (design note §5). *Amended in WU5 (§2c): the cell did not say deferred* | §16.1 cell; `commands/show.ts`; `directive.rs` `on_show_stop` (both quiescence arms), `schedule_done` (`if !state.is_running() return`) |
| `show.load`, `show.unload`, `show.preflight` | `show.load`: yes — `→ LOADED` with item and scene states cleared, seen by the NEW package's rules (the evaluator loads them before the diff, `server.ts` `afterAccepted`). *Amended in Prompt 11 WU5 (§2c):* `show.unload` ~~yes — `→ UNLOADED`~~ **fires no `stateChange` rule** — the evaluator unloads the package's rules in the same turn, before the diff (`afterAccepted`: `automation.unload()`), so nothing is left to hear it; `show.preflight` ~~preflight state set~~ fires no `stateChange` rule: none of the fields it changes is one a rule can name (§13.2's params table; `STATE_FIELDS`, `nbe-core` `automation.rs`; the control plane's `stateChanges()` diffs only those) (it sets `preflightPassed` and `lastError`, `commands/show.ts`) | no | no | — | §16.1 cells; `commands/show.ts`; `state.ts` `loadPackage`, `unloadPackage` |
| `preview.set`, `item.arm`, `item.unarm`, `item.reset` | yes — the §17 item transitions their cells name | no — nothing goes on air | no | — | §16.2, §16.4 cells; `commands/view.ts`, `commands/sequence.ts`; `state.ts` `armItem`, `unarmItem`, `resetItem` |
| `scene.arm`, `scene.apply` | ~~yes~~ — scene `ARMED`, or applied to its target bus; ~~fires no `stateChange` rule: none of the fields it changes is one a rule can name (§13.2's params table; `STATE_FIELDS`, `nbe-core` `automation.rs`; the control plane's `stateChanges()` diffs only those)~~. *Amended in Prompt 11 WU5 (§2c); that amendment struck in PR #34's fix round:* ~~**`scene.arm`: `previewItem`, only when the preview is empty** (`state.ts` `armScene`: `if (this.previewItem == null) this.previewItem = sceneId`). A conditional write is still an edge, because cycle detection asks what a command CAN cause. `scene.apply` changes scene states only, which no rule can name.~~ *The two-key pass of 2026-09-29 found the WU5 wording wrong: WU5's probe ran with the preview already set.* **In this build both are refused unbuilt and change nothing, so the row has no edge** *(v0.4.44 row 1, §2c: the struck edge was the control plane's alone; the render node's preview never changed)* | no — a scene is not a timed item, and the engine does not route either command | no | — | §16.3 cells; `state.ts` `armScene` (~~scene states only~~ scene states, and an empty preview), `applyScene` (scene states only) |
| `snapshot.recall` | yes — view state, item states, overlays and `automationHold` restored wholesale | **no under B3** — it is not a take; but it can set `viewItem` without one, so an evaluator that keys `mediaStart` on `viewItem` would put it in this column. *(Unchanged by v0.4.8 row 1: the engine now airs the recalled item, but B3 keys `mediaStart` on the take, and a recall is not one)* | ~~no~~ **can, deferred** *(v0.4.8 row 1, §2c)* — the engine applies a recall through the take's own application, so the take's end scheduling runs: the outgoing item's pending end is cancelled, and an end is scheduled when the payload carries ~~`durationFrames`~~ `itemDurationFrames` *(§2c, v0.4.8 row 2: the old field was the transition's length)*. ~~A recall's resolved cut carries none in this tree, so the cell over-approximates;~~ *(§2c, v0.4.8 row 2: a recall of a timed item now carries the recalled item's own duration, so the edge is real. It over-approximates in ~~two ways only~~ three ways: a recall of an untimed item schedules no end, a recall to an empty View schedules none either (`clear_view`; §2c, PR #37's two-key pass), and)* no item is named in the payload (a snapshot is runtime state), so any item's end counts | ~~—~~ `audioLevel`, **deferred** *(v0.4.8 row 1)* — the recall swaps the clip bus's source, as a take does | §16.11 cell; `state.ts` `recallSnapshot`; ~~`directive.rs` routing (not routed)~~ *(§2c, v0.4.8 row 1: the engine did not route the command, so a recall moved the control plane's View while the old View stayed on air)* `commands/state.ts` (the resolved directive: `target.itemRef` only when the View changes, `resolveTransition`'s cut, `visibleOverlays`); `directive.rs` `on_recall` → `apply_take` **without** the release of `Held` — a recall does not clear `fallbackActive`, so release parity (§10.3) puts no release here — plus `replace_overlays` and `clear_view` |
| `view.fallback` | yes — `fallbackActive`, `true`, or `false` with `on: false` (v0.4.46 row 73) | no — the fallback slate is not an item | no | — | §16.2 cell; `commands/view.ts`; `directive.rs` `on_fallback` |
| `view.ftb` | no — `ftbActive` is not a field a rule can name (§13.4.1); the change reaches clients in the state frame *(v0.4.20 row 1)* | no — a fade is not an item | no | — | §16.2 cell; `commands/view.ts`; `directive.rs` `on_ftb` |
| `preview.play` | no — whether the Preview's clip runs is not a field a rule can name *(v0.4.46 row 4)* | no — nothing goes on air | no | — | §16.2 cell; `commands/view.ts`; `directive.rs` `on_preview_play` |
| `view.tbar` | the first move off the top, as `view.take`: `viewItem`, `previewItem`, `fallbackActive`, `itemState`; the move that gives the take back *(v0.4.46 row 80)*: `viewItem`, `previewItem`, `itemState`; any other: none *(v0.4.46 row 9)* | the first move, as `view.take`; the one that gives it back: no, what is there again had never left | deferred, as `view.take` | — | §16.2 cell; `commands/view.ts`; `directive.rs` `apply_take`, `on_tbar` |
| `stream.start`, `stream.stop` | yes — `streamState`, as commanded | no | no | `streamHealth`, **deferred** — start takes `streamTransportState` to `reconnecting` and then `live`; stop takes it to `closed`; each is observed on a later §10.1 tick (design note §5). *Amended in WU5 (§2c): the cell read* ~~"`streamHealth` — start takes `streamTransportState` to `reconnecting` and then, deferred, `live`"~~ *— `reconnecting` is no more same-dispatch than `live`* | §16.14 cells; `commands/output.ts`; `directive.rs` `on_stream_start`, `on_stream_stop`; §10.1 (v0.4.6) |
| `stream.dump` *(v0.4.46 row 14)* | no | no | no | none: the stream stays live and behind; what the audience is shown changes, which is no field a rule names | `commands/output.ts`; `directive.rs` `on_stream_dump` |
| `stream.place.set` *(v0.4.46 row 42)* | no — a rule may not run it (§16.14) | no | no | — | §16.14 cell; `commands/output.ts`; `directive.rs` `on_stream_places` |
| `chat.set` *(v0.4.46 row 48)* | no — a rule may not run it (§16.14a) | no | no | — | §16.14a cell; `commands/chat.ts` |
| `record.start`, `record.stop` | yes — `recordState` | no | no | — | §16.14 cells; `commands/output.ts` |
| `soundboard.play`, `soundboard.stop`, `soundboard.stopAll`, `audio.bus.set`, `audio.duck`, `audio.dynamics.set` (v0.4.32), `audio.compressor.set` (v0.4.34), `audio.analyzer.set` (v0.4.35), `guest.mute`, `audio.talkback` (v0.4.46 row 11), `audio.sceneLevel.set` (v0.4.46 row 17) | ~~yes~~ — the playback, bus, duck and mute changes their cells name; fires no `stateChange` rule: none of the fields it changes is one a rule can name (§13.2's params table; `STATE_FIELDS`, `nbe-core` `automation.rs`; the control plane's `stateChanges()` diffs only those). *Amended in Prompt 11 WU5 (§2c)* | no — a soundboard clip is not a rundown item; `itemEvent` is rundown-only | no | `audioLevel`, **deferred** — each moves a bus's level, up or down, and the crossing arrives on a later engine frame. *Amended in WU5 (§2c): the cell did not say deferred* | §16.8, §16.9 cells; `commands/audio.ts`; `directive.rs` routing to `on_audio` |
| `element.toggle`, `element.set`, `graphic.show`, `graphic.hide`, `graphic.update`, `breaking.show`, `breaking.hide`, `overlay.show`, `overlay.hide`, `clock.configure` | ~~yes~~ — visibility and property changes; fires no `stateChange` rule: none of the fields it changes is one a rule can name (§13.2's params table; `STATE_FIELDS`, `nbe-core` `automation.rs`; the control plane's `stateChanges()` diffs only those). *Amended in Prompt 11 WU5 (§2c)* | no | no | — | §16.5, §16.6, §16.13 cells; `commands/element.ts`, `commands/state.ts` |
| `ticker.setSource`, `ticker.override`, `ticker.clearOverride` | ~~yes~~ — ticker source and queue; fires no `stateChange` rule: none of the fields it changes is one a rule can name (§13.2's params table; `STATE_FIELDS`, `nbe-core` `automation.rs`; the control plane's `stateChanges()` diffs only those). *Amended in Prompt 11 WU5 (§2c)* | no | no | not `rssKeyword` — manual items are not RSS items~~, and no RSS item is ever fetched~~ | §16.7 cells; `commands/ticker.ts` |
| `ticker.set`, `ticker.skip` *(v0.4.46 row 71)* | no — how the ticker goes and what is left out are no field a rule can name | no | no | — | §16.7a cells; `commands/ticker.ts` |
| `ticker.feed.set` *(v0.4.46 row 71)* | no — a rule may not run it (§16.7a) | no | no | — | §16.7a cell; `commands/ticker.ts` |
| `routine.set`, `routine.remove`, `routine.watch` *(v0.4.46 row 72)* | no — a rule may not run them (§16.10a) | no | no | — | §16.10a cells; `commands/routine.ts` |
| `routine.run` *(v0.4.46 row 72)* | no — its steps are commands of their own, each in its own dispatch with its own row here, and what they raise begins no routine (§13.6) | yes — a step may put a timed item on the air | yes — a step may play a sound | — | §16.10a cell; `routines.ts` |
| `routine.stop` *(v0.4.46 row 72)* | no — which routines run is no field a rule can name | no | no | — | §16.10a cell; `commands/routine.ts` |
| `ticker.refreshRss` | **frame only** — the feeds are asked, and answer later *(v0.4.46 row 71)*; ~~the handler mutates nothing and returns `{ refreshed: true }`~~ ~~`{ refreshed: false, reason }` *(v0.4.40 row 3)*~~ | no | no | *(v0.4.46 row 71: the feeds are read now; no headline starts a rule yet, and preflight goes on refusing `rssKeyword`.)* **none today, and no rule to reach.** §16.7 says "RSS cache refreshed"; when a real fetch lands, `rssKeyword` becomes reachable from this command and this row changes. Until then preflight refuses every `rssKeyword` rule (v0.4.7, §13.2's params table). *Amended in Prompt 11 (§2c): the cell read* ~~"**none today.** §16.7 says "RSS cache refreshed"; when a real fetch lands, `rssKeyword` becomes reachable from this command and this row changes"~~ *— true of the command, silent on the rule, which the draft of Prompt 11 read as "available (per refresh)"* | §16.7 cell; `commands/ticker.ts` (`ticker.refreshRss`); `nbe-core` `automation.rs` `validate_rule` (`RssKeyword` arm) |
| `guest.connect`, `guest.disconnect`, `guest.setLayout`, `guest.placeholder`, `guest.configureReturn` | ~~yes~~ — the guest source and configuration changes their cells name; fires no `stateChange` rule: none of the fields it changes is one a rule can name (§13.2's params table; `STATE_FIELDS`, `nbe-core` `automation.rs`; the control plane's `stateChanges()` diffs only those). *Amended in Prompt 11 WU5 (§2c)* | no | no | — (guest audio reaches no engine bus today; when it does, connect and disconnect join `audioLevel`) | §16.9 cells; `commands/guest.ts`; `directive.rs` routing (only `guest.mute` is routed) |
| `slides.step` *(v0.4.46 row 62)* | no — which picture a slideshow is at is the render node's report, and no field a rule can name (§7.17) | no | no | — | §16.5 cell; `commands/element.ts`; `directive.rs` |
| `rundown.move`, `rundown.skip`, `rundown.add`, `rundown.remove`, `rundown.graphic`, `scene.set`, `asset.set`, `transition.set`, `rundown.restore`, `edit.undo`, `edit.redo` *(v0.4.46 rows 30, 34, 37, 44, 61)* | no — the running order is not a field a rule can name (§13.4.1); an added item's `READY` is where it starts, not a change | no | no | — | §16.4a cells; `commands/rundown.ts`; `directive.rs` `rundown.items` |
| `browser.open`, `browser.control`, `browser.close` *(v0.4.46 row 28)* | no — which page is open, and where, is not a field a rule can name (§13.4.1) | no | no | — | §16.9a cells; `commands/browser.ts`; `directive.rs` `on_browser_open`, `on_browser_control`, `on_browser_close` |
| `guest.backstage` *(v0.4.46 row 92)* | no — a rule may not run it (§16.9) | no | no | — | §16.9 cell; `commands/guest.ts` |
| `guest.message` *(v0.4.46 row 93)* | no — a rule may not run it (§16.9) | no | no | — | §16.9 cell; `commands/guest.ts` |
| `input.set` *(v0.4.46 row 39)* | no — a rule may not run it (§16.9b rule 7) | no | no | — | §16.9b cell; `commands/input.ts`; `directive.rs` `on_input_set` |
| `webcam.set` *(v0.4.46 row 51)* | no — a rule may not run it (§16.9c rule 1) | no | no | — | §16.9c cell; `commands/input.ts`; `directive.rs` `set_webcam` |
| `automation.enable`, `automation.disable`, `automation.hold` | `automation.hold`: yes — `automationHold`. `automation.enable`, `automation.disable`: ~~yes — a rule enabled or disabled~~ a rule enabled or disabled, which fires no `stateChange` rule: none of the fields it changes is one a rule can name (§13.2's params table; `STATE_FIELDS`, `nbe-core` `automation.rs`; the control plane's `stateChanges()` diffs only those). *Amended in Prompt 11 WU5 (§2c)* | no | no | — hold *suppresses* every trigger (§13.5), so it can remove firings and never adds a cycle edge | §16.10 cells; `commands/state.ts` |
| `snapshot.save`, `marker.add`, `caption.cue` *(v0.4.42 row 2)*, `plugin.reload` | **frame only** — a store is updated (snapshots, markers, the take's and the live sidecar's caption cues) or a plugin reloaded; nothing on air and no §17, show or output transition | no | no | — | §16.11, §16.12 cells; `commands/state.ts` |
| `captions.set` *(v0.4.46 row 83)* | no — whether the stream carries captions is no field a rule can name | no | no | — | §16.11 cell; `commands/state.ts` |
| `guest.getTurn`, `guest.link`, `guest.revokeLink` *(v0.4.40 row 7)*, `system.status`, `system.telemetry.subscribe`, `system.telemetry.unsubscribe` | **frame only** — "none", or per-connection (a link issued or revoked changes only the control plane's link ledger) | no | no | — | §16.9, §16.15 cells; `commands/guest.ts`, `commands/system.ts`; `dispatch.ts` `READ_ONLY` |

55 commands, each in exactly one row.

**Checked against the tree (Prompt 11 WU5, 2026-09-27).** The table is held as
data in `crates/nbe-core/src/automation_effects.json`, one entry per command,
and has two readers:

- **Preflight's cycle check** (`nbe_core::automation_effects`) builds its edges
  from the data.
- **The control plane's runtime check** executes every command
  (`automation.test.ts`, "§13.4.1, row by row"), with rules watching every
  field a `stateChange` rule can name and `mediaStart`.
  - Every trigger a command raises must be a cell its row names. A trigger
    raised and not named would be a missing edge, the unsafe side.
  - Every named same-dispatch cell must be shown to fire.
  - One command per row must be accepted.

47 of the 55 are accepted in the check's package, which covers all 19 rows.
Eight are refused by their own preconditions in that package: `graphic.hide`,
`graphic.update`, `overlay.show`, `overlay.hide`, `clock.configure`,
`soundboard.stop`, `guest.getTurn`, `plugin.reload`.

Rows the tree contradicted are amended in place above, each with its code
citation (§2c). There are three kinds:

- **`stateChange` "yes" where no rule can hear it.** The change touches no
  field a rule can name, since v0.4.7's params table: ~~`scene.*`~~
  `scene.apply`, the soundboard and audio row, the element and graphics row,
  the ticker queue row, `guest.*`, `automation.enable` and
  `automation.disable`, and `show.preflight`. *(§2c, PR #34's fix round:
  `scene.arm` writes `previewItem` when the preview is empty.)*
- **`show.unload`.** Its rules unload before the diff.
- **Effects that arrive after the command's dispatch are marked deferred:**
  `audioLevel`, and `streamHealth`, which is observed on the tick.

Take and cut also clear `previewItem` and `fallbackActive`, which the take row
now says. The same-dispatch cells the check confirmed unchanged are
`item.stop`; `show.start`; ~~`show.stop`~~; `preview.set`, `item.arm`,
`item.unarm` and `item.reset`; `snapshot.recall`; `view.fallback`;
`stream.*`; `record.*`; `automation.hold`; and the two "frame only" rows.

**Struck by the two-key pass of 2026-09-29 (§2c).** `show.stop` was never
"confirmed". Its probe ran with the outputs idle, so its `streamState` and
`recordState` writes never fired. `scene.arm`'s probe ran with the preview
set, so its `previewItem` write never fired either. A runtime probe sees only
the path it takes, so "no missing edge" was a claim with no mechanism behind
it. PR #34's fix round added the two edges and gave the table a static reader.
`packages/control-plane/src/effects-static.test.ts` reads ~~every command
handler's writes~~ the writes of every command the server's dispatch table
registers (`buildRegistry`; S-1, the re-pass) to rule-nameable fields. It follows them directly, through the
`ControlPlaneState` methods the handler calls, and through the file's local
helpers, each transitively. It finds handler bodies anywhere under `src/`,
holds scanned == registry == data, and set-compares the writes with the data. The one
exception, `show.unload`, is a premise the test re-checks: its rules unload
before the diff. The runtime check now also takes the two paths it missed.

Two things the derivation turned up, both recorded rather than decided here:

- **`item.stop` has no engine effect.** The engine does not route it, so a
  stopped timed item keeps its scheduled `end`. The `mediaEnd` reading above —
  keyed on `markDone`, which drops the late end — is what keeps a stopped item
  from "completing". An evaluator that fired on the raw frame would be wrong.
- **A deferred edge is still an edge.** By this table, a `mediaEnd` rule whose
  action takes a timed item re-triggers itself one duration later — a looping
  playlist. §13.3's once-per-frame limiter bounds it at runtime. Whether a
  deferred edge counts for §13.4's *static* rejection is Prompt 11's to decide
  (WU5); the table records edges and their timing, not the verdict.
  **Decided in WU5: it counts.** AC-25 #3 names self-triggering rules with no
  exception for timing. The cause chain the runtime suppression reads does not
  survive the delay: a `mediaEnd` arrives as an engine frame with no chain. So
  only the static check can see such a loop, and a looping playlist is refused
  by name. The check also over-approximates in two other ways. Conditions are
  ignored, and disabled rules count, since `automation.enable` can arm them.
  Items narrow only where the payload names one: `view.cut { itemRef }` can
  start and end only that item. (`nbe_core::automation_effects`, module
  documentation.)

## 13.5 Automation hold

`automation.hold` is the global kill switch. When held:

1. all automation triggers are suppressed within 1 frame,
2. `autoFollow` is suppressed,
3. telemetry reports `automationHold: true`.

**Hold is a state, not a command (normative, new in v0.4.7).** "Held" means
`automationHold` is true, whichever accepted command set it: `automation.hold
{ hold: true }`, or a `snapshot.recall` restoring a snapshot saved while held
(§16.11 restores `automationHold` wholesale). Either one cancels every pending
action in its own dispatch, as AC-25 #2 asks of `automation.hold`, and each
cancellation is audited.

## 13.6 Routines *(v0.4.46 row 72)*

A **routine** is one key that does several things: steps, one after the other, with a number from 1 to 99, which is its key's and a deck's, and a name. The operator makes it, for a show, and it is kept with that show as its running order is (§16.4a): `rundown.restore` leaves it, and it does not make the show a changed one.

1. **A step** is a command with its payload, and `afterMs`: how long it waits after the step before it, ten minutes at the most. It MUST go the one way every command goes, as `operator` (§13.1), with the same preconditions, and is audited with the actor `routine:<id>`. A step begins when the one before it was answered.
2. **What can be a step:** `preview.set`, `preview.play`, `view.take`, `view.cut`, `view.ftb`, `element.set`, `element.toggle`, `slides.step`, `graphic.*`, `breaking.*`, `overlay.*`, `ticker.setSource`, `ticker.override`, `ticker.clearOverride`, `ticker.set`, `captions.set` *(row 83)*, `soundboard.*`, `audio.bus.set` and `guest.mute` without `held`, `guest.backstage` *(row 92)*, `guest.message` *(row 93)*, `audio.sceneLevel.set`, `audio.duck`, `marker.add`, `record.start`. Anything else is refused when the routine is made: what stops the show, a stream or a take, opens a device, a page or a line, changes the show's order, or runs a routine. A step that is not well made is refused then too, by its place. *(Row 92)* A routine with a `when` MUST NOT have a step that lets a guest in (`guest.backstage` with `backstage: false`), and one that a rule began is refused it: what begins by itself opens nobody's microphone. Any routine may send a guest backstage.
3. **A step that is refused ends the routine**, and `show.getState` says which and why until it is run again: a MIX after a scene that could not be put in the Preview would put another on the air.
4. **It ends** with its last step, at `routine.stop`, with the show, and when it is taken out. The step that is being done is done; the next is not, nor one whose turn had not come. A control plane that starts again goes on with none.
5. **When.** `{ kind: "clock", at: "HH:mm" }` (local wall clock), `{ kind: "started", afterMs }` (after `show.start`), `{ kind: "onAir", itemRef }`, `{ kind: "ended", itemRef }` (its video is over) and `{ kind: "guest", guestId? }` (a guest's picture is here that was not; one that stops for less than ten seconds has not gone). Each begins it while the show runs, under §13.3, and `off: true` keeps it and lets it not. One that runs is not begun again.
6. **Hold** (§13.5) stops each that began by itself where it is, and lets none begin. One that a hand began goes on, and a hand may begin one.
7. **What a routine does begins no routine:** they are made as the show runs, and no preflight has looked for a circle among them (§13.4).
8. **Watched.** Between `routine.watch` on and off, each accepted command that can be a step, of a session that may make a routine, is one, with the pause before it when that was a second or more, to the half second. A fader that a hand moves is one step, where it was left. What a rule or a routine did is none.

---

# 14. Cross-cutting concern — Plugin system

## 14.1 Plugin kinds

Two sandboxed plugin kinds:

1. **Effect plugins**: WGSL fragment shaders with declared uniform parameters.
2. **Element plugins**: WASM modules that produce frames or data.

## 14.2 Sandboxing

- Effect plugins are strictly fragment shaders operating on bound textures, validated via `naga`. They MUST NOT execute arbitrary compute shaders that bypass the render graph.
- Element plugins run in a Wasmtime/Wasmer-class runtime with strict WASI capabilities: no network, no disk writes outside designated temp mounts, no ambient authority.
- The WASM runtime MUST enforce a hard memory limit per plugin instance (default 64 MiB, configurable via `maxMemoryMib` in the manifest). Exceeding this limit MUST terminate the plugin instance and replace its output with a transparent/black frame, without crashing the render node.

## 14.3 Manifest declaration and permissions

Both kinds are manifest-declared (`plugins` array), version-pinned, and permission-listed:

```json
{
  "id": "lowerthird_anim",
  "kind": "element",
  "source": "plugins/lowerthird_anim.wasm",
  "version": "0.1.0",
  "permissions": [],
  "maxMemoryMib": 64
}
```

Permissions are deny-by-default. An empty list means no network, no disk, no camera, no microphone.

## 14.4 Preflight validation

Preflight MUST verify, for every declared plugin:

1. the package exists and its hash matches,
2. WGSL shaders compile via `naga`,
3. WASM modules load and declare only their manifest permissions,
4. declared permissions are enforceable by the runtime,
5. `maxMemoryMib` is within the enforceable range (≥ 16).

## 14.5 Frame format (v1)

Element plugins output RGBA8 into an engine-provided texture. NV12 plane output is a later optimization, not v1 (Section 25).

## 14.6 Plugin API

The plugin API is versioned. Plugins declare the API version they were built against; the engine refuses to load plugins built against an incompatible API version.

---

# 15. Manifest JSON Schema

*§2c (v0.4.13 row 2): this heading read "Manifest JSON Schema v0.3". The body
has pointed at `schemas/manifest.v0.4.json` since v0.4.*

The normative manifest schema lives at `schemas/manifest.v0.4.json` in the repository. That file is the byte-exact normative artifact; nothing embedded in this document overrides it.

What is new in v0.3:

1. `manifestVersion` const `"0.3"`.
2. Top-level `scenes` (required), `overlays`, `transitions`, `automation`, `plugins`, `qualityProfile`.
3. `rundown` is a flat `Sequence` of `Item`s; Segment/Subsegment remain as conventional levels. (v0.3.2 described it as recursive; v0.4 retired the nesting hook — see §16.4.)
4. `Layer` is replaced by `Element`, retaining every v0.2 property and adding `sceneRef`, `pluginId`, `children`, `enterAnimation`, `exitAnimation`, and the new element kinds `sceneRef`, `group`, `plugin` with their conditional requirements.
5. `Item` kinds: `sceneRef`, `clipRef`, `liveRef`, `slate`. (`sequenceRef` was retired in v0.4 — see §16.4.)
6. New definitions: `Scene`, `Overlay`, `Element`, `Animation`, `TransitionPreset`, `AutomationRule`, `Sequence`, `Item`, `Plugin`.
7. `Asset.kind` gains `wasm` and `wgsl`.
8. v0.3.1: `Plugin` gains `maxMemoryMib` (integer, ≥ 16, default 64, hard-enforced by the WASM runtime); `Scene` gains `base` and `mergeMode` (scene extension, Section 7.8); `Item` carries `audioPolicy` (`clip`/`bed`/`mute`, default `clip`), preserving the v0.2 subsegment audio behavior through migration.

Migration from v0.2 is mechanical via `nbe-migrate` (Section 6.7). A v0.2 package is rejected by a v0.3 preflight until migrated; this is verified (AC-28).

---

# 16. Command API

All commands use the WebSocket envelope defined in Section 5.4.

`program.*` commands remain as deprecated aliases mapping 1:1 to `view.*` for one spec version, emitting a deprecation warning in telemetry (Assumption 17). `layer.*` commands map to `element.*` likewise.

Error code registry (normative):

| Code | Meaning |
|---|---|
| `E_BAD_PAYLOAD` | Payload failed schema validation. |
| `E_FORBIDDEN_STATE` | Current state does not permit the command. |
| `E_NOT_FOUND` | Referenced entity does not exist. |
| `E_ASSET_MISSING` | Referenced asset is missing. |
| `E_DECODE` | Decode failure. |
| `E_ENGINE` | Render engine failure. Also: a command that would send the render node a directive while none is connected, `details.reason: "noRenderNode"` (§5.9.4 rule 4, v0.4.44 row 2). |
| `E_VERSION_CONFLICT` | Stale `baseStateVersion`. |
| `E_UNSUPPORTED` | Feature unsupported in current runtime mode. |
| `E_UNSUPPORTED_FEATURE` | Optional feature is disabled, e.g. NDI. |
| `E_AUTH` | Authentication or role failure. |
| `E_NO_HARDWARE_ENCODER` | No compliant hardware encoder available. |
| `E_NETWORK` | Generic network failure. |
| `E_PREFLIGHT_FAILED` | Preflight did not pass. |
| `E_AUDIO` | Audio graph or device failure. |
| `E_DISK` | A disk write failed: a recording or media file, or the control plane's own audit log or state journal. A new connection whose successful-auth audit row cannot be written is refused with HTTP 503 and this code (§10.1.2, after a failed write; v0.4.9 rows 2 and 7). ~~Recording or media disk failure.~~ |
| `E_TIMEOUT` | Operation timed out (reserved for async network boundaries: TURN vending, WHIP handshake, RSS fetches). |
| `E_TURN` | TURN credential vending failure. |
| `E_ICE` | WebRTC ICE failure. |
| `E_RATE_LIMITED` | The caller exceeded a rate limit (Section 10.7 flood protection). New in v0.3.2. |
| `E_NO_ZEROCOPY` | No zero-copy frame chain on this machine. New in v0.4.5. |
| `E_RECOVERING` | A restarted control plane whose journal says a show was running is waiting (at most 15 s) for the render node's hello to adopt it (§5.9.4). Every command other than `system.status`, `show.getState` and a telemetry subscription is refused with this code; `details.reason` is `"recovering"`. Retry after the hello. New in v0.4.12. |
| `E_NO_PACKAGE` | `graphic.show`/`breaking.show` arrived with no show loaded; load one first. Distinct from `E_NOT_FOUND` (an entity the loaded package does not declare): the recovery differs. v0.4.44 row 6. |
| `E_FALLBACK_MISSING` | The fallback asset could not be read into residency at `show.load`; the load is refused. v0.4.44 row 6. |
| `E_IO` | An `io::Error` surfaced as the engine's `Io` refusal on the directive path. Distinct from `E_DISK`, which is a disk write/fullness failure. v0.4.44 row 6. |
| `E_RECORD_TIMEOUT` | The record thread did not finish within its bounded stop wait; the file is kept as-is and the take force-abandoned. Distinct from `E_TIMEOUT`, which stays reserved for async network boundaries. v0.4.44 row 6. |
| `E_AAC_UNAVAILABLE` | AAC encoding was refused or failed (probe, open, or mid-stream); there is no PCM-substitution path. Already a stable in-tree token, promoted here. v0.4.44 row 6. |
| `E_RECORD_INPUT` | The inputs cannot become a recording (no units, no IDR, odd audio, absurd geometry). Already a stable in-tree token, promoted here. v0.4.44 row 6. |

`E_NO_ZEROCOPY` is **reused, not invented**: the token already exists in the
tree as the frame tap's refusal (`crates/nbe-decode/src/zerocopy.rs`) and
already means exactly this condition, so promoting it to the registry gives the
one condition one spelling instead of two. It is distinct from
`E_NO_HARDWARE_ENCODER`: a machine can have a perfectly good hardware encoder
and still have no shareable-surface chain, and an operator told "no hardware
encoder" would go looking for the wrong thing.

`E_RATE_LIMITED` is distinct from `E_FORBIDDEN_STATE` and MUST NOT be substituted for it: an operator whose ticker injection is throttled needs to know the command was well-formed, permitted, and merely too frequent. A rate-limited command MUST NOT mutate state and MUST NOT bump `stateVersion`.

The six codes appended after `E_RECOVERING` in the table's tail (`E_NO_PACKAGE` …
`E_RECORD_INPUT`) are the engine's `directiveRefused` vocabulary,
promoted to the registry ahead of ack semantics making engine refusal
codes client-visible command codes. Two of them (`E_AAC_UNAVAILABLE`,
`E_RECORD_INPUT`) already existed in-tree as stable tokens and are
**promoted, not invented**, by the same principle as `E_NO_ZEROCOPY`
above. Every token an engine refusal can emit is a registry code: an
engine refusal whose words carry no registered leading token surfaces
as `E_BAD_PAYLOAD` (there is no `E_INVALID` code), and the control
plane's receiver maps any other unregistered engine word to `E_ENGINE`,
preserving the original at the head of the reason (the server's usual
reason redaction still bounds its length) — never an unregistered
string onward, never a dropped refusal.

`details.reason` values (normative; the machine-readable companion to
the code, for a caller that must act rather than display). Only values
riding *error* details are listed first; other `reason`-named fields
are different carriers and are not error details:

| Value | Rides with | Meaning |
|---|---|---|
| `"recovering"` | `E_RECOVERING` | The restarted control plane is waiting for the render node's hello (§5.9.4). |
| `"noRenderNode"` | `E_ENGINE` | No render node is connected, so a directive-sending command was refused before anything changed (v0.4.44 row 2). |
| `"engineRefused"` | the render node's code (registered; `E_ENGINE` for an unregistered word) | The render node refused the command's directive while its reply waited (§5.4). The command's change was undone where nothing had changed it since (`restored`) and left where something had (`conflicted`); `engineCode`, `engineReason` and the command's `stateVersion` ride with it (v0.4.44 row 7). |

Audit-detail (not error-detail) reasons include `"backpressure"` — a
directive was dropped toward a render node whose socket buffer was too
far behind; the drop is counted, audited with this reason, and healed
by resync (v0.4.44 row 2) — and `"the engine restarted"` (the
`guest.reissued` audit row when a guest connect is re-sent after an
engine restart). Frame-field reasons that are *not* details:
`resyncRequest.reason` (`seqGap` | `reconnect` | `internal`, §5.9.3),
carried into resync audit rows as they arrive.
New `details.reason` values land with their code in the same change,
in this table. v0.4.44 row 6.

## 16.0 Command authorization matrix (normative, new in v0.3.2)

The Section 5.3 role descriptions are intent, not a contract; this matrix is the contract. A role may issue a command only where marked. `admin` may issue every command and is omitted from the table. `render` may issue none — it is a receive-and-report channel (Section 5.9), and a command arriving on a `render` session MUST fail with `E_AUTH`.

| Command family | `monitor` | `operator` | `producer` |
|---|:--:|:--:|:--:|
| `show.load`, `show.preflight`, `show.unload` | — | — | ✓ |
| `show.start` | — | — | — |
| `show.adopt` (v0.4.10 row 6) | — | — | — |
| `show.length.set` (v0.4.46 row 21) | — | ✓ | ✓ |
| `show.stop` | — | ✓ | — |
| `preview.*`, `view.*` | — | ✓ | — |
| `scene.*`, `item.*` | — | ✓ | — |
| `element.*`, `graphic.*`, `breaking.*`, `overlay.*` | — | ✓ | — |
| `ticker.*` | — | ✓ | ✓ |
| `soundboard.*`, `audio.*`, `guest.mute` | — | ✓ | — |
| `guest.connect`, `guest.disconnect` | — | — | ✓ |
| `guest.link` *(v0.4.40 row 7)* | — | — | ✓ |
| `guest.revokeLink` *(v0.4.40 row 7: the operator may kick)* | — | ✓ | ✓ |
| `guest.backstage` *(v0.4.46 row 92)* | — | ✓ | — |
| `guest.message` *(v0.4.46 row 93)* | — | ✓ | — |
| `guest.setLayout`, `guest.placeholder`, `guest.configureReturn`, `guest.getTurn` | — | ✓ | — |
| `rundown.*`, `edit.*` *(v0.4.46 row 30)* | — | ✓ | ✓ |
| `browser.*` *(v0.4.46 row 28: a page may be on air)* | — | ✓ | — |
| `input.set` *(v0.4.46 row 39: it opens a camera or a microphone, and it may be on air)* | — | ✓ | — |
| `webcam.set` *(v0.4.46 row 51: other programs are shown the show)* | — | ✓ | — |
| `automation.*` | — | ✓ | — |
| `snapshot.*` | — | ✓ | — |
| `marker.add` | — | ✓ | ✓ |
| `caption.cue` *(v0.4.42 row 2)* | — | ✓ | ✓ |
| `captions.set` *(v0.4.46 row 83)* | — | ✓ | ✓ |
| `clock.configure` | — | ✓ | — |
| `plugin.reload` | — | — | — |
| `record.*`, `stream.*` | — | ✓ | — |
| `system.status`, `system.telemetry.*`, `show.getState` (approved 2026-11-12, sprint E; the operator-shell draft's finding 1) | ✓ | ✓ | ✓ |

Three permissions are deliberate and were previously ambiguous:

1. **`show.start` is admin-only.** Starting a show commits to air; the operator's authority begins once the show is running.
2. **`show.stop` is available to the operator.** Stopping is the emergency path, and gating it behind an absent admin is a worse failure than an unnecessary stop.
3. **`plugin.reload` is admin-only.** It loads code, which makes it a configuration action, not a live one.

Guest admission stays producer-gated (Section 10.7 §3): `guest.connect` is a producer/admin command precisely so no operator-level path to air exists.

## 16.1 Show commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `show.load` | `{ packagePath: string, mode?: "load"\|"reload" }` | no live view; package house rate matches the engine (§7.15) | show `UNLOADED -> LOADED` | `E_BAD_PAYLOAD`, `E_NOT_FOUND`, `E_ENGINE`, `E_PREFLIGHT_FAILED` |
| `show.preflight` | `{ strict?: boolean }` | show loaded | sets preflight state | `E_PREFLIGHT_FAILED` |
| `show.start` | `{ startClock?: boolean, allowWarnings?: boolean }` | preflight passed (see below) | show `LOADED -> RUNNING`, clock `STOPPED -> RUNNING` | `E_FORBIDDEN_STATE` |
| `show.stop` | see below | show running unless force | show `RUNNING -> STOPPED`; outputs quiesced | `E_FORBIDDEN_STATE`, `E_DISK`, `E_NETWORK` |
| `show.unload` | `{}` | not live | show `LOADED/RUNNING -> UNLOADED` | `E_FORBIDDEN_STATE` |
| `show.length.set` | `{ lengthFrames: integer 1–10368000 \| null }` *(v0.4.46 row 21)* | show loaded | none on air: the show's planned length, which the board's timing lane counts back to, is the operator's over the manifest's (`rundown.lengthFrames`) until the next load; `null` returns to the manifest's. The engine is sent nothing. Returns `{ lengthFrames }`, the length now in force or `null` | `E_FORBIDDEN_STATE`, `E_BAD_PAYLOAD`, `E_AUTH` |
| `show.adopt` | `{ force: true }` | a render node is held as unidentified (§5.9.4, case C) and reports a running show | the held node's show taken over as it runs: show `-> RUNNING` from its hello (on-air facts, package path and load generation; no rundown is known, preflight is not re-run); the held connection is resynced with the adopting resync (no `viewItemEnd`), so the picture stays. Admin-only (§16.0) | `E_FORBIDDEN_STATE` (nothing held, or no show running), `E_NOT_FOUND` (its package cannot be read), `E_BAD_PAYLOAD` (no `force`) |
| `show.getState` | `{}` | always | none (read-only: no version bump, no `stateChange`). *`scenes[].elements`: each scene's elements as they air in it, top first (v0.4.46 row 23)* | none |

`show.stop` payload and behavior:

```json
{
  "quiesceOutputs": true,
  "force": false
}
```

When `show.stop` is received:

1. If recording is active, the engine MUST issue an internal `record.stop`.
2. If streaming is active, the engine MUST issue an internal `stream.stop`.
3. The engine MUST wait up to 2 seconds for graceful output shutdown.
4. The show clock then transitions to `STOPPED`.
5. If graceful shutdown exceeds 2 seconds, the engine MUST force-stop outputs and log a warning.

| `quiesceOutputs` | `force` | Active outputs | Result |
|---:|---:|---|---|
| true | false | yes | graceful automatic stop |
| true | true | yes | immediate stop, warning logged |
| false | false | yes | fail with `E_FORBIDDEN_STATE` |
| false | true | yes | immediate stop |
| any | any | no | stop show |

Recording remains crash-safe because fragmented MP4 or MKV fragments are already written.

**What "graceful" means (normative, clarified in v0.3.2).** Step 3's two-second wait is a wait for the render node's `appliedStateVersion` acknowledgement of the stop directives, per Section 5.9.5. An implementation that waits for nothing, or that treats its own state mutation as the acknowledgement, does not implement this step: the timeout branch must be reachable in production, not only under test. On timeout the engine force-stops outputs and logs a warning naming the elapsed window.

**`show.start` and preflight warnings (normative, clarified in v0.3.2).** Against the Section 19.1 exit codes:

| Preflight outcome | `show.start` |
|---|---|
| exit `0` (air-ready) | permitted |
| exit `1` (warnings only) | refused with `E_FORBIDDEN_STATE` unless `allowWarnings: true` is passed explicitly |
| exit `2` (errors) | refused with `E_FORBIDDEN_STATE` |
| exit `2` with `canOpen` (§19.2) *(v0.4.46 row 44)* | each file the show is still without is a warning, as for exit `1`; permitted once every one is found (§16.4a (11)) and ready, and there is no other warning |

A warnings-only package is loadable — warnings exist to be seen and judged — but going to air on one is an explicit operator decision, never an inference. `airReady` remains true only at exit `0` (SPEC 19.1).

## 16.2 View/Preview commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `preview.set` | `{ itemRef: string }` | item exists and READY/ARMED | target `READY -> ARMED`; previous preview may return to READY; a clip on the Preview waits on its first frame *(v0.4.46 row 4)* | `E_NOT_FOUND`, `E_ASSET_MISSING` |
| `preview.play` | `{ playing: boolean }` *(v0.4.46 row 4)* | an item on the Preview | the Preview's clip runs on from the frame it waits on (`true`) or waits on the frame it shows (`false`); a live input or a loop runs either way; `previewPlaying` follows, until the next `preview.set` | `E_FORBIDDEN_STATE` |
| `view.take` | see below | preview armed; its camera or guest is there, or `anyway: true` (§11.5.3, v0.4.46 row 73) | preview item becomes LIVE or PLAYING; previous live becomes READY; audio transition executes; with `ready: "next"` the next scene is in the Preview (below, v0.4.46 row 75) | `E_FORBIDDEN_STATE`, `E_AUDIO`, `E_ENGINE` |
| `view.cut` | `{ itemRef: string, anyway?: boolean, ready?: "next" \| "nothing" }` | item exists; its camera or guest is there, or `anyway` (§11.5.3, v0.4.46 row 73) | immediate view switch to item; to the item on air under the slate, the slate off | `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `view.tbar` | `{ position: 0…1, transition?: "mix" \| "wipe" \| "move", durationFrames?: 1…600, direction?: "right" \| "left" \| "down" \| "up", ready?: "next" \| "nothing", letGo?: true }` *(v0.4.46 row 9; `move`, row 18; `ready`, row 75; `letGo`, row 80)* | the first move off the top: an item on the Preview, and no slate up; later moves: a take in the hand | the first move with `position` above 0 is a take of the Preview's item that the hand holds (a mix unless `transition` names a wipe; `durationFrames` sets only its sound's length; `direction` a wipe's edge): the item is on air from that move, as with `view.take`, and the View shows it at `position`; `tbar` is `{ item, position }`. Later moves carry it on or back (one to where it is changes nothing and sends nothing); 1 completes it and `tbar` is null. *(v0.4.46 row 80)* `letGo: true` says that the hand has left the bar at `position`: before 0.5 the take is given back, from 0.5 on it is finished, by itself, over the frames its transition takes for the way that is left (30 at most); a `position` of 0 gives it back at once. Given back, the item that was on the View is there again, since the frame it went on air, in the state it had, and the one that was coming is in the Preview, unless another was put there by hand; `tbar` is null. An item that is MISSING or in ERROR by then is not put back: letting go finishes. `letGo` with no take in the hand changes nothing. Any other take, a cut, a recall, a load, an unload or a render-node resync lets go of it (`tbar` null) | `E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE` (nothing on the Preview, or the slate up, at the first move) |
| `view.fallback` | `{ on?: boolean, reason?: string }` | always allowed to put up | VIEW switches to fallback slate; with `on: false` (v0.4.46 row 73) the operator's slate comes off and the item under it is on air as it was (§7.14) | `E_FORBIDDEN_STATE`, `E_ENGINE` |
| `view.ftb` | `{ on: boolean, durationFrames?: integer 1..600 }` *(v0.4.20 row 1)* | always allowed | the View fades to black (`on`) or back over `durationFrames` (default 30); `ftbActive` follows `on` (§7.16) | `E_BAD_PAYLOAD` |

`view.take` payload schema:

```json
{
  "transition": { "enum": ["cut", "mix", "wipe", "sting", "move", "dve"] },
  "preset": { "type": "string" },
  "durationFrames": { "type": "integer", "minimum": 0, "maximum": 600 },
  "direction": { "enum": ["right", "left", "down", "up"] },
  "shape": { "enum": ["edge", "diagonal", "circle", "clock", "doors", "blinds"] },
  "softness": { "type": "number", "minimum": 0, "maximum": 1 },
  "matteAssetId": { "type": "string" },
  "anyway": { "type": "boolean" },
  "ready": { "enum": ["next", "nothing"] },
  "audio": {
    "type": "object",
    "additionalProperties": false,
    "properties": {
      "transition": { "enum": ["follow", "crossfade", "cut", "mute"] },
      "durationFrames": { "type": "integer", "minimum": 1, "maximum": 600 },
      "rampMs": { "type": "number", "minimum": 5, "maximum": 50 }
    }
  }
}
```

Defaults:

```json
{
  "transition": "cut",
  "audio": { "transition": "follow", "rampMs": 10 }
}
```

The `transition` default applies only when the payload names no transition **and** its `preset` names no kind: a preset's `kind` is the take's transition unless the payload names one (v0.4.40 row 2). A wipe carries its `direction` (`right`, `left`, `down`, `up`), the payload's over its preset's, `right` when neither names one (v0.4.43 row 1); a slide and a swipe carry theirs the same way, and no other kind carries one (v0.4.46 row 20). A dip carries its `color` (`#rrggbb`), the payload's over its preset's, `#000000` when neither names one; no other kind carries one (v0.4.46 row 20). A sting carries its `stingAssetId` and `cutPointFrame`, each the payload's over its preset's; both are required, the asset must be a plain clip of the package (`video` or `alphaVideo`, no `loop`), and a sting carries no `durationFrames`: `E_BAD_PAYLOAD` for a missing clip or cut point or a clip that is not plain, `E_NOT_FOUND` for an unknown asset. Behind a sting the item goes on air at the cut point (v0.4.43 row 2). A transition this build does not draw (§19.2.2: `move`, `dve`; the wipe is drawn since v0.4.43 row 1, the sting since row 2) resolves as a `cut`, carries no transition length, and the result's `data.transition` says so: `{ requested, aired: "cut", reason }` (v0.4.40 row 2).

If `transition == "mix"` (or `"wipe"`, v0.4.43 row 1; `"move"`, v0.4.46 row 18; `"slide"`, `"swipe"` or `"dip"`, row 20) and `audio.durationFrames` is absent, audio crossfade duration MUST equal video `durationFrames`.

If `preset` is present, the named transition preset supplies kind, duration, easing, and per-element overrides; explicit fields in the payload override the preset.

*(v0.4.46 row 61)* **A take that names a kind and no preset goes the way the show's key of that kind does** (§16.4a, 13): its length, side, shape, edge, picture, colour and easing, each unless the payload names it. So does the first move of a `view.tbar`, and a take a binding or a rule makes. A wipe carries its `shape`, `softness` and `matteAssetId` as it does its `direction`, and no other kind carries one. A `shape` in the payload is not overridden by a key's or a preset's picture. A `matteAssetId` in the payload that the show does not have is `E_NOT_FOUND`, and one that is no picture `E_BAD_PAYLOAD`; the render node refuses an unknown `shape` and a `softness` outside 0 to 1, changing nothing.

*(v0.4.46 row 75)* **What is in the Preview after a take (normative).** A take of the Preview's item leaves the Preview empty. With `ready: "next"`, on `view.take`, `view.cut` or the first move of `view.tbar`, the control plane puts another item there in the same change of state: the first one after the item taken, in the running order, that is not skipped, not on the View, not `MISSING` or `ERROR`, does not wait for a file, and has its camera or guest there (§11.5.3); after the last one, the item that leaves the View, under the same conditions; else none. One that is `DONE` is made ready again. An item that is in the Preview and is not the one taken stays there. The item goes to the render node with the take, as the directive's `thenPreview`, and is cued as `preview.set` cues it: one directive, one frame boundary. `ready: "nothing"` leaves the Preview empty. A take that names neither does as the last take that named one, so a rule's cut and a deck's TAKE leave the monitors as the operator's own do; until one has, the Preview is left empty.

A move's directive carries its preset's `easing` when the engine draws it: `linear`, `easeIn`, `easeOut` or `easeInOut`; none means `easeInOut`. The render node refuses any other, changing nothing *(v0.4.46 row 18)*. A slide's and a swipe's the same *(row 20)*. A dip's directive carries its `color`; the render node refuses one that is not `#rrggbb`, changing nothing *(row 20)*.

The directive that puts an item on the View may carry `handPosition` (0 to 1, v0.4.46 row 9): a take the operator's hand holds on the T-bar. It is a mix, a wipe or a move *(v0.4.46 row 18)*, or a slide, a swipe or a dip *(row 20)*, whose progress is that position on every frame, not the clock's over `durationFrames`; `view.tbar` moves it on or back, and 1 completes it. *(v0.4.46 row 80)* The directive `view.tbar` carries `{ position, overFrames?, back?: { itemRef, remainingFrames? }, thenPreview? }`: with `overFrames` the take goes to `position` by itself from the next frame, over that many; with `back` the item named is the View's again from the next frame (`null`: none), at the start it had, its end `remainingFrames` away if it has one, and `thenPreview` is staged on the Preview. The render node refuses a `handPosition` outside 0 to 1, or on any other transition, changing nothing. A take landing while one is held starts from the displayed blend, as it does over a timed mix. The sound arrives as a timed mix's does, over `durationFrames` (15 when none is named) from the first move: in this build it does not follow the hand.

## 16.3 Scene commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `scene.arm` | `{ sceneId: string }` | scene exists | scene ARMED in preview. *In this build: refused `E_UNSUPPORTED_FEATURE`, changing nothing; the render node draws a scene only as an item's, through a take. An undeclared scene is `E_NOT_FOUND` first (v0.4.44 row 1)* | `E_NOT_FOUND`, `E_ASSET_MISSING`, `E_UNSUPPORTED_FEATURE` |
| `scene.apply` | `{ sceneId: string, target: "view"\|"preview" }` | scene exists | scene applied to target bus. *In this build: refused as `scene.arm` is (v0.4.44 row 1)* | `E_NOT_FOUND`, `E_FORBIDDEN_STATE`, `E_UNSUPPORTED_FEATURE` |

## 16.4 Sequence/item commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `item.arm` | `{ itemId: string }` | item exists | item `READY -> ARMED` | `E_NOT_FOUND`, `E_ASSET_MISSING` |
| `item.unarm` | `{ itemId: string }` | armed | item `ARMED -> READY` | `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `item.stop` | `{ itemId: string }` | playing | item `PLAYING -> READY` | `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `item.reset` | `{ itemId: string }` | item in `DONE`, `MISSING`, or `ERROR` | item `-> READY` | `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |

`item.arm`, `item.unarm` and `item.reset` change §17.3's item states, which the control plane keeps; they send the render node nothing (v0.4.44 row 1). `item.stop` reaches it: it ends what is on air.

`item.reset` is new in v0.3.2. Section 17.3 has always defined `reset` transitions out of `DONE`, `MISSING`, and `ERROR`, but no command produced that event, so those states were terminal for any client — an item that failed once could not be recovered without reloading the show. `item.reset` on an unrecoverable `ERROR` MUST leave the item in `ERROR` (the Section 17.3 "unrecoverable" row) and report `E_FORBIDDEN_STATE`.

**`sequenceRef` is retired in v0.4.** v0.3.2 reserved it: `Item.kind = "sequenceRef"` and the `sequence.*` commands described nested sequences, while the schema declared exactly one Sequence — `rundown` — whose `items` are Items, not Sequences. There was no registry to resolve a `sequenceRef` against, and the hook sat unresolvable for four patch levels.

v0.4 withdraws it rather than resolving it, on evidence gathered against a procedure fixed **before** the evidence was collected (`docs/review-midpoint-report.md` §6): zero references to `sequenceRef` in any P1–P6 manifest, fixture or wire log, and no Prompt 07–13 upgrade pass naming a requirement the flat rundown cannot express. Companion mapping, crossfades and overlays were disqualified as evidence in advance, because none of them interacts with sequence structure.

Accordingly:

1. `Item.kind` no longer admits `sequenceRef`. A manifest carrying one is invalid and preflight MUST fail it.
2. `sequence.arm` and `sequence.unarm` are removed from the §16 command surface.
3. `Sequence` remains a flat, ordered container of Items. `rundown` is the only Sequence.

Deleting a reserved hook is cheaper than maintaining a fiction. If nested rundown blocks are wanted later, they arrive as a designed schema revision with a registry — not as a hook nobody could implement.

`VOCABULARY.md`'s "recursive, ordered container of Items" is corrected to match with this revision.

## 16.4a Running-order commands *(v0.4.46 row 30)*

The package holds the show as written and is never changed. A **running-order plan** lies over it: the ids in the order they air, the ids that are **skipped**, the **added** items, each another airing of an item or a scene of the package, *and the scenes made or changed by hand (v0.4.46 row 37)*.

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `rundown.move` | `{ itemId: string, beforeItemId: string \| null }` | both items are in the running order | the item goes in front of `beforeItemId`, or to the end for null | `E_NOT_FOUND` |
| `rundown.skip` | `{ itemId: string, skip: boolean }` | the item is in the running order | the item is skipped, or back in the show; its place and its §17.3 state are unchanged | `E_NOT_FOUND` |
| `rundown.add` | `{ itemId: string, beforeItemId: string \| null }` or `{ sceneId: string, beforeItemId: string \| null }` or `{ file: string, name: string, beforeItemId: string \| null }` *(v0.4.46 row 36)* or `{ scene: { name: string, elements: [...] }, beforeItemId: string \| null }`, `elements` as `scene.set`'s *(v0.4.46 row 37)*, or `{ scenes: [ { sceneId, graphic? } \| { name, elements, graphic? } ], beforeItemId: string \| null }`, one to twelve *(v0.4.46 row 68)*; each of the others with `graphic?: { templateId, fields, seconds? }` *(v0.4.46 row 34)* | the item is in the running order, or the package has the scene, or the show's media folder has the file; fewer than 200 added, and ~~40 files~~ 40 videos and 150 pictures *(row 62)* and 40 charts *(row 70)*; the graphic's template exists | a new item, `READY`, in front of `beforeItemId` or at the end: the item again with all it declares; or, for a scene, the show's first item that plays it again, else the scene alone, live and untimed; or, for a file, a scene of its own (8); or a scene of the operator's making (9). A copy has the graphics of the item it was made from, and `graphic` with them. The reply's `data.itemId` is its id, `<id>-2`, `-3` …; for `scenes`, every scene of a story and `data.itemIds` (15) | `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `rundown.remove` | `{ itemId: string }` | an added item, not on the View | the item leaves the running order *(v0.4.46 row 78: and the Preview, rule 2)* | `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `rundown.graphic` | `{ itemId: string, templateId: string, fields: object \| null, seconds?: number }`, 1 to 600 *(v0.4.46 row 34)* | the item is in the running order; the template exists; for null, the item has a graphic from it; fewer than 200 given | the item has this graphic, in place of the one it had from the same template; or, for null, has it no more | `E_NOT_FOUND`, `E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE`, `E_AUTH` |
| `scene.set` | `{ sceneId: string, name?: string, elements?: [ { id, children? } \| { id, of: sceneId } \| { source: { kind: "camera" \| "guest" \| "browser" \| "media" \| "scene", id }, box?, audio?, atEnd?, fill? } \| { file, name, box?, audio?, atEnd?, fill? } \| { group: [ id, … ] } \| { slides: { pictures: [ { assetId } \| { file, name } ], … }, box? } ] }`, one of the two at least, at most 24 elements *(v0.4.46 row 37; `slides` row 62, on an `id` too)* | the show has the scene; an `id` is in it, or in the scene `of`; a `media` was put into the show, or is a video or a picture of its own that is there *(v0.4.46 row 64)*; a `file` is in the show's media folder, as `rundown.add`'s (8); fewer than 200 scenes made or changed | the scene has this name; what is in it is this list, the lowest first (9). `data`: `{ sceneId, elements }`, the elements' ids | `E_NOT_FOUND`, `E_ASSET_MISSING`, `E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE`, `E_AUTH` |
| `asset.set` | `{ files: [ { assetId: string, file: string, name: string } ] }`, 1 to 100 *(v0.4.46 row 44)* | the show was loaded without each `assetId`, which is not a see-through video (`alphaVideo`); each `file` is in the show's media folder, as `rundown.add`'s (8), a sound (`.wav`, `.mp3`, `.m4a`, `.aif`, `.aiff`) for a sound, a video or a picture for either of those, a chart for a chart *(row 70)*; one that would go is not on the View | each file is that asset from here on (11) | `E_NOT_FOUND`, `E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE`, `E_AUTH` |
| `transition.set` | `{ kind: "mix" \| "wipe" \| "move" \| "slide" \| "swipe" \| "dip", durationFrames?: 1…600, direction?: "right" \| "left" \| "down" \| "up", shape?: "edge" \| "diagonal" \| "circle" \| "clock" \| "doors" \| "blinds", softness?: 0…1, picture?: { assetId: string } \| { file: string, name: string }, color?: string }` *(v0.4.46 row 61)* | show loaded; the kind has what is named; a picture is one of the show's, or a picture in its media folder | the show's key of that kind goes this way: what is named is so and the rest is as it was, a `shape` taking a picture's place; with the kind alone, as the show was written. Nothing on the air changes | `E_BAD_PAYLOAD`, `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `rundown.restore` | `{}` | show loaded; no added item on the View | the show as written | `E_FORBIDDEN_STATE` |
| `edit.undo` | `{}` | there is a change to take back | the last change above, or of an element by `element.toggle` or `element.set` *(v0.4.46 row 33)*, is undone. `data`: `{ did, itemId, elementId, sceneId }`, what was undone: `itemId` for the running order; `sceneId` for a scene, with the one element that came or went *(row 37)*; `elementId` for an element, with the scene it was changed in, or null for every scene | `E_FORBIDDEN_STATE` |
| `edit.redo` | `{}` | an undo not followed by another change | it is done again; `data` as `edit.undo` | `E_FORBIDDEN_STATE` |

1. **What plays by itself passes over what is skipped.** The item after another (`autoFollow`, the deck's Preview step, a surface's "next") is the first after it in the running order that is neither skipped nor `MISSING` or in `ERROR`. A command that names a skipped item plays it: skipping is no lock.
2. **On air, the order is not the picture.** No command here changes what the View shows. An item on the View or the Preview can be moved and skipped; an added one on the View cannot be removed, by `rundown.remove` or by an undo, a redo or a restore that would remove it. *(v0.4.46 row 78)* One in the Preview can, by a role that may `preview.set`; for another role it is refused as on the View. In its place comes what was in the Preview before it; if that is no longer in the running order, is skipped, is on the View or could not be shown now, the nearest item that is none of these, those after it first; with none, the Preview is empty. The render node is told in the same directive, `rundown.items` with `preview: <itemId> | null`, which is there only then.
3. **The plan is the operator's, per show.** It is kept by `showId`, journaled, and laid over the package at each load. A package edited since keeps what still fits: what the package no longer has goes, and what it has gained stands after the item it follows there.
4. **The render node hears only of the added items, the items' graphics, the files and the scenes that are not as written** (`rundown.items`, `{ added: [{ id, of, sceneRef }], graphics: [{ itemId, templateId, fields, seconds }], media: [{ id, file, kind }], scenes: [{ id, elements }] }`, each a whole set, whenever one changes; with `elementPatches` when the same step changed those, as a restore does, and `preview` when it took an item out of the Preview (2)). It resolves an item by its id and has no order to keep.
5. `show.getState`'s `rundown` is in the running order. `changed` says it differs from the show as written, `undo` and `redo` what those commands would do (`{ did, itemId, elementId, sceneId }`, or null), and each item carries `skipped`, `added`, `graphics` (`[{ templateId, fields, seconds }]`) and `media` (`{ name, file, state, reason }` for an item that plays a file put into the show, ~~else null~~ *or that waits for one: its scene shows files alone and none is ready; else null)*. *`files` is the files put into the show, `[{ id, name, file, kind, state, reason }]`, and `cameraIds` the cameras its scenes have; `cameraIds`, `guestIds` and `browsers` also name what the scenes had as written, a guest who is connected and a page that is open, so that one taken out of its last scene can be put back or let go (v0.4.46 row 37).* *`media` is every video and picture that can be put into a scene, the package's own before the files put in, `[{ id, name, kind, state, path, durationFrames, shape }]`: `name` null for one of the package's own, `durationFrames` null for a loop, a picture and a file not measured yet (v0.4.46 row 64), `shape` the height of its picture over its width in parts of the View, 1 for one shaped as the View, null for one not measured yet (row 69).*
6. *(v0.4.46 row 33)* **One list holds both.** A change of an element stands in the same list as a change of the order. Changes of one element's place, or of its opacity, in one scope, each within a second of the one before, are one change. A change a rule makes (§13.3) is not in the list. A step that is an element's asks for the right to change elements: a `producer`'s is refused `E_AUTH` (§16.0). After a step that was an element's, the render node is sent `element.patches`, `{ patches }`: every element's changes, the whole set, as `show.resync` carries them (§5.9.4).
7. *(v0.4.46 row 34)* **An item's graphic is one of that item's pictures.** It is drawn over the item's scene and under the overlays, in the box §16.5 gives a graphic of its template, wherever the item is: on the Preview before it airs, and on the View, where any transition carries it with the scene it belongs to. It is there while the item is, or for the first `seconds` of the item on the View, fading over the last eight frames; on the Preview it stays. Its text is shaped before the command is answered. Being the scene's own, it is in the clean feed (§9.6), as an element the scene declares is. To change a graphic of the item on the View, or of one a transition is still taking off it, is to change what is on air, so a command here that would do it, an undo among them, needs the right to `graphic.show`: a `producer`'s is refused `E_AUTH`. The words of one are at most 4000 characters as JSON.
8. *(v0.4.46 row 36)* **A file put into the show is a scene of the plan, not of the package.** `show.getState` gives `mediaFolder`, the loaded show's own folder on the control plane's Mac (`media/show-<showId>` in its state directory, or in `NBE_MEDIA_DIR`); a client on that Mac puts a file there and names it in `rundown.add` by its name alone: letters, digits, dots, dashes and underscores, ending in `.mp4`, `.mov`, `.m4v` or `.png`, or, for a chart *(row 70)*, `.json` or `.csv`. A path, a link or a folder is refused. It becomes a scene of one element, shown whole in the middle of the frame, with the id `media-<name>`; the same file again is another item of that scene. It leaves the show with the last item that plays it *(or the last scene it was put in, row 37)*, and an undo brings it back. An item of it may be staged at once; `view.take`, `view.cut` and the start of a `view.tbar` refuse it `E_FORBIDDEN_STATE` while it is `loading` and `E_ASSET_MISSING` when it `failed`, and what plays by itself passes over it (1). If it fails while it is on the View (a render node started again, the file gone), the render node shows the slate and the item is `MISSING`. A copy in the folder that no item plays is deleted when the show is loaded, a week or more after it came.
9. *(v0.4.46 row 37)* **A scene is what is in it, the lowest first.** A scene is made of the cameras, the guests, the web pages and the files the show has, or has what another scene has, as it is there (`of`); the package's own scenes change the same way. What comes from the package stays a reference to it, so an edit of the package between two runs is seen in the scene, and what the package no longer has is not in it. A new element is where `box` says, the whole View when it says nothing, and a file's picture is shown whole in the middle of its box. *(row 69)* It may come in a `frame` (§7.19), whose box `box` then is, whatever the shape of the picture in it, and `{ frame, box? }` alone is a `card`. *(row 86)* A video may come with what it does after its last picture, `atEnd` (§12.8.2; one that is a loop goes round already), and a video or a picture with `fill: true` covers the whole View: in the middle, as large as nothing of the View is left, what is too much of it outside. It has the id the show knows its source by, so that MOVE (§9.4) pairs it with the same source in another scene and an unscoped `element.set` finds it; the same source again in one scene has an id of its own. A scene of the operator's has the id `scene-<name>`, leaves the show with the last item that plays it, and comes back by an undo; an id used once is not used again while an undo or a kept change could name it. A scene put back by hand as the package has it is the package's again. What is in a scene on the View is on the air, so to change it needs the right to `element.set`: a `producer`'s is refused `E_AUTH`. An item is refused as in (8) when files are all that its scene shows and none is ready.
10. *(v0.4.46 row 37)* **The show opens the way it was left.** What a hand changed of an element (§16.5) is kept with the plan, and is there at the next load; what a rule changed (§13.3) is that night's. `rundown.restore` puts both the order and the elements back as written, in one step and one undo; with such a change kept, it and that undo ask for the right to `element.set` as (6) does.
11. *(v0.4.46 row 44)* **A show opens with some of its files missing, and a found file has the missing one's place.** `show.load` opens a package whose preflight says `canOpen` (§19.2), and tells the render node which assets it is without (`missingAssets`, §5.9.4). `show.getState`'s `missing` lists them, `[{ id, kind, source, found, state, reason }]`: `state` is `missing` until a file is found, then that file's (8), and `found` its name; `warnings` says in words what stands between the show and the air (§16.1). What a scene has besides is shown. An item whose scene shows files alone, none of them there, is refused `E_ASSET_MISSING` and passed over as in (8), its `media` naming the file; so is a sound by `soundboard.play`; a sting without its clip, or with a picture in its place, is the cut under it. `asset.set` puts a file of the media folder in the place of each asset it names, in every scene and overlay that shows it: in the package's scenes whole in the middle of the element's box, in an overlay in the element's box as it is. A video in the place of a loop goes round. It is one change, and one undo takes it back; another file for the same asset takes the first one's place. A file the viewers would see come, in a scene on the View or an overlay over it, takes the right to change what is on the air (`element.set`), and so does, while the show runs, taking a found file away or putting another in its place, whatever shows it: its sound may be playing, or a transition be made of it. A role without that right is refused `E_AUTH`, for the undo too. What was found is kept with the plan, by the asset's id, and is no change of the show: `changed` does not count it, and `rundown.restore` leaves it. At a load that finds the file where the package has it, it is the package's again.
12. *(v0.4.46 row 60)* **Scenes in a scene, and groups, are made the same way.** A `source` of kind `scene` puts another scene of the show in, by its id; a scene that would then be in itself is refused `E_BAD_PAYLOAD`, and one past §7.7's four deep or eight in all `E_FORBIDDEN_STATE`. `{ group: [ids] }` makes those elements of the scene one group, in its place in the list, with an id of its own; `children` on a group says what is in it from now on. An id in neither the scene nor the list is `E_NOT_FOUND`; one thing in two groups, or a group in itself, `E_BAD_PAYLOAD`. A group with nothing left in it is gone, by the same change. **What goes into a group or out of one stays where it is seen**: its box is written anew as a part of what it is in now, by the same command and the same undo; a graphic's, a ticker's and a clock's, which is fixed (§16.5), is not. A made scene, or a file, that another scene has in it is in the show for as long as that scene is. In `show.getState` each element of a scene has `group`, the id of the group it is in or null, and a sub-scene's `source` is `{ kind: "scene", id }`. An undo of a change of groups says `did: "group"`.
13. *(v0.4.46 row 61)* **The show's transition keys are part of the plan.** There is one for each of `mix`, `wipe`, `move`, `slide` and `dip` in every show, and for `swipe` when the package has a preset of it. Each goes as the package's first preset of its kind, and what that does not say as the kind goes by itself: 0.5 s for a mix, 2/3 s for a wipe, a move, a slide and a swipe, 1 s for a dip, at the house rate. `transition.set` changes how one goes, keeping what it does not name; it changes nothing on the air, and a take under way goes on as it began. A picture of the media folder is put into the show as a file is (8), and is in it for as long as a key goes by it. A key set to go as the package has it is the package's again. `show.getState` gives `switches`, the keys in their places, `[{ kind, durationFrames, direction?, shape?, softness?, matteAssetId?, color?, changed }]`, with `{ kind: "sting", changed: false }` last when the package's first sting has its clip; and `pictures`, `[{ id, name }]`, what a wipe can go by: the show's pictures but for the slate and those that are missing. `edit.undo` says `did: "transition"`.
14. *(v0.4.46 row 62)* **A slideshow is made, and changed, the same way.** `{ slides }` puts a new one in, with `pictures` and any of §7.17's other fields; on the `id` of one that is there, it changes what it names, `pictures` being the whole list. A picture is one the show has, by its id, or a file of the media folder, which is put into the show as a file is (8) and is in it for as long as the slideshow has it; a video is refused `E_BAD_PAYLOAD`, and so are `slides` on what is no slideshow. The same picture twice is there once. A slideshow is without the pictures the show has no more, and with none of them left one that was made here is gone. One of its pictures ready is something to see: an item whose scene shows nothing else may go on the air (8). In `show.getState` such an element has `slides`, `{ seconds, change, changeSeconds, loop, hideWhenDone, byHand, fill, pictures: [{ id, name, state, path }] }`, `path` being where the file is on that Mac, and the show's own `slides` says where each is that is on the View or in the Preview (§5.9.3). An undo of a change of one says `did: "slides"`.
15. *(v0.4.46 row 68)* **A story is several scenes in one step.** `scenes` gives one to twelve of them, the first first: each is a scene the package has, `{ sceneId }`, or one of the operator's making (9), `{ name, elements }`, and each may have its own `graphic` (7); there is none beside `scenes`. They stand one after the other in front of `beforeItemId` or at the end. All of them are in the show or none is: one that cannot be made refuses the command, and nothing has changed. The reply's `data.itemIds` are their ids in order, and `data.itemId` the first one's. It is one change in the list (6), `did` being `story`, and one `edit.undo` takes all of it out. A `source` of kind `media` and a `file` may have `audio: { gainDb?, muted? }`, the level its element has in the scene that is made; on any other source it is `E_BAD_PAYLOAD`, for a microphone is the show's.

## 16.5 Element/graphic commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `element.toggle` | `{ elementId: string, scope?: string, visible?: boolean }` | element exists | element visibility toggled. ~~*In this build: refused `E_UNSUPPORTED_FEATURE`, changing nothing: the render node has no route for it. An undeclared element is `E_NOT_FOUND` first (v0.4.44 row 1)*~~ *Every element with the id, from the next frame ~~until the next load~~ (kept with the show when a hand made it, §16.4a rule 10, v0.4.46 row 37); `visible` absent flips the element's current visibility, and the render node is sent the result (v0.4.44 row 5).* ~~*`scope` is refused `E_UNSUPPORTED_FEATURE`, changing nothing: item scoping is not built.*~~ *`scope` is a scene that declares the element: the change is that scene's own, and with no `visible` it flips what that scene shows now; one with no scope is the last word on visibility, and each scene's own gives way. A scope that names no scene of the show, or a scene that does not declare the element, is `E_NOT_FOUND`, after an undeclared element (v0.4.46 row 22)* | `E_NOT_FOUND`, `E_UNSUPPORTED_FEATURE` |
| `element.set` | `{ elementId: string, scope?: string, patch: { visible?, opacity?, transform?, chromaKey?, effects?, audio?, frame?, chart?, entrance?, atEnd? }, overFrames? }` *(`entrance`, `overFrames`: v0.4.46 row 65; `atEnd`: row 84)* | element exists | element properties updated. ~~*In this build: refused as `element.toggle` is; there is no keyer for `chromaKey` either (v0.4.44 row 1)*~~ *Each patch lays over the last: `visible`, `opacity` (0–1) and, for a picture element, `transform` (the whole box, in the schema's ranges *: as far as 100 frames from the frame, and as large, since v0.4.46 row 60*). Refused `E_UNSUPPORTED_FEATURE`, changing nothing: ~~`chromaKey` (no keyer), `transform.crop` (nothing draws a crop),~~ the `transform` of a graphic, ticker or clock, and its `chromaKey` (v0.4.46 row 57). What a `chromaKey` does not name stays as it is, also while it is off; the first one turns it on, `{ enabled: false }` leaves the colour in, and the render node is sent the whole key; neither is for a slideshow, `E_UNSUPPORTED_FEATURE` (row 62); `transform.crop` is `{ u, v, w, h }`, the part of the picture that is in the box, at least a hundredth each way, and a `transform` without one leaves it as it is (row 58). `effects` is how its picture looks (§7.18), each by itself: one that is not named stays as it is, in every scene, and 0 takes one away; not for a graphic, ticker, clock or slideshow, `E_UNSUPPORTED_FEATURE` (row 66). `audio` is a video's own sound, `{ gainDb?, muted? }`, −60 to +12 dB, each by itself (§8.11); of anything else, or for every scene when a camera, a guest or a page has the name in one, `E_UNSUPPORTED_FEATURE` (row 67). `frame` is what is round it, and its words (§7.19), each part by itself; not for a graphic, ticker, clock or group, and a `card` has no `effects`, `chromaKey` or crop, `E_UNSUPPORTED_FEATURE` (row 69). `chart` is how a chart is shown, `{ look?, lines? }` (§7.20), each by itself; of anything else, and `effects`, `chromaKey` or a crop of a chart, `E_UNSUPPORTED_FEATURE` (row 70). `entrance` is how it comes and goes, `{ kind?, durationFrames? }` (§7.4); what it does not name stays. `atEnd` is what a clip does after its last picture, `stay`, `hide` or `again` (§12.8.2); of anything else, `E_UNSUPPORTED_FEATURE` (row 84). `overFrames`, 1 to 600, is how long the render node takes to where the patch has it; without it, it is there on the next frame. It is of this one change and is not kept (row 65). An undeclared element is `E_NOT_FOUND` first (v0.4.44 row 5). `scope`, as `element.toggle`'s: that scene's own change, and a graphic's box stays fixed in a scene too; a patch with no scope gives each scene's own change to the same fields way (v0.4.46 row 22)* | `E_BAD_PAYLOAD`, `E_NOT_FOUND`, `E_UNSUPPORTED_FEATURE` |
| `slides.step` | *(v0.4.46 row 62)* `{ elementId: string, scope?: string, by: 1 \| -1 }` or `{ elementId: string, scope?: string, assetId: string }` | the element is a slideshow, on the View or in the Preview; with a `scope`, that scene's; the picture is one of its | it goes on to the next picture, back to the one before, or to the one named, on the View when it is there and else in the Preview; that picture has its whole time from there. After the last one and before the first one the way leads round with `loop`, and else nowhere; from nothing (`hideWhenDone`) either way leads to the first one. No state changes (§7.17) | `E_BAD_PAYLOAD`, `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `graphic.show` | `{ templateId: string, fields: object, elementId?: string, z?: integer, seconds?: number }`, `z` from −100000 to 100000 | template exists | graphic element becomes visible, over every scene, until it is hidden; with `seconds` (1 to 600, v0.4.46 row 34), until then at the latest, fading over its last eight frames | `E_NOT_FOUND`, `E_BAD_PAYLOAD` |
| `graphic.hide` | `{ elementId?: string, templateId?: string }` | graphic visible/known | graphic hidden | `E_NOT_FOUND` |
| `graphic.update` | `{ elementId: string, fields: object }` | graphic exists | graphic fields updated | `E_NOT_FOUND`, `E_BAD_PAYLOAD` |
| `breaking.show` | `{ headline: string, subhead?: string, seconds?: number }` | breaking template exists | breaking banner visible, with `seconds` as `graphic.show`'s | `E_NOT_FOUND` |
| `breaking.hide` | `{}` | breaking visible or hidden | breaking banner hidden | none |

**Backing fill (added 2026-11-16; #110 and its follow-up).** A text element's fields, declared or in a `graphic.show`, MAY carry `backingColor` (`#rrggbb`), `backingOpacity` (0 to 1, clamped; 1 when absent) and `backingPadding` (View pixels, 0 to 512, clamped; 0 when absent). With a `backingColor`, a solid fill of the element's whole box is drawn under its text at `backingOpacity` times the element's opacity, and the text is laid out and drawn inset `backingPadding` pixels from every edge of the box. Without a `backingColor` (or with one that does not parse) there is no fill and no inset. A runtime graphic takes its host element's three values; its own fields override them.

## 16.6 Overlay commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `overlay.show` | ~~`{ overlayId: string, animation?: string }`~~ `{ overlayId: string, animation?: { durationFrames?, delayFrames?, easing? } }` *(v0.4.18 row 2)* | overlay exists | overlay visible with its enter animation | `E_NOT_FOUND` |
| `overlay.hide` | ~~`{ overlayId: string }`~~ `{ overlayId: string, animation?: { durationFrames?, delayFrames?, easing? } }` *(v0.4.18 row 1)* | overlay exists | overlay hidden with its exit animation; `animation.durationFrames`, when given, is that exit's length | `E_NOT_FOUND` |

**Repeating an overlay command is an idempotent success, not a refusal
(normative, new in v0.4.3).** `overlay.show` on an overlay already on air, and
`overlay.hide` on one already hidden, MUST be accepted. Each:

- returns `status: "ok"` with `data.noop: true`;
- bumps `stateVersion` exactly once, like any other accepted command, so the
  change stream stays a complete record of what was asked;
- forwards **no directive to the render node** — a no-op must not re-trigger an
  animation that is already settled, which is the whole point of the rule.

`overlay.hide`'s precondition column above read "overlay visible" before this
draft, which implied a refusal on an already-hidden overlay; the implementation
has always returned an idempotent success instead, and the column now reads
"overlay exists" to match. Guarded by `a noop overlay command forwards no
directive`, `overlay.show on an on-air overlay is an idempotent noop`, and
`overlay.hide removes the overlay; hide on hidden is a noop`
(`packages/control-plane/src/overlay.test.ts`).

## 16.7 Ticker commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `ticker.setSource` | `{ source: "manual"\|"rss"\|"mixed" }` | ticker element exists | ticker source changed | `E_NOT_FOUND` |
| `ticker.override` | see below | ticker exists | ticker queue updated. With the source `rss`, a line that is not `breaking` makes it `mixed`: a line that is given is seen *(v0.4.46 row 71)* | `E_BAD_PAYLOAD`, `E_NOT_FOUND` |
| `ticker.clearOverride` | `{ only?: "breaking" }` *(v0.4.46 row 71)* | ticker exists | manual override cleared; with `only`, the `breaking` lines alone | `E_NOT_FOUND` |
| `ticker.refreshRss` | `{ feedId?: string }` | ticker exists | ~~RSS cache refreshed. *In this build no feed is fetched: accepted, mutating nothing, answering `{ refreshed: false, reason }` (v0.4.40 row 3)*~~ each feed that is on is asked now, but for one asked in the last five seconds; `{ refreshed, feeds, reason? }`, false when none is on *(v0.4.46 row 71)*. What they say reaches the ticker when they have said it | `E_NOT_FOUND`, `E_BAD_PAYLOAD` |

`ticker.override` payload schema:

```json
{
  "items": {
    "type": "array",
    "maxItems": 30,
    "items": {
      "type": "object",
      "additionalProperties": false,
      "required": ["text"],
      "properties": {
        "text": { "type": "string", "minLength": 1, "maxLength": 120 },
        "language": { "type": "string" },
        "priority": { "type": "integer", "minimum": 0, "maximum": 100000, "default": 0 },
        "ttlSec": { "type": "integer", "minimum": 1 },
        "breaking": { "type": "boolean", "default": false }
      }
    }
  },
  "mode": { "enum": ["replace", "prepend", "append"], "default": "replace" }
}
```

**Limits and expiry** (v0.4.9 row 1). The ticker holds at most 30 items of at
most 120 characters each. An override over either limit, or a `prepend` or
`append` whose resulting queue would pass 30 items, is refused with
`E_BAD_PAYLOAD` naming the limit; nothing is truncated. An item's `ttlSec`
counts from the command's acceptance; the control plane removes an expired
item within a second and sends the render node the resolved queue. The render
node never receives a TTL.

Ticker ordering rules:

1. ~~Breaking override items appear first.~~ (v0.4.17 row 2, struck: nothing in an override item marks it as breaking.) *(v0.4.46 row 71)* While an item is `breaking`, the `breaking` ones go alone, whatever the source.
2. Higher `priority` appears before lower `priority`.
3. For equal priority, insertion order is preserved.
4. `language` is metadata only in v1.

*(Before v0.4.46 row 71:)* Rule 1 named a category the payload cannot express: an override item is `{ text, language?, priority?, ttlSec? }`, and nothing in it says "breaking". Rules 2 and 3 are built and tested; rule 1 never was (the v0.5 outline's §1 item 8). The smallest honest change is to strike it. A sender that wants an item first gives it the highest `priority` (up to 100000), which rule 2 already orders first. Adding a field or redefining a priority would make law of a distinction nothing needs today.

## 16.7a The ticker's news, and how it goes *(v0.4.46 row 71)*

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `ticker.set` | `{ speed?: integer 1–24 \| null, paused?: boolean, way?: "scroll"\|"flip" }`, at least one | ticker exists | how the ticker goes: pixels a frame (null: as the show has it), whether it stands, all in a row or one at a time | `E_BAD_PAYLOAD`, `E_NOT_FOUND` |
| `ticker.skip` | `{ id: string, skipped?: boolean = true }` | a headline of that id is in the news | the headline is left out, or put back | `E_NOT_FOUND` |
| `ticker.feed.set` | `{ url: string, on?: boolean, remove?: true }` | the operator's own command: a rule, a deck key and a package may not run it | the feed is followed, rests, or is taken out; it answers `{ feed }`, its id | `E_AUTH`, `E_BAD_PAYLOAD`, `E_NOT_FOUND`, `E_DISK`, `E_UNSUPPORTED` |

1. **The lines.** `manual`: the operator's own. `rss`: the headlines of the feeds that are on, a story of each in turn, the same words once, without those left out, 20 at the most. `mixed`: the operator's, then the headlines. With none of either the ticker says what the show gives it. The control plane says every line; the render node gets them as they are to go (§5.9.1), in `ticker.override` as `{ items: [{ id?, text, breaking? }], source, atOnce }`, and all of it, with how it goes, as `ticker` in `show.load` and `show.resync`.
2. **What changes waits its turn** (§6.5). `atOnce` is true when the operator took a line out, or gave the first one: then the ticker begins anew. News, and a line whose `ttlSec` is over, never do that.
3. **What is read.** RSS 2.0 and 1.0, Atom and JSON Feed, at an `https://` address, or an `http://` one. Of each story one line of at most 120 characters: its title, or the beginning of what it says. No markup, address, picture character, control character or mark that turns the direction of the text is taken (assumption 13); nothing the feed declares is expanded or fetched. 20 stories of a feed, six feeds, 4 MiB and 15 seconds for an answer.
4. **When.** Every two minutes, or as seldom as the feed says it changes, 15 minutes at the most, and only for what has changed (`ETag`, `Last-Modified`). One that cannot be reached is asked again after 5 seconds, then twice as long each time, and keeps its headlines. Until a feed that is on has been read once, the headlines there were stay.
5. **Where to.** An address is resolved before it is asked, and what is asked is what was resolved. One that leads into this Mac or its network is refused, unless the operator typed an address there; and then that server alone is asked, and no other a feed sends on to.
6. **Kept.** The feeds are kept with the control plane, in a file only its user reads (`NBE_NEWS_FILE`): an address may have a key in it. `show.getState` has `ticker` (the source, the lines, the headlines with those left out, and how it goes) for every role, and `feeds` for one that may set them. The source, the lines, what was left out and how it goes are of the show they were set for: another show starts as it is written.

## 16.8 Soundboard/audio commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `soundboard.play` | `{ assetId: string, gainDb?: number }` | asset preloaded; the show has its file, or one was found for it and is ready *(v0.4.46 row 44)* | playback started | `E_NOT_FOUND`, `E_AUDIO`, `E_ASSET_MISSING`, `E_FORBIDDEN_STATE` |
| `soundboard.stop` | `{ playbackId?: string, assetId?: string }` | playback active or known | playback stopped | `E_NOT_FOUND` |
| `soundboard.stopAll` | `{}` | always | all SFX stopped | none |
| `audio.bus.set` | see below | bus exists; with a `guestId` on `guest` or `guestReturn`, that guest connected *(v0.4.46 row 8)*; with a `browserId`, that page open *(row 45)* | bus params changed | `E_BAD_PAYLOAD`, `E_AUDIO`, `E_NOT_FOUND`, `E_FORBIDDEN_STATE` (the page is not open) |
| `audio.duck` | `{ bus: "music", enabled: boolean, depthDb?: number, attackMs?: number, releaseMs?: number }`; or, whether music goes down by itself under a voice (§8.3, v0.4.46 row 55), `{ bus: "music", trigger: "voice", enabled: boolean, depthDb?: −60…under 0 }` (−14 if left out) | duck-capable bus | duck state changed; under a voice, kept for the next show | `E_BAD_PAYLOAD` |
| `audio.dynamics.set` | `{ processor: "compressor" \| "autoLevel", active: boolean }` (v0.4.32 row 1) | a show loaded | the processor switched: the compressor bypassed (its settings kept, released over its release time) or back in with them; the auto-level off (its gain ramps to unity over one block) or on toward the show's target. A `show.load` starts again from the show's settings | `E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE` (no show loaded) |
| `audio.compressor.set` | `{ preset?: "gentle" \| "medium" \| "strong" \| "voiceSoft" \| "voice" \| "voiceLoud" \| "instruments" \| "off", thresholdDbfs?: −60…0, ratio?: 1…20, kneeDb?: 0…24, attackMs?: 5…500, releaseMs?: 10…5000 }`, at least one key (v0.4.34 row 1) | a show loaded | the master compressor's settings changed over those in force (a preset first replaces every number; numbers over `off` start from `gentle`; `off` ignores numbers); the detector carries on, so the change ramps; a bypass stays; `audioCompressor` reads the new settings, source `operator`. A `show.load` starts again from the show's settings | `E_BAD_PAYLOAD` (nothing to change, an unknown preset, a number outside its bounds: refused, never clamped), `E_FORBIDDEN_STATE` (no show loaded) |
| `audio.analyzer.set` | `{ active: boolean }` (v0.4.35 row 1) | a show loaded | the master spectrum analyzer on or off (off at engine start); it reads the program and never changes it; while on, the tick carries `masterSpectrumDb` | `E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE` (no show loaded) |
| `guest.mute` | `{ guestId: string, muted: boolean, held?: true }` *(`held`: v0.4.46 row 52, below)* | guest exists | guest audio muted/unmuted | `E_NOT_FOUND` |
| `audio.talkback` | `{ on: boolean, guestId?: string }` *(v0.4.46 row 11)* | `on: true` with a `guestId`: the guest exists | `on: true`: the mic talks to that guest, or to every guest when none is named, off the air (§8.6.4); replaces any talk before it. `on: false`: the talk ends, the mic back on air. The talk a connection began ends when that connection closes | `E_NOT_FOUND` |
| `audio.sceneLevel.set` | `{ itemId: string, bus: "sfx", gainDb: number \| null }` *(v0.4.46 row 17)* | a show is loaded and has the item; `gainDb` −60..+12 or null | the library's level in that item (null: back to every scene's level, the `sfx` fader). The item on the View hears it now (a 10 ms ramp); any other item's take carries it, fading over the take's transition. Cleared at every load | `E_FORBIDDEN_STATE`, `E_NOT_FOUND`, `E_BAD_PAYLOAD` |

`audio.bus.set` payload schema:

```json
{
  "bus": { "enum": ["mic", "clip", "music", "sfx", "guest", "master", "guestReturn", "ifb"] },
  "guestId": { "type": "string" },
  "browserId": { "type": "string" },
  "gainDb": { "type": "number", "minimum": -60, "maximum": 12 },
  "muted": { "type": "boolean" }
}
```

If `bus == "guestReturn"`, `guestId` is REQUIRED, and the level is that guest's return: what they hear, after the mix-minus, never the program. If `bus == "guest"` with a `guestId`, the level is that guest's own: their voice in the program and in the other guests' returns; `muted` is refused there (a guest's own mute is `guest.mute`). Either names a connected guest (`E_NOT_FOUND` otherwise), and both start at 0 dB, open, at each `guest.connect`. For any other bus, `guestId` MUST be ignored. *(v0.4.46 row 8; before it, a `guestReturn` level reached the guest's bus into the program.)*

With a `browserId`, `bus` MUST be `clip`, the bus a page plays on, and the level and the mute are that page's own, under the clips' *(v0.4.46 row 45)*. They move over 10 ms. Every page starts at 0 dB, open, when it opens, and keeps its level while it is open, whatever address it is given. The control plane keeps it with the buses' levels, as `browser:<browserId>`.

`held: true`, on `audio.bus.set` or `guest.mute` with `muted: false`, says that a hand holds open what was muted *(v0.4.46 row 52)*. The control plane MUST mute it again when the connection that sent it closes, and MUST keep it as muted in what a restart reads. A mute that is refused leaves it open and still held; when its connection is gone by then, whoever's mute it was, the control plane mutes it in its own state and resyncs the render node (§5.9.4). An opening that is refused is muted again though its fader has moved since. Any later command on the same mute ends the hold, whoever sends it. With `muted: true` it is `E_BAD_PAYLOAD`, and so it is from a rule: a rule has no hand.

## 16.9 Guest commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `guest.connect` | `{ guestId: string, whipUrl: string, displayName?: string }` | guest not connected; `whipUrl` names the guest's own place, `/<guestId>/whip` *(v0.4.46 row 81)*; no call of theirs left at the media server from a withdrawn link *(v0.4.46 row 81: ended first)* | guest source `READY` | `E_NETWORK`, `E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE` |
| `guest.disconnect` | `{ guestId: string }` | guest exists | guest source disconnected; every link of theirs revoked *(v0.4.46 row 79)*, their calls at the media server ended *(row 81)* | `E_NOT_FOUND` |
| `guest.backstage` | `{ guestId: string, backstage: boolean }` *(v0.4.46 row 92)* | guest exists; to send them backstage: the viewers do not see them now; not run by a show's own rule or deck key, since who is heard is the operator's to say | `false`: the viewers and the other guests hear them, seen or not; `true`: nobody does (§8.5.1) | `E_NOT_FOUND`, `E_FORBIDDEN_STATE`, `E_AUTH` |
| `guest.message` | `{ guestId: string, text: string }` *(v0.4.46 row 93; `text` at most 200 characters, `""` for none)* | guest exists; not run by a show's own rule or deck key, since a guest takes it for the operator's word | the guest's own page shows it, as one line of plain text, until another comes or it is taken away; nobody else is shown it, `GET /status` leaves it out, since it asks for no token, and the engine is not told | `E_NOT_FOUND`, `E_AUTH` |
| `guest.setLayout` | `{ guestId: string, layout: "pip"\|"full" }` | guest element exists | guest transform updated. *In this build: refused `E_UNSUPPORTED_FEATURE`, changing nothing: the render node draws a guest where its scene's element puts it. An unknown guest is `E_NOT_FOUND` first (v0.4.44 row 1)* | `E_NOT_FOUND`, `E_UNSUPPORTED_FEATURE` |
| `guest.placeholder` | `{ guestId: string, assetId?: string, name?: string }` | guest exists | what stands for a guest who sends no picture. `name` (at most 80 characters; "" is none): what the viewers read there, from now on; it is the guest's `displayName` too *(v0.4.46 row 90)*. *`assetId`, in this build: refused as `guest.setLayout` is; an undeclared asset is `E_NOT_FOUND` first (v0.4.44 row 1)* | `E_NOT_FOUND`, `E_UNSUPPORTED_FEATURE` |
| `guest.configureReturn` | see below | guest exists | guest return bus updated. *In this build the return is one fixed mix (§8.6): the program without the guest, other guests in, at unity, unmuted. A payload that asks for exactly that is kept, in the control plane, and sends nothing; any other `mode`, `includeOtherGuests: false`, a `gainDb` other than 0 or `muted: true` is refused `E_UNSUPPORTED_FEATURE`, naming each (v0.4.44 row 1); the return's level and mute are `audio.bus.set {bus: "guestReturn", guestId}`, which the refusal names (v0.4.46 row 8)* | `E_NOT_FOUND`, `E_AUDIO`, `E_BAD_PAYLOAD`, `E_UNSUPPORTED_FEATURE` |
| `guest.getTurn` | see below | control plane TURN vending enabled | none; returns credentials | `E_TURN`, `E_AUTH`, `E_NOT_FOUND` |
| `guest.link` | `{ guestId: string, ttlSec?: integer 60–86400 (default 3600), maxUses?: integer 1–20 (default 3), posture?: "direct" \| "relay" (default "relay"; v0.4.46 row 19) }` | none *(v0.4.40 row 7)* | none; returns the link, `{ guestId, path, jti, token, expiresAt, maxUses, posture }`, once (§9.6.1) | `E_BAD_PAYLOAD`, `E_AUTH` |
| `guest.revokeLink` | `{ jti: string }` | the link was issued by this control plane *(v0.4.40 row 7)* | the link admits nothing more; the calls that came in with it end *(v0.4.46 row 81)* | `E_NOT_FOUND`, `E_AUTH` |

`guest.configureReturn` payload schema:

```json
{
  "guestId": { "type": "string" },
  "mode": { "enum": ["programMinusSelf", "producerMix", "mute"] },
  "includeOtherGuests": { "type": "boolean", "default": true },
  "gainDb": { "type": "number", "minimum": -60, "maximum": 12 },
  "muted": { "type": "boolean" }
}
```

Required: `["guestId"]`. Default mode: `"programMinusSelf"`.

`guest.getTurn` payload schema:

```json
{
  "guestId": { "type": "string" },
  "ttlSec": { "type": "integer", "minimum": 30, "maximum": 86400, "default": 600 }
}
```

Response data schema:

```json
{
  "uris": { "type": "array", "items": { "type": "string" } },
  "username": { "type": "string" },
  "credential": { "type": "string" },
  "ttlSec": { "type": "integer" }
}
```

## 16.9a Web page commands *(v0.4.46 row 28)*

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `browser.open` | `{ browserId: string, url: string (http or https, with a host; at most 2048), or "screen:" *(row 50)* }` | the show has a `browser` element with this `browserId` | the page opens the address, in the page that is there or a new one | `E_NOT_FOUND`, `E_BAD_PAYLOAD`, `E_UNSUPPORTED` (the render node has no web page helper) |
| `browser.control` | `{ browserId: string, action: "back" \| "forward" \| "reload" \| "fill" \| "unfill" \| "seeThrough" \| "solid" \| "bigger" \| "smaller" \| "showControls" \| "hideControls" \| "hear" \| "choose" }` | the page is open | the page does it: `fill` puts the page's clip over the whole picture, `unfill` puts it back; `seeThrough` takes the page's background away, `solid` puts it back *(row 88)*; `showControls` shows the operator's window onto the page; `hear` has macOS ask the operator whether viewers may hear it, or, where that was refused, opens the place to change it *(row 45)*; `choose` opens macOS's list of this Mac's windows, apps and screens, for one opened at `screen:` *(row 50)* | `E_NOT_FOUND`, `E_FORBIDDEN_STATE`, `E_AUTH` for `hear` or `choose` by a rule |
| `browser.close` | `{ browserId: string }` | the show has this web page | the page ends and its element draws nothing; closed already, it stays so | `E_NOT_FOUND` |

A reply says the render node took the command, not that the page has loaded: that, the page's title and why it did not open are on the tick (`browsers`, §10.1).

**A page is heard when the operator has let it be** *(normative, v0.4.46 row 45)*. The page's helper hears its own page's processes and MUST hear no others. macOS gives it nothing until the operator has allowed "NBE Web Page" once, on this Mac's screen; nothing in NBE answers for them, and nothing asks but their press (`hear`). So a rule MUST NOT ask, and neither may a key a show brings (`control.bindings`), whatever its label: preflight refuses both, the control plane refuses the rule, and the deck bridge leaves the key out. While the programme reads the page, this Mac does not also play it.

**A page without its background** *(normative, v0.4.46 row 88)*. After `seeThrough` the page has no sheet under it and no colour of its own on its root or its body; what is on the page is drawn as it is, with its own transparency, over what is lower in the scene. It is drawn at one pixel of the picture for one of the page, and after `solid` at the size a page starts at. The operator's press holds for the address too, the one that was opened and the one the page is at: `browser.open` of either, in any show on this Mac, opens it so, and the control plane tells the render node (`seeThrough: true` beside the payload). Any other address opens with its background. The part after `#` is not of the address here. A rule's `seeThrough` is for the page that is open and changes nothing that is kept. For one opened at `screen:` both are refused, `E_FORBIDDEN_STATE`.

**A window, an app or a screen of this Mac is opened at `screen:`** *(normative, v0.4.46 row 50)*. That address is the same for all of them.

1. **The operator's choice in macOS's own list is the only leave there is.** Nothing of this Mac is captured before it, and nothing but what was chosen. Which one it is no command, show or rule can say: `choose` opens the list and names nothing. A rule MUST NOT ask, and neither may a key a show brings, as for `hear`.
2. **A choice is not kept.** A helper that is started again shows nothing until the operator chooses again, and MUST NOT open the list by itself. It is for the show the operator has: a load ends it, of the same show too, on both sides, so that no show gets it by calling an element the same. The page's title on the tick is what was chosen, by its app and its window; empty, nothing is.
3. **Stopped by hand, viewers no longer see it:** its element draws nothing at once. Closed or put away by itself, its last picture stays, and `error` says so.
4. It is shown whole, as large as its shape lets it be, in the middle of its element, with this Mac's pointer in it; what is round it is clear.
5. **No other program of this Mac gets the pictures.** The helper hands its surfaces, a page's too, to the render node's process alone, by the right to each and never by an id anybody may open; the render node takes none from any process but the helper it started.
6. A window or an app is heard as a page is, with nothing more to allow, at its own level. It goes on playing on this Mac, so the render node leaves it out of what this Mac plays of the show (§8.6.4) and out of nothing else. **A whole screen is silent:** its sound would be everything this Mac plays, the show's own with it.

## 16.9b Input commands *(v0.4.46 row 39)*

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `input.set` | `{ input: "mic" \| "camera:<cameraId>", device?: string (a device's id, "auto" or "none"; at most 256), mirror?: boolean (cameras only) }`, one of the two at least | the device is connected to the render node's Mac | the input has this device, or its picture is mirrored; what is not given stays as it was | `E_NOT_FOUND`, `E_BAD_PAYLOAD`, `E_AUTH` for a rule |

1. **A reply says the choice was taken, not that the device has started:** that, and why it did not, is told by `devices` (§5.9.3). Nothing waits for a device to open, neither a take nor a resync.
2. **What is on stays on until the chosen device is there.** The render node MUST open the new one beside the one that runs, and change over only when it has given a picture (5 s at most) or a sound (3 s at most). One that gives none is `failed`, with the reason, and what ran goes on. The picture's own count of frames goes on over the change, so the View never steps back.
3. **A chosen device that is unplugged is waited for.** The input is `unplugged`, has no picture or no sound, and has the device again when it is back. No other takes its place by itself.
4. **`auto` is the device macOS would give when one is needed**, and keeps it while it is connected: headphones that connect during a show do not take the microphone's place. An input nobody set has the device the render node was started with (`NBE_CAMERAS`, `NBE_MICS`), which is `auto` for a camera those do not name.
5. The choice is the Mac's and not the show's: it holds for the next show, and after a restart of either side.
6. The names of devices may be a person's ("Ana's iPhone"). `show.getState` has them (`devices`) for a role that may run `input.set`, and for no other; they are in no log and in no journal.
7. **A rule MUST NOT run it.** A show can come from anyone and brings its rules with it: preflight refuses one whose action is `input.set`, and so does the control plane when it runs. The same holds for the keys a show brings (`control.bindings`), whatever their label: preflight refuses one, and the deck bridge leaves it out.

## 16.9c The show as a camera *(v0.4.46 row 51)*

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `webcam.set` | `{ on: boolean }` | — | the show is a camera in the other programs of the render node's Mac (§9.8), or is none any more | `E_BAD_PAYLOAD`, `E_AUTH` for a rule; refused by a render node that cannot share a picture |

1. **A rule MUST NOT run it, nor a key that a show brings**, as with `input.set` (§16.9b rule 7): who is shown the show is the operator's to say.
2. The reply says that the switch was taken. How the camera stands is told by `devices` (§5.9.3).

## 16.10 Automation commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `automation.enable` | `{ ruleId: string }` | rule exists | rule enabled | `E_NOT_FOUND` |
| `automation.disable` | `{ ruleId: string }` | rule exists | rule disabled | `E_NOT_FOUND` |
| `automation.hold` | `{ hold: boolean }` | always | global hold state set within 1 frame | none |

The rules run in the control plane (§13), so these three send the render node nothing (v0.4.44 row 1).

## 16.10a Routine commands *(v0.4.46 row 72)*

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `routine.set` | `{ routineId?: "1"–"99", name?: string (1–40), steps?: [{ command, payload?, afterMs?: 0–600000 }] (30 at the most), when?: object \| null }` (§13.6) | a show is loaded; the operator's own command: a rule, a deck key and a package may not run it | the routine is as given, what is left out as it was; without a `routineId` a new one, with the lowest number that is free; it answers `{ routineId }`. `edit.undo` takes it back, for one that may make it | `E_AUTH`, `E_BAD_PAYLOAD`, `E_NOT_FOUND`, `E_FORBIDDEN_STATE` (no show, or 40 of them) |
| `routine.remove` | `{ routineId: string }` | as `routine.set` | it is gone, and stops if it runs | `E_AUTH`, `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `routine.run` | `{ routineId: string }` | the show has it, it does not run, and it has a step | its steps go, one after the other | `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `routine.stop` | `{ routineId?: string }` | the show has it | it stops where it is; without a `routineId`, every one. It answers `{ ended }`, whether there was one | `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |
| `routine.watch` | `{ on: boolean, routineId?: string }` | as `routine.set` | on: what the operator does from now is seen. Off: what was seen is a new routine, or comes after the steps of the one that was named, and it answers `{ routineId }`; nothing was, and nothing is made (null) | `E_AUTH`, `E_NOT_FOUND`, `E_FORBIDDEN_STATE` |

They run in the control plane and send the render node nothing; their steps do. `show.getState` has `routines`: `{ list: [{ id, name, steps, when, now: { step, by: "hand"\|"itself", untilMs } \| null, stopped: { step, why } \| null }], watching: { routineId, steps } \| null, held }`, with the steps counted from 0 and `untilMs` the wall clock at which the step that waits goes.

## 16.11 Snapshot and marker commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `snapshot.save` | `{ name: string }` | always | snapshot saved | `E_DISK` |
| `snapshot.recall` | `{ name: string }` | snapshot exists | view state restored | `E_NOT_FOUND` |
| `marker.add` | `{ name: string, timecode?: string }` | show running | marker added; recording chapter written if container supports it | `E_DISK` |
| `captions.set` | *(v0.4.46 row 83)* `{ on?: boolean, at?: "foot"\|"top", hear?: boolean }`, at least one | — | whether the show's captions go out inside the stream's pictures (§10.6), and where they stand in them; from the next picture that leaves. *(row 85)* `hear`: whether what the operator says is written down for them (§10.6.1). It is the operator's and outlives the show | `E_BAD_PAYLOAD` |
| `caption.cue` | *(v0.4.42 row 2)* `{ text: string, durationMs?: integer, words?: [{ word, frame, frames? }] }` — `text` one or two lines split at `\n`, each 1–42 characters once trimmed, no other control character; `durationMs` 500–15000, default 4000; `words` *(v0.4.46 row 83)* when each was said, in master frames and in their order: the cue then begins with its first word | show running, and a take recording or *(v0.4.42 row 3)* a stream active | the cue is kept for the take, starting on the next frame boundary; at the take's finish the take's cues are written as WebVTT to `<take>.vtt` beside the take's file, each timed from the take's first frame and ending at its duration or at the next cue, whichever is first; a take with no cue writes no file. While a stream is active the control plane also keeps the cue for the live sidecar, `GET /nbe/v0.3/captions.vtt` (§10.6, v0.4.42 row 3) | `E_BAD_PAYLOAD` (the text or duration); `E_FORBIDDEN_STATE` (show not running; no take recording and no stream active); `E_DISK` (the sidecar's write, at the take's finish) |

## 16.12 Plugin commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `plugin.reload` | `{ pluginId: string }` | plugin exists | plugin reloaded. *In this build: refused `E_UNSUPPORTED_FEATURE`, since there is no plugin runtime (§14); an undeclared id is `E_NOT_FOUND` first (v0.4.40 row 3)* | `E_ENGINE`, `E_AUTH`, `E_NOT_FOUND`, `E_UNSUPPORTED_FEATURE` |

## 16.13 Clock commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `clock.configure` | see below | clock element exists | clock config updated | `E_NOT_FOUND`, `E_BAD_PAYLOAD` |

`clock.configure` payload schema:

```json
{
  "elementId": { "type": "string" },
  "clock": {
    "type": "object",
    "additionalProperties": false,
    "properties": {
      "mode": { "enum": ["wall", "showElapsed"] },
      "timezone": { "type": "string" },
      "format": { "enum": ["HH:mm", "HH:mm:ss", "hh:mm A", "locale"] },
      "locale": { "type": "string" },
      "blinkColon": { "type": "boolean" }
    }
  }
}
```

Required: `["elementId"]`.

## 16.14 Output commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `record.start` | `{ outputId?: string }` | show running, encoder available, *the record directory admissible (§9.3.2; v0.4.41 row 6)*, *not already recording: refused by name, "already recording", unless the record is shown FAILED, when the start is a fresh one (v0.4.40 row 5)* | recording active *(v0.4.41 row 6: the commanded belief, `commandedRecordState` `recording`; the operator is shown `starting` until the render node reports its take, §10.1)* | `E_NO_HARDWARE_ENCODER`, `E_DISK` *(v0.4.41: its causes are §9.3.2's)*, *`E_FORBIDDEN_STATE`* |
| `record.stop` | `{}` | recording active | recording stopped | `E_FORBIDDEN_STATE` |
| `stream.start` | `{ outputId?: string, url?: string, delaySeconds?: integer 0–60 }` *(v0.4.46 row 14: the audience that far behind; absent or 0 is live)* | show running, encoder available, **a zero-copy chain available**, *the stream not `held` (v0.4.8 row 11; refused by name)*, *not already live: refused by name, "stream already live", while it is starting, live or reconnecting, unless it is shown FAILED, when the start is a fresh one (v0.4.40 row 5)* | stream active *(v0.4.41 row 6: the commanded belief, `commandedStreamState` `live`; the operator is shown `starting` until the render node's transport reads `live`, §10.1)* | `E_NO_HARDWARE_ENCODER`, `E_NETWORK`, **`E_NO_ZEROCOPY`**, **`E_BAD_PAYLOAD`**, *`E_FORBIDDEN_STATE`* |
| `stream.stop` | `{}` | stream active *(v0.4.8 row 11: `live` or `held`; from `idle` it is refused, naming the state)* | stream stopped *(v0.4.46 row 15: a stream running behind leaves the loop at once and closes once its audience has been sent the end)* | `E_FORBIDDEN_STATE` |
| `stream.dump` | `{}` | *(v0.4.46 row 14)* stream `live`, started with a delay | what the delay holds never airs: held pictures dropped, held sound airs as silence at its own times, the next picture a keyframe; the stream stays live and behind | `E_FORBIDDEN_STATE` (no live stream; no delay, so nothing held) |
| `stream.place.set` | `{ place: "youtube" \| "twitch" \| "custom", on?: boolean, key?: string (at most 512; empty takes it away), url?: string (custom only; at most 2048) }`, one of `on`, `key`, `url` at the least *(v0.4.46 row 42)* | to be on, the place has a key (`custom`: an address); while a stream runs to the places, one is left on, and a render node is connected | the place is set, for the next stream and for one that runs (§9.4); what is not given stays as it was, but for the key of an address that is changed: it was that server's, and MUST NOT be sent to another | `E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE`, `E_ENGINE`, `E_DISK`, `E_AUTH` for a rule |

**Where a stream goes is the operator's to say (v0.4.46 row 42).** A show can
come from anyone and brings its rules with it. A rule MUST NOT run
`stream.place.set`, and a rule's `stream.start` MUST NOT carry a `url`:
preflight refuses both, and so does the control plane when they run. The same
holds for the keys a show brings (`control.bindings`), whatever their label:
preflight refuses them, and the Companion bridge leaves them out. Both may start
the stream, to the operator's places. With none on, a `stream.start` without a
`url` goes to the show's own address only when that is this Mac's; to any other
it is refused (`E_FORBIDDEN_STATE`, reason `noPlaceOn`), whoever sent it, and the
refusal names the host; one that cannot be read counts as someone else's. The
render node, which dials, holds to the same: it MUST refuse a show's address that
is not this Mac's (`E_BAD_PAYLOAD`). An address is this Mac's when its host is
`localhost` or a loopback IP address, never by how a name begins. A publish
target is printable ASCII, `rtmp(s)://<host>[:<port>]/<app>/<key>`, with no name
or password before its host; the render node and the control plane read it alike
(`stream_targets.json`). A stream re-issued to a restarted render node goes to
the places that are on, else to where it went.
`show.getState` has `streamPlaces` (`place`, `on`, `ready`, and of `custom` its
`host`) and `streamOwn` (the show's own address: its `host`, and `thisMac`; null
without one) for a role that may run `stream.place.set`, and for no other.

**Refusals after acceptance (v0.4.41 row 6).** The control plane
accepts `record.start` and `stream.start` on its own preconditions and forwards
them; the render node's (the encoder, the chain, the record directory, the
publish target) are checked when it applies the directive. A render-node
refusal arrives as `directiveRefused` (§5.9.3) with the token in this table's
failure column and the render node's words, and the output is shown `failed`
with them (§10.1). The command's own response was already `ok`: it reported
acceptance, not the output's outcome.

**`stream.start`'s two added failure modes (normative, new in v0.4.5).**

**`E_NO_ZEROCOPY`** — the machine has no zero-copy chain. §0.1 assumption 24 as
ratified in v0.4.4 gives the CPU-readback allowance to the *recording* output
and to no other, so a streaming path that reads back is a spec violation rather
than a fallback: a machine without the chain has no lawful streaming path and
the start is refused. The token is **reused, not invented** — it is already the
tap's refusal token (`crates/nbe-decode/src/zerocopy.rs`) and already means
exactly this, so a second code would be two spellings of one condition and the
operator would have to learn both.

**`E_BAD_PAYLOAD`** — neither the manifest's `outputs.stream.url` nor the
command's `url` supplied a publish target. §9.4's endpoint table makes both
optional individually; one of them is required in fact, and the command is where
that is discovered.

**`stream.start` evaluates its preconditions in order (normative, new in
v0.4.6).** The table's precondition cell lists them without ordering them, and
the order is observable: a machine missing two of them answers with one token.
`stream.start` evaluates configuration first, then the zero-copy chain, then the
encoder, and the first unmet precondition is the refusal:

1. the show is running (`E_FORBIDDEN_STATE`);
2. no stream is already live (`E_FORBIDDEN_STATE` — §9.1's one-live-stream
   ceiling; the live session is kept). *v0.4.40 row 5: at the render node,
   a stream whose publisher is not publishing (still dialling, redialling,
   or closed) is not live for this check: its session is closed and the
   start proceeds, so the operator can start a stream shown FAILED again. A
   publishing stream is still refused and kept. The control plane refuses
   first, by name, while the stream is shown starting, live or
   reconnecting (§16.14's row);*
3. a publish target resolves (`E_BAD_PAYLOAD`);
4. the stream output's `tapPath` is not `cpuReadback` (`E_NO_ZEROCOPY`);
5. a zero-copy chain is available (`E_NO_ZEROCOPY`);
6. a hardware encoder is available (`E_NO_HARDWARE_ENCODER`).

The order rests on two grounds, and only these. **A configuration refusal is
machine-independent:** `tapPath: "cpuReadback"` is the same answer on every
machine, so it is decided before any probe. **And this is the only order the CI
runner can observe:** that runner has a zero-copy chain and no H.264 encoder, so
with the encoder probed first every chain and configuration refusal is
unreachable there — the first implementation shipped that way, and CI run
35878301689 failed on exactly that. The order is *not* grounded in the chain
being the spec's refusal and the encoder the build's: §9.2's hardware-only
encode is spec law as much as the chain is.

## 16.14a Chat commands *(v0.4.46 row 48)*

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `chat.set` | `{ place: "youtube" \| "twitch", channel: string (at most 200; the name, or its address; empty leaves the chat), key?: string (YouTube's alone: a Google API key, one word; empty forgets it; without one the key there is stays) }` | always | the chat of that channel is read, in place of the one before in that place; kept for the next time in the control plane's state folder (`chat.json`, `0600`) | `E_BAD_PAYLOAD` (not a channel's name; a key for another place; YouTube's chat without a key), `E_DISK`, `E_AUTH` for a rule |

1. **It is read, and never written to.** The control plane connects only when the operator has given a channel: to Twitch's own chat (`wss://irc-ws.chat.twitch.tv`), without an account, and to YouTube's Data API (`https://youtube.googleapis.com/youtube/v3`) with the operator's key, which reads what is public and can write nothing. The key MUST NOT be in a log, the audit, the state, a reply or an address; a frame says only that there is one (`keyed`). Neither a rule nor a key a show brings may choose one, as a show can come from anyone (§13.4.1).
2. **What people write is theirs.** The chat MUST NOT be written to a file, a log, the audit or the state; the control plane holds the last 200 messages in memory. A message the operator puts on the air, gives to a scene or keeps is from then on a graphic of the show, and is where those are. A client is sent it only when it has asked (`system.telemetry.subscribe` with `chat: true`).
3. **A message is text and nothing else:** one line, at most 500 characters, without control characters and without the marks that turn the direction of what follows.
4. **What a moderator takes away is taken away here.** Messages (`id`, `place`, `author`, `name`, `text`, `role?`, `paid?`: the sum, as the platform writes it) and removals (`key`) share one rising number, `n`. A removal takes every message before it whose `id` or `author` is its `key`, or whose place is (`twitch:*`). A client MUST apply it also to what it has put on the air, given to a scene or kept from that message, MUST do so again whenever the show has it again (a press that was on its way, an undo, a client started again), and MUST tell the operator when it cannot. It MUST NOT put up a message from before the last frame that told everything anew (`fresh`) and is not in it: it may have been taken away unheard. A frame to a client that missed one has the last 500 removals again, and a client that is behind is told as soon as it can be, not at the next message.
5. **After a gap the list begins anew** (`fresh`), without the messages of the place that was away: what was taken away meanwhile is not known, so nothing of it from before may be offered for the air. A gap in one place says nothing for another's messages. YouTube tells again what was said lately and still stands: that is offered again. What is on the air stays there.
6. **A chat that is away changes nothing else.** It is tried again, at most 30 s apart (YouTube's 60 s; 15 minutes when the key has used up its day), and `why` says what is wrong in the operator's words.
7. **A YouTube chat is one stream's.** Given a channel, the control plane looks for its stream among its newest videos, every 10 s at first and every 60 s later, and at once when this show's stream begins (`stream.start`); until there is one the room is `joining`. Given a stream's address it reads that one, also when it is not listed. A key has 10,000 units a day; a request for the chat costs 5 and there is at most one in 8 s. A break shorter than 20 s goes on where it was, and is not a gap.

## 16.15 System commands

| Command | Payload schema | Preconditions | State transitions | Failure modes |
|---|---|---|---|---|
| `system.status` | `{}` | always | none | none |
| `system.telemetry.subscribe` | `{ intervalMs?: integer, levels?: boolean, chat?: boolean }` *(`levels`: v0.4.46 row 26; `chat`: row 48; default false)* | always | telemetry subscription active | `E_BAD_PAYLOAD` |
| `system.telemetry.unsubscribe` | `{}` | subscribed | telemetry subscription removed | none |

---

# 17. State machine

## 17.1 Item states

An item is a Sequence, Item, or playable source item.

States:

| State | Meaning | UI indication |
|---|---|---|
| `READY` | Valid, not armed, not live. | gray |
| `ARMED` | In preview/next, preloaded. | yellow |
| `LIVE` | Live non-timed source on VIEW. | red |
| `PLAYING` | Timed media active on VIEW. | green with red live border |
| `DONE` | Timed item completed. Optional state. | dim green |
| `MISSING` | Required asset/source missing. | flashing red outline |
| `ERROR` | Runtime failure. | red banner |

## 17.2 Scene states

| State | Meaning |
|---|---|
| `IDLE` | Declared, not in use. |
| `ARMED` | Instantiated on the preview bus. |
| `VIEW` | Instantiated on the view bus. |
| `TRANSITIONING` | In an active transition between buses. |

(These were named to avoid collision with the Preview bus; see the v0.3 red-team notes in git history.)

## 17.3 Transition table

| Current | Event/command | Guard | Next | Side effects |
|---|---|---|---|---|
| `READY` | `arm` | asset valid | `ARMED` | preload, set preview |
| `READY` | asset missing detected | missing | `MISSING` | alert UI |
| `READY` | decode error | failure | `ERROR` | alert UI |
| `ARMED` | `unarm` | not live | `READY` | release preview |
| `ARMED` | `take` | live source | `LIVE` | view switch |
| `ARMED` | `take` | timed media | `PLAYING` | view switch, start media clock |
| `ARMED` | asset missing detected | missing | `MISSING` | alert UI, fallback if preview required |
| `ARMED` | decode error | failure | `ERROR` | fallback if armed critical |
| `LIVE` | `take` away | another item goes live | `READY` | remove from view |
| `LIVE` | device loss | camera/guest lost | `ERROR` | fallback if view |
| `PLAYING` | end reached | duration complete | `DONE` | mark complete |
| `PLAYING` | `stop` | operator stop | `READY` | stop media |
| `PLAYING` | `take` away | another item goes live | `READY` | remove from view |
| `PLAYING` | decode error | failure | `ERROR` | fallback if view |
| `DONE` | `reset`/`arm` | asset valid | `READY` or `ARMED` | reset counters |
| `MISSING` | asset restored | preflight pass | `READY` | clear alert |
| `MISSING` | `reset` | operator asserts the asset is back | `READY` | clear alert |
| `MISSING` | unrecoverable | manual reset | `ERROR` | alert |
| `ERROR` | `reset` | recoverable | `READY` | clear fault |
| `ERROR` | unrecoverable | none | remains `ERROR` | require reload |

Event sources (clarified in v0.3.2): `arm`, `unarm`, `take`, `stop`, and `reset` are produced by the Section 16 commands of the same name (`reset` by `item.reset`, Section 16.4). "asset missing detected", "decode error", "end reached", and "device loss" are produced by the render node's `itemEvent` frames (Section 5.9.3) — the control plane never synthesizes them, because it never touches media.

## 17.4 Automation hold interaction

If `automation.hold` is active, all automation triggers and `autoFollow` are suppressed within 1 frame (Section 13.5).

## 17.5 Contradictory items (normative, new in v0.4)

An Item's `kind` selects what it shows. Fields belonging to a different `kind` are not merely ignored — they are a contradiction, and the two halves of the engine may resolve them differently.

`{"kind": "slate", "sceneRef": "SCN_A1"}` validated schema-clean and preflighted `airReady: true` in v0.3, while being self-contradictory: the renderer short-circuited on `kind` and drew the slate, and the audio path read `sceneRef` and resolved the scene's clip. The result on air was a slate with the previous item's audio still going out.

1. An Item MUST NOT carry fields belonging to a `kind` other than its own. Specifically: a `slate` item MUST NOT carry `sceneRef` or `assetId`; a `sceneRef` item MUST NOT carry `assetId`.
2. `nbe-preflight` MUST fail a package containing such an item, naming the item and the contradictory field.
3. Implementations MUST NOT resolve the contradiction by precedence. There is no correct precedence: the manifest is wrong, and guessing which half to honour is how the two halves came to disagree.

This is the general form of a defect the midpoint review found five times in one function: a value inferred from structure where the manifest already stated the answer. Where a field and a `kind` disagree, the package is invalid.

## 17.6 Text diagram

```text
                    asset restored
              +-----------------------------+
              |                             |
              v                             |
          +--------+     arm      +--------+
   +----->| READY  |------------->| ARMED  |
   |      +--------+              +--------+
   |         ^                      |    |
   |         | unarm/reset          |    | take(live source)
   |         +----------------------+    |
   |         |                           v
   |         |                        +------+
   |         |                        | LIVE |
   |         |                        +------+
   |         |                           |
   |         | take away/stop/reset      |
   +-------------------------------------+
   |
   |         take(timed media)
   |      +--------------------------+
   |      |                          v
   |   +---------+  end reached   +------+
   |   | PLAYING |--------------->| DONE |
   |   +---------+                +------+
   |      |                          |
   |      | stop/take away/reset     | reset/arm
   +---------------------------------+
   |
   |      asset missing / decode failure / device loss
   +--------------------------------------------------> MISSING / ERROR
```

---

# 18. Cadence rules

## 18.1 House rate

Default house rate:

```text
30 fps
```

All final show media MUST be normalized to house rate before live load.

## 18.2 Cadence preservation

If asset manifest says:

```json
"cadence": "preserve"
```

the pipeline MUST use frame holds only.

Motion interpolation is forbidden unless:

```json
"cadence": "interpolate"
```

and the pipeline explicitly supports it.

v1 MAY reject `interpolate` assets as unsupported.

## 18.3 Hold patterns

For 30 fps house rate:

| Source fps | Ratio | Hold pattern | Notes |
|---:|---:|---|---|
| 15 | 2.0 | `2` | every source frame held 2 output frames |
| 10 | 3.0 | `3` | every source frame held 3 output frames |
| 12 | 2.5 | `2,3,2,3` | alternating pulldown |
| 24 | 1.25 | duplicate every fourth source frame | 4 source frames → 5 output frames |

Example 15 → 30:

```text
source:  S0 S1 S2 S3
output:  S0 S0 S1 S1 S2 S2 S3 S3
```

Example 12 → 30:

```text
source:  S0 S1 S2 S3
output:  S0 S0 S1 S1 S1 S2 S2 S3 S3 S3
```

Example 24 → 30:

```text
source:  S0 S1 S2 S3 S4
output:  S0 S1 S2 S3 S3 S4
```

## 18.4 25 fps and 29.97 fps

25 fps and 29.97 fps assets are forbidden by default. They are allowed only if the asset contains explicit pulldown metadata.

25→30 uses `repeatNthSourceFrame` with `n = 5` (duplicate every fifth source frame):

```text
source:  S0 S1 S2 S3 S4
output:  S0 S1 S2 S3 S4 S4
```

29.97→30 uses `repeatOnePerNSourceFrames` with `n = 1000` (one held frame per ~1000 source frames, about one per 33 seconds):

```text
source frames 0..999 produce output frames 0..1000
```

The exact frame to repeat MUST be documented in the asset pipeline and verified by preflight.

## 18.5 Unsupported source rates

Any custom cadence MAY use explicit pattern mode:

```json
{
  "pulldown": {
    "mode": "pattern",
    "pattern": [2, 3, 2, 3]
  }
}
```

If an unsupported source frame rate has no valid pulldown metadata, preflight MUST fail.

The `Pulldown` schema definition (one of `pattern`, `repeatNthSourceFrame`, `repeatOnePerNSourceFrames`) is normative in `schemas/manifest.v0.4.json`. The v0.1 `pulldownPattern` field is deprecated; `pulldown` wins if both are present.

## 18.6 Cadence preflight

Preflight MUST verify:

1. output frame rate equals house rate,
2. output duration matches expected duration,
3. duplicate-frame pattern matches declared cadence where feasible,
4. no interpolated intermediate frames are present for `preserve` assets,
5. VFR is absent.

---

# 19. Preflight details

## 19.1 Exit status

`preflight` MUST exit with:

| Code | Meaning |
|---:|---|
| 0 | air-ready |
| 1 | warnings only, not air-ready unless `--allow-warnings` |
| 2 | errors, not air-ready |

CI MUST block load on exit code != 0 unless explicitly overridden.

## 19.2 Report schema

`preflight_report.json` MUST include:

```json
{
  "manifestValid": true,
  "airReady": true,
  "errors": [],
  "warnings": [],
  "missing": [],
  "canOpen": true,
  "resources": {
    "vramDemandMib": 412,
    "audioDemandMib": 22,
    "declaredHouseRate": 30
  },
  "assets": [
    {
      "id": "A1",
      "kind": "video",
      "exists": true,
      "sha256Ok": true,
      "decodeFirstFrameOk": true,
      "decodeLastFrameOk": true,
      "cfr": true,
      "frameRate": 30,
      "width": 1920,
      "height": 1080,
      "durationFrames": 900,
      "cadenceOk": true,
      "loudness": {
        "integratedLufs": -16.1,
        "truePeakDbtp": -1.7
      }
    }
  ],
  "loops": [
    {
      "assetId": "globe_loop",
      "periodFrames": 300,
      "seamless": true,
      "cachePolicySelected": "vram"
    }
  ],
  "scenes": [
    {
      "sceneId": "SCN_A1",
      "referencesOk": true,
      "dagOk": true
    }
  ],
  "plugins": [
    {
      "pluginId": "lowerthird_anim",
      "sandboxOk": true
    }
  ],
  "contactSheet": "contact_sheet.jpg"
}
```

The `loops` entries MUST follow the extended report shape defined in Section 12.10.

*(v0.4.46 row 44)* `missing` lists each file the package names and does not have, `{ id, kind, source }`. Each is an error as before (AC-2), so the exit code is `2` and `airReady` false. `canOpen` is true when those are the only errors and the show can be played without every one: videos, pictures and sounds, and not the show's `fallbackAssetId`, nor a font. The control plane reads only a report that this run wrote: it takes the last one away before, and one it cannot take away counts for nothing. A file in `missing` that the show was not opened without, because it went since or came while the show was opening, is a warning: the show has to be opened again.

### 19.2.1 Resource and reconciliation fields (new in v0.4)

`resources` is REQUIRED and MUST always be populated, whether or not a threshold trips (§12.11.3 #1):

| Field | Meaning |
|---|---|
| `vramDemandMib` | worst-case resident texture demand, per §12.11.1 |
| `audioDemandMib` | RAM-resident audio demand, per §12.11.1 |
| `declaredHouseRate` | the package's `show.video.frameRate`, so a caller that knows the engine's rate can compare (§7.15) |
| `residencyNote` | the assumption `vramDemandMib` rests on, in words, with its expiry: loops planned at RGBA8 until §12.3's ladder lands (§12.3's note, v0.4.8 row 13). Present when the package declares a loop, and null otherwise |

A number an operator can read is the deliverable, not merely a threshold that trips. Preflight validating a package in isolation reports these and warns; the control plane, which knows both the package and the running engine, is the side that refuses (§7.15, §12.11.3).

### 19.2.2 Features this build does not draw (v0.4.40 row 1)

The schema accepts some features this engine does not build yet. Preflight MUST name each one a package uses, so a show never airs something other than what its author declared without being told:

| What the package declares | Report | Why |
|---|---|---|
| an element of kind ~~`group` (§7.6), `sceneRef` (§7.7) or~~ `plugin` (§14), in a scene or an overlay *(the group and the scene in a scene are drawn since v0.4.46 row 60)* | error `unbuiltElement` | it would draw nothing |
| a `sceneRef` element whose scene the package does not have *(row 60)* | error `sceneInScene` | it would draw nothing |
| scenes that are in one another in a circle *(row 60)* | error `sceneCircle`, with the way round | it has no end (§7.7) |
| scenes in one another more than four deep, or more than eight sub-scenes and groups in one scene or overlay *(row 60)* | error `sceneTooDeep`, `sceneTooMuch` | what is past the limit would not be drawn (§7.7) |
| a group with a child that is not beside it, or that is in another group too *(row 60)* | error `groupChild` | it would draw nothing, or in one of the two alone (§7.6) |
| a group in itself *(row 60)* | error `groupCircle` | none of it would be drawn |
| an enabled `chromaKey` (§7.11) whose `color` is `custom`, with no `customColorHex` *(v0.4.46 row 57: the key itself is drawn since)* | error `chromaKeyColor` | nobody can say what to take out |
| an enabled `chromaKey` on a graphic, a ticker or a clock *(row 57)* | warning `chromaKeyNoPicture` | it does nothing: there is no picture to take a background out of |
| a slideshow with something among its pictures that the package does not declare, or that is not an `image` *(row 62)* | error `badSlides` | it would be passed over |
| an enabled `chromaKey` on a slideshow *(row 62)* | warning `chromaKeySlides` | it does nothing: its pictures are shown as they are |
| `effects` on a graphic, a ticker or a clock *(row 66)* | warning `effectsNoPicture` | they do nothing: there is no picture to colour or to blur |
| `effects` on a slideshow *(row 66)* | warning `effectsSlides` | they do nothing: its pictures are shown as they are |
| a `frame` on a graphic, a ticker, a clock or a group *(row 69)* | warning `frameNoPicture` | it does nothing: there is no picture to put in one |
| `effects`, or an enabled `chromaKey`, on a card *(row 69)* | warning `effectsCard`, `chromaKeyCard` | they do nothing: it has no picture |
| a chart whose asset the package does not declare or is no `chart`, a video element that shows one, or a chart's file that cannot be read as one (§7.20), with why *(row 70)* | error `badChart` | there would be nothing in its place |
| an enabled `chromaKey` on a chart *(row 70)* | warning `chromaKeyChart` | it does nothing: it is drawn in its own colours |
| a scene with `base` (§7.8) | error `unbuiltSceneBase` | the scene would air without what it inherits |
| a transition preset of kind `dve` (§7.9; the wipe is drawn since v0.4.43 row 1, the sting since row 2, the move since v0.4.46 row 18) | warning `unbuiltTransition` | a take through it airs as a cut |
| a `move` preset whose `easing` is `cubicBezier` or `spring` *(v0.4.46 row 18)*, or a `slide` or `swipe` preset's *(row 20)* | warning `moveEasing` | it is drawn `easeInOut` |
| any entry in `plugins` (§14) | warning `unbuiltPlugin` | it is never loaded |
| an asset with `pulldown` (§18.4) *(v0.4.40 row 6)* | warning `unbuiltPulldown` | the asset plays on the house rate's ordinary cadence |
| `features.ndi.enabled` true (§9.6.3) *(v0.4.40 row 6)* | error `unbuiltNdi` | no NDI feed would exist |

A row leaves this table in the change that builds its feature, and that change's changelog entry says so. A disabled chroma key (`enabled` false), and NDI with `enabled` false, are not reported.

**The render node checks the same table at load** (v0.4.44 row 4). Its load runs the schema and this table's errors before anything moves, from the one source preflight reads (`nbe-core` `unbuilt`), and refuses a package that does not pass `E_PREFLIGHT_FAILED` with preflight's error lines, word for word. A resync's reload is checked the same way, so a package changed on disk after the control plane's preflight is caught where it would air (§5.9.4 rule 4). The warnings never refuse a load.

### 19.2.3 Sting presets (v0.4.43 row 2)

A `sting` transition preset (§7.9) plays a clip and cuts at a defined point. Preflight MUST check each one:

| What the preset declares | Report | Why |
|---|---|---|
| no `stingAssetId` | warning `stingNoClip` | a take through it must name one, or it is refused |
| no `cutPointFrame` | warning `stingNoCutPoint` | a take through it must name one, or it is refused |
| a `stingAssetId` the package does not declare | error `badSting` | a take through it is refused |
| a `stingAssetId` that is not a plain clip (`video` or `alphaVideo`, no `loop`) | error `badSting` | a take through it is refused |
| a `cutPointFrame` at or past the clip's length in house frames (its probed frame count × house rate ÷ its frame rate, rounded up) | error `badSting` | the engine would cut on the clip's last frame, not where the preset says |

### 19.2.4 A wipe's picture (v0.4.46 row 61)

A `wipe` transition preset whose `matteAssetId` the package does not declare, or whose asset is not an `image`, is an error, `badWipe`: the wipe would go by its shape, which is not what the package says.

## 19.3 Seeded failure tests

The preflight test suite MUST include:

1. Missing asset reference.
2. VFR clip.
3. 25 fps clip in 30 fps show without pattern.
4. Alpha video with no alpha channel.
5. Loop period mismatch.
6. Broken SHA-256.
7. Missing fallback asset.
8. Out-of-range loudness.
9. Invalid input binding (unknown action, payload missing a required key, or incomplete trigger — names the binding `id`). *(Amended in v0.4.1; was "Invalid hotkey action". Narrowed 2026-09-13 from "schema-invalid payload" to match the required-keys check preflight enforces.)*
10. Missing template field.
11. 29.97 fps asset without pulldown metadata.
12. **A contradictory Item** — e.g. `{"kind": "slate", "sceneRef": …}` (Section 17.5). Without this row a checklist implementer lawfully passes a package the renderer and the audio path resolve differently.
13. **A loop period beyond Section 12.4's absolute cap** — the schema permits any `periodFrames`, so the bound is preflight's to enforce, by name and without panicking.
14. VRAM-residency request that exceeds `maxFramesByBudget`.
15. Circular sub-scene reference. *(Built in v0.4.46 row 60: `sceneCircle`.)*
16. Self-triggering automation rule.
17. Plugin failing sandbox validation.
18. Unresolvable `sceneRef`, `pluginId`, or group `children` entry.

## 19.4 Preflight's time bound (v0.4.17 row 3)

How long the control plane waits for preflight's verdict is **implementation-defined**; this document sets no bound. A `show.load` whose preflight gave no verdict in that time is refused `E_PREFLIGHT_FAILED`. The refusal's `error.details` carries the numbers behind the bound, and those keys are informative (§5.4).

Why the smallest statement: the v0.5 outline (§4) asked whether the spec should say anything about preflight's own cost. The defect that raised the question, a fixed bound that killed valid packages, was fixed in code on 2026-09-10: the bound is now derived from the package, and a valid package's preflight takes 2.2–2.4 s against 60 s on the reference machine. A normative number would only bind a measurement to one machine.

---

# 20. MVP scope hard ceiling

The MVP MUST NOT exceed the following live complexity:

| Item | Maximum |
|---|---:|
| live camera sources | 1 |
| preloaded clips per sequence | 3 |
| background loops | 1 |
| alpha logo loops | 1 |
| simultaneous WHIP guests | 1 |
| lower-third templates | headline + name |
| breaking banner | 1 |
| ticker | manual + RSS |
| clock | 1 |
| transitions | cut + crossfade |
| overlays | 2 (ticker + logo bug) |
| outputs | local view, preview, recording, one RTMP/SRT |
| resolution | 1920x1080 |
| frame rate | 30 fps |

Advanced automation, plugins, sub-scenes, and move-class transitions are post-MVP but schema-supported. The MVP MAY support future schema fields, but acceptance is based only on the above.

---

# 21. Hardware tiers

These tiers are normative for 1080p30 house rate unless otherwise stated.

## Floor device — reference minimum

The 2019 dual-GPU Intel/Radeon MacBook Pro (i7, 16 GB) is the named reference floor device.

1. The OBS baseline comparison (AC-11) MUST also run on the floor device.
2. Quality profiles MUST keep the floor device viable via the degradation ladder (Section 10.5).
3. The floor device is a benchmark and CI target, not the recommended show machine.

## Tier 0 — prototype

Purpose: workflow testing only.

| Component | Minimum |
|---|---|
| CPU | 4-core modern CPU |
| RAM | 16 GB |
| GPU | modern iGPU |
| Storage | NVMe or SATA SSD |
| Encode | not guaranteed |
| Use | not trusted live |

## Tier 1 — trusted live 1080p30

Purpose: MVP acceptance target.

| Component | Requirement |
|---|---|
| CPU | Apple M-series Pro or Ryzen 7 / Intel i7 modern |
| GPU | Apple GPU or RTX 3060/4060-class |
| RAM | 32 GB |
| Storage | NVMe |
| Decode | hardware H.264/HEVC/ProRes where applicable |
| Encode | VideoToolbox or NVENC |
| Network | 1 GbE |
| Internet up | 10–20 Mbps minimum |

## Tier 2 — comfortable production

| Component | Requirement |
|---|---|
| CPU | Apple M-series Max or Ryzen 9 / Intel i9 |
| GPU | RTX 4070-class or Apple Max |
| RAM | 64 GB |
| Storage | separate media and recording SSDs |
| Network | 2.5 GbE |

## Tier 3 — 4K/showcase 60 fps

| Component | Requirement |
|---|---|
| CPU | Apple Ultra-class or high-end workstation |
| GPU | RTX 4080/4090-class |
| RAM | 64–128 GB |
| Storage | high-throughput NVMe |
| Network | 10 GbE |

## Cloud node

Purpose: guests, distribution, backup, benchmarking. Not primary local render path.

| Component | Requirement |
|---|---|
| GPU | NVIDIA L4/A10-class |
| vCPU | 8–16 |
| RAM | 16–32 GB |
| Encode | NVENC |
| Network | 1 Gbps |

## iPhone

Role: controller/monitor only.

| Requirement | Minimum |
|---|---|
| Device | iPhone 12 or newer |
| Wi-Fi | 5 GHz |
| Role | WebSocket controller, preview/view monitor (WHEP) |
| Forbidden | live renderer, primary compositor |

---

# 22. Acceptance criteria

Each criterion is independently testable.

## AC-1 — Manifest schema validation

Given a valid show package, `preflight` MUST validate the manifest against the normative NBE manifest schema (`schemas/manifest.v0.4.json`) and return exit code 0.

## AC-2 — Missing asset detection

Given a seeded manifest referencing a nonexistent asset, `preflight` MUST fail with a machine-readable error identifying the asset ID and path. *(v0.4.46 row 44)* The control plane opens such a show when the report says `canOpen` (§19.2), and names the file until it is found.

## AC-3 — VFR detection

Given a seeded VFR clip, `preflight` MUST fail and report `cfr: false`.

## AC-4 — Cadence preservation

Given 15, 10, 12, and 24 fps source assets normalized to 30 fps with `cadence: preserve`, preflight MUST verify the declared hold patterns and fail if motion interpolation is detected.

## AC-5 — 30-minute zero-drop live show

On a Tier-1 reference machine, a 30-minute continuous live show at 1080p30, single operator, with MVP maximum elements active, MUST produce zero dropped VIEW frames.

Measurement:

```text
droppedFramesTotal == 0
```

over the full show.

## AC-6 — Crash-safe recording

If the render process is killed with `SIGKILL` during recording, the resulting fragmented MP4 or MKV file MUST be playable by `ffprobe` and at least one reference player.

## AC-7 — Fallback slate latency

If a live item source fails, the engine MUST cut to the fallback slate no later than one frame after the missed deadline. The deadline is the source's own (§11.5.3): 3 s without a new picture, for one that fills the frame (v0.4.46 row 73).

Measurement:

```text
fallbackVisibleFrame <= failureFrame + 1
```

## AC-8 — Master clock drift

For local deterministic sources:

```text
audio/video sync drift MUST remain within ±1 frame of the master show clock over a 30-minute show on Tier-1 hardware.
```

For remote guest sources:

```text
guest audio/video sync MUST remain within ±1 frame relative to the guest ingest timeline.
```

Guest offset relative to master clock is not a failure condition.

## AC-9 — Deterministic loop wrap

For a VRAM-resident loop, ten consecutive loop wraps MUST occur with:

1. zero dropped frames,
2. no decoder restart event,
3. no visible hitch in frame presentation,
4. frame index computed by modulo.

## AC-10 — Internet loss survivability

If WAN is disconnected during live local playout:

1. local view continues,
2. recording continues,
3. stream enters reconnect/backoff,
4. no VIEW frames are dropped due to stream failure.

## AC-11 — OBS baseline comparison

The same show package MUST be runnable through an OBS baseline adapter.

A published comparison MUST report:

1. dropped frames,
2. CPU utilization,
3. GPU utilization,
4. glass-to-glass latency,
5. take latency,
6. recording crash safety.

NBE MUST be no worse than OBS baseline for dropped frames, CPU utilization, and GPU utilization on Tier-1 hardware.

The comparison MUST also run on the floor device (Section 21), with results published separately.

**AC-11 is the whole benchmark contract** (v0.4.17 row 4).
- No other section defines benchmark metrics, a reference manifest, or a publication rule, and none will be added.
- A prompt or document that cites a "benchmark section" cites AC-11.
- §12 is deterministic loops, and always was.

Why: the six measurements above, against the same package through OBS, are what a benchmark of this product has to show. A second contract would only let the two disagree (the v0.5 outline's §1 item 6).

## AC-12 — Companion command path

A Bitfocus Companion button mapped to `view.take` MUST cause a successful take via the WebSocket command bus with no custom Stream Deck plugin.

## AC-13 — Soundboard latency

A soundboard trigger MUST produce audible output within 20 ms on Tier-1 hardware and MUST NOT cause dropped VIEW frames.

## AC-14 — Loudness compliance

All preflighted audio assets MUST be within:

```text
-16 LUFS ±0.5 LUFS
true peak <= -1.5 dBTP +0.2 dB allowance
```

or preflight MUST fail.

## AC-15 — Ticker RTL/Unicode

The ticker MUST correctly render at least:

1. English LTR,
2. Arabic RTL,
3. Spanish accented text,
4. emoji or symbol if packaged font supports it.

Scrolling MUST remain at target frame rate.

## AC-16 — Single-operator usability

A single operator MUST be able to:

1. load a package,
2. run preflight,
3. arm first sequence,
4. start show,
5. take between items,
6. trigger lower third,
7. trigger breaking banner,
8. play soundboard effect,
9. start/stop recording,
10. start/stop stream,

without using a keyboard-driven debug console.

## AC-17 — Normative take latency

On localhost, an accepted `view.take` command MUST change the local VIEW output within:

```text
2 frames
```

For `mix`, the first mixed frame MUST appear by the next frame after acceptance.

## AC-18 — Mix-minus isolation

With a guest source replaced by a -20 dBFS 1 kHz test tone and no other program sources active, the corresponding `guestReturn` bus MUST measure the tone at or below:

```text
-80 dBFS
```

This verifies that the guest does not receive their own audio.

## AC-19 — Audio transition click-free behavior

During any `view.take`, `item.stop`, `soundboard.stop`, or bus mute/unmute:

1. gain changes MUST have ramps ≥ 5 ms,
2. no hard sample-step cut is allowed,
3. recorded master output MUST contain no click impulse exceeding -60 dBFS in a silent test pass.

## AC-20 — WHEP preview

A WHEP client MUST be able to fetch both:

```text
/nbe/v0.3/whep/program
/nbe/v0.3/whep/preview
```

using bearer auth.

Preview startup on a local network SHOULD occur within:

```text
2 seconds
```

*As built (v0.4.42 row 5):* `/nbe/v0.3/whep/program` is fetched with bearer auth by a real WHEP client in CI (`whep-program.e2e.ts`); `/nbe/v0.3/whep/preview` is refused 503 until a Preview feed exists (B3b). The 2 s on a local network is the operator's measurement (physical batch 1). *As built (v0.4.42 row 6):* `/nbe/v0.3/whep/preview` is fetched the same way in CI from the real engine's Preview publish (`whep-preview.e2e.ts`).

MJPEG endpoints MUST remain disabled unless dev mode is enabled.

## AC-21 — Loop budget math

Given a 1080p opaque NV12 loop with:

```json
{
  "periodFrames": 90,
  "cachePolicy": "vram",
  "vramBudgetMib": 256
}
```

preflight MUST reject VRAM residency or force streaming because 90 frames exceeds the 86-frame NV12 budget.

Given a 1080p BC7 loop with:

```json
{
  "periodFrames": 120,
  "cachePolicy": "vram",
  "vramBudgetMib": 256
}
```

preflight MAY accept VRAM residency if BC7 is supported and total cache budget allows it.

## AC-22 — 25/29.97 explicit pulldown

Given a 25 fps asset with no pulldown metadata, preflight MUST fail.

Given a 29.97 fps asset with no pulldown metadata, preflight MUST fail.

Given valid explicit pulldown metadata, preflight MUST verify the resulting 30 fps CFR output and pass only if the declared pattern is present.

## AC-23 — Move (state-diff transition)

*As built, v0.4.46 row 18: the engine test `move_transition.rs` reads the drawn View frame by frame; `linear`, `easeIn`, `easeOut` and `easeInOut` are drawn, and a preset's `cubicBezier` or `spring` warns (`moveEasing`).*

Given two scenes sharing an element ID at different transforms, a `move` transition MUST:

1. match elements by persistent identity,
2. complete the tween frame-exact within `durationFrames`,
3. drop zero frames during the move,
4. honor the declared easing within one frame of phase error.

## AC-24 — DSK persistence

A ticker on the overlay level MUST survive a complex scene move transition untouched and without recomposition artifacts.

## AC-25 — Automation

1. A rule MUST fire within 1 frame of its trigger condition becoming true.
2. `automation.hold` MUST cancel pending actions within 1 frame.
3. Cycle detection MUST reject self-triggering rules at preflight.
4. Every automation action MUST appear in the audit log.

## AC-26 — Plugin sandbox

A permissionless WASM element plugin MUST provably be unable to touch network or disk, verified via WASI capability enforcement. The runtime MUST also terminate a plugin instance that exceeds its `maxMemoryMib` budget and substitute a transparent frame, without crashing the render node.

## AC-27 — Degradation order

Under simulated GPU overload:

1. preview frame rate degrades first,
2. loop caches evict to streaming,
3. effect quality steps down,
4. multiview tiles drop,
5. VIEW drops zero frames throughout.

## AC-28 — Migration

A v0.2 show package run through `nbe-migrate` MUST produce a valid v0.3 package that passes preflight with identical visual and audio output. A v0.2 manifest presented directly to a v0.3 preflight MUST be rejected.

## AC-29 — Sub-scenes

1. Recursion depth cap (4) MUST be enforced.
2. Circular sub-scene references MUST be rejected at preflight.

*Covered since v0.4.46 row 60 by `scene_graph.rs` (preflight's and the load's one rule), `made_scenes.rs` (what is drawn and heard) and `nested-scenes.test.ts` (what a hand may ask for).*

---

# 23. Non-goals for v1

The following are explicitly out of scope for v1:

1. 24/7 Channel scheduler implementation.
2. AI background replacement.
3. Unreal/Unity virtual set.
4. Screen/app mirroring ingest.
5. CPU x264 live encoding.
6. Custom Stream Deck plugin.
7. Timeline dates or calendar scheduling.
8. Multi-machine synchronized channel playout.
9. HDR output.
10. Full motion-interpolated frame-rate conversion.
11. Multi-operator conflict resolution beyond basic state versioning.
12. Browser-based live renderer.
13. iPhone as render node.
14. Virtual-camera patterns (forbidden by the operator topology, Section 5.8).
15. Managed-TURN-only dependency (self-hosted first, Section 9.6.2).
16. Compute-shader plugins (fragment shaders only, Section 14.2).

The manifest schema MUST NOT preclude future Channel scheduling, but v1 MUST NOT implement it.

**Out of this specification by design, not out of v1** (v0.4.17 row 5): build, release, packaging, notarization and distribution.
- The product is built and released; this document does not say how.
- That is engineering process, governed by the repository's prompts and CI, and it changes with the toolchain, not with the show's contract.
- A prompt that cites a spec section for it (the old "§22 build/release requirements") cites nothing: §22 is acceptance criteria (the v0.5 outline's §1 item 7).

---

# 24. Risks and mitigations

| Risk | Severity | Mitigation |
|---|---:|---|
| Thermal throttling on laptop render node | High | Use desktop/mini workstation for live; enforce Tier-1 GPU budget; monitor thermal state; reduce loop cache; prefer hardware decode/encode; degradation ladder. |
| VideoToolbox decode-session limits | High | Limit simultaneous active decode sources; preload short loops into textures; reuse decode sessions; fail early in preflight if decode budget exceeded. |
| VRAM pressure from loop caches | High | Enforce per-loop and total cache budgets; evict non-live loops; stream long loops; fallback to still frame if texture pressure critical. |
| WebRTC jitter causing guest freeze | Medium | Jitter buffer 200–500 ms; placeholder on loss; automatic fallback if guest is live; separate guest from local playout clock. |
| Single-operator cognitive load | High | Big preview/view UI; color states; armed next item; one-button TAKE; automatic fallback; minimal menus during live. |
| `wgpu` driver/platform differences | Medium | Conformance suite; Metal-first path; Linux Vulkan secondary path; OBS baseline benchmark; feature flags for backend-specific paths. |
| Audio/video drift | Medium | Master clock authority; audio device clock monitoring; drift correction; acceptance test over 30 minutes. |
| RSS feed malicious or malformed | Medium | Sanitize text; disable markup; cache last known items; manual override; feed timeout; rate limiting. |
| Recording corruption on crash | High | Fragmented MP4 or MKV; 1-second fragments; kill-test in CI. |
| Disk I/O stalls during long loops | Medium | NVMe requirement; double-buffer read-ahead; preflight disk read benchmark; separate media disk on Tier-2+. |
| Companion misconfiguration | Medium | Generate Companion bindings from manifest; preflight validates action names and payload schemas. |
| OBS baseline comparison unfair | Low/Medium | Define fixed test package, hardware, metrics, and capture method in test harness. |
| State-diff transition complexity | High | Precompute diffs at arm time; cap sub-scene recursion; enforce DAG; frame-quantized tweens. |
| WASM/WGSL plugin exploits | High | Strict WASI capabilities; `naga` validation; deny-by-default permissions; per-instance memory ceiling; AC-26. |
| Floor device thermal throttling | High | Degradation ladder; preview fps drop first; loop eviction; View never degraded. |
| Automation infinite loops | Medium | Static cycle detection at preflight; runtime self-trigger suppression; global `automation.hold`. |
| Abuse via guest links/RSS/call-ins | Medium | Signed expiring revocable JWT links; rate limiting; producer-gated admission; audit log. |

---

# 25. Resolved open questions

## 25.1 Carried from v0.2 (normative)

| # | Question | Ruling |
|---:|---|---|
| 1 | 25/29.97 fps policy | Allowed only with explicit pulldown metadata. 25→30 duplicates every fifth frame. 29.97→30 adds one hold per ~1000 source frames. |
| 2 | Smelter API compatibility | Benchmark concepts only. No API compatibility requirement. |
| 3 | WHIP auth | Bearer token in headers. TURN credentials vended by control plane. |
| 4 | NDI dependency | Optional, feature-flagged. Core build remains NDI-free. |
| 5 | fMP4 vs MKV default | Fragmented MP4 confirmed as default. |
| 6 | VRAM on unified memory | `vramBudgetMib` is soft and capped by Metal `recommendedMaxWorkingSetSize`. |
| 7 | Channel schema fields | Existing minimal fields are sufficient. No additional reservation. |
| 8 | Ticker languages | Single mixed feed with priority flags. Language is metadata only in v1. |
| 9 | ISO recording | Master-only in v1. `isolation` schema hook reserved. |
| 10 | iPhone preview transport | WHEP is primary. MJPEG is dev-mode fallback only. |

## 25.2 Resolved in v0.3 (normative)

| # | Question | Ruling |
|---:|---|---|
| 1 | WASM element plugin frame format | RGBA8 into an engine-provided texture for v1. NV12 plane output is a later optimization. |
| 2 | Snapshot scope | The entire View state, including overlay visibility. A snapshot restores what the audience sees. |
| 3 | TURN providers | Self-hosted coturn via environment configuration first; managed-provider integrations later. |
| 4 | Caption burn-in (later) | A dedicated Overlay element on the DSK level — not a post-composite shader pass. |
| 5 | Sequence depth limit | **Superseded by v0.4 (§16.4).** The rundown is flat; `sequenceRef` was retired rather than resolved, so there is no depth to limit. |

v0.2.1 errata (adopted):

1. NV12 loop-cache textures are implemented as two-plane YUV (`R8Unorm` + `Rg8Unorm`) with shader-side BT.709 conversion; literal NV12 texture formats are not assumed in `wgpu`.
2. `mixDurationFrames` minimum is 1; a 0-frame mix is a cut, and the schema enforces it.
3. `E_TIMEOUT` is reserved for async network boundaries (TURN vending, WHIP handshake, RSS fetches) and is wired in the control plane and guest ingest modules.

---

# 26. Implementation handoff notes

For coding agents, the implementation order SHOULD be:

1. Manifest schema validator and preflight skeleton.
2. Control-plane WebSocket server and state machine.
3. Render-node command bridge.
4. Basic view/preview compositor with color sources and image/video elements.
5. Video decode integration with hardware decoder.
6. Audio graph with master bus.
7. Ticker and lower-third template renderer.
8. Stream Deck/Companion command mapping.
9. Recording output with fragmented MP4.
10. RTMP/SRT output with hardware encoder.
11. Telemetry and fallback slate.
12. OBS baseline benchmark harness.

Additional sequencing requirements:

- Implement loop cache format accounting before VRAM caching.
- Implement guest return/mix-minus at the same time as WebRTC guest ingest.
- Implement audio ramps before the first live TAKE test.
- Implement WHEP preview after the WebRTC stack exists.
- Implement TURN vending before remote guest testing.
- Add 25/29.97 pulldown tests to preflight CI.
- Implement `nbe-migrate` when the v0.3 schema lands, with the v0.2 fixture as its test input.
- Implement the scene/element model on top of the core compositor; automation after the command bus is stable; plugins last.

Every subsystem MUST be testable without requiring all other subsystems to be complete.

The definition of done for any subsystem is:

```text
schema-valid
state-safe
telemetry-visible
acceptance-tested
mix-minus-safe
click-free
loop-budget-accounted
sandbox-verified
degradation-ordered
```

---

# 27. Unresolved open questions (v0.4 candidates)

The following are unresolved in v0.3 and deferred to v0.4 or later:

1. **Snapshot persistence.** Where are snapshots stored? If the show package is immutable post-preflight, snapshots must be written to a local user-state directory (e.g., `~/.nbe/snapshots/<show-id>/`). The exact serialization format (JSON state dump vs. binary blob) is TBD.
2. **Multiview layout customization.** The Multiview grid (Section 10.6) is defined, but the layout (e.g., 2x2, 3x3, custom aspect ratios) is currently hardcoded or implicit. A manifest or runtime command schema for Multiview grid topology is needed.
3. **WASM plugin threading.** Element plugins are currently single-threaded (main thread or dedicated worker). If a plugin requires heavy computation (e.g., fluid simulation), should the WASM sandbox support `wasm-threads`? This introduces shared-memory security implications.
4. **Caption burn-in timing.** When captions are burned in via a DSK Overlay element (Section 25.2), how is the WebVTT timestamp synchronized with the NBE master clock? NTP drift between the caption source and the master clock needs a defined slew/clamp policy.
5. **Channel scheduler state.** When the post-v1 Channel scheduler is built, how does it interact with `automation.hold`? Does a scheduled show load bypass the hold, or does the hold freeze the entire channel?

---

# Appendix A — v0.3 schema structural reference (for agent context)

*Note: this appendix is informational, not normative. The byte-exact normative schema lives at `schemas/manifest.v0.4.json`. If this appendix and that file ever disagree, the file wins and the appendix has a bug.*

**Top-level additions:**

- `scenes`: array of `Scene` objects (required).
- `overlays`: array of `Overlay` objects.
- `transitions`: array of `TransitionPreset` objects.
- `automation`: array of `AutomationRule` objects.
- `plugins`: array of `Plugin` objects.
- `qualityProfile`: enum `["potato", "consumer", "pro", "reference"]`.

**Key `$defs` additions:**

- `Scene`: `{ id, name?, base?, mergeMode?, elements: [Element], audio? }`
- `Overlay`: `{ id, elements: [Element] }`
- `Element`: `{ id, kind, z, visible?, assetId?, feedAssetId?, cameraId?, guestId?, browserId?, url?, templateId?, fields?, loop?, transform?, opacity?, chromaKey?, effects?, frame?, chart?, audio?, clock?, sceneRef?, pluginId?, children?, slides?, entrance?, atEnd?, enterAnimation?, exitAnimation? }` — `kind` enum: `videoLoop, clip, camera, guest, browser, graphic, ticker, clock, sceneRef, group, slideshow, card, chart, plugin` (`slideshow` new in v0.4.46 row 62, `card` in row 69, `chart` in row 70). Conditional requirements: `videoLoop`/`clip` → `assetId`; `camera` → `cameraId`; `guest` → `guestId`; `browser` → `browserId`; `graphic`/`ticker` → `templateId`; `sceneRef` → `sceneRef`; `plugin` → `pluginId`; `group` → `children`; `slideshow` → `slides`, which no other kind has; `card` → `frame`; `chart` → `assetId`. `atEnd` *(v0.4.46 row 84, §12.8.2)*: `stay`, `hide` or `again`, of a `clip` alone.
- `Slides` *(v0.4.46 row 62)*: `{ assetIds, seconds?, change?, changeSeconds?, loop?, hideWhenDone?, byHand?, fill? }` (§7.17).
- `Effects` *(v0.4.46 row 66)*: `{ brightness?, contrast?, saturation?, warmth?, sharpness?, blur?, corners? }` (§7.18).
- `Frame` *(v0.4.46 row 69)*: `{ color?, width?, corners?, panel?, opacity?, accent?, shadow?, heading?, text?, whole?, font? }` (§7.19).
- `Chart` *(v0.4.46 row 70)*: `{ look?, lines? }` (§7.20).
- `Animation`: `{ durationFrames, delayFrames?, easing, bezier? }` — easing enum: `linear, easeIn, easeOut, easeInOut, cubicBezier, spring`.
- `TransitionPreset`: `{ id, kind?, durationFrames?, easing?, direction?, shape?, softness?, matteAssetId?, color?, stingAssetId?, cutPointFrame?, elementOverrides? }` — kind enum: `cut, mix, wipe, sting, move, dve`; `direction` (a wipe's: `right, left, down, up`) new in v0.4.43 row 1; `stingAssetId` and `cutPointFrame` (a sting's clip and cut point, 0–600 house frames) new in row 2; `shape`, `softness` and `matteAssetId` (a wipe's) new in v0.4.46 row 61.
- `AutomationRule`: `{ id, trigger: { kind, params? }, conditions?, action: { command, payload? }, enabled? }` — trigger kinds: `mediaEnd, mediaStart, timer, timeOfDay, audioLevel, hotkey, rssKeyword, streamHealth, stateChange`.
- `Plugin`: `{ id, kind: effect|element, source, version?, maxMemoryMib?, permissions }` — `maxMemoryMib` integer ≥ 16, default 64; permissions default `[]` (deny by default).
- `Sequence`: `{ id, title?, label?, lengthFrames?, items: [Item] }` (flat; `sequenceRef` retired in v0.4). `lengthFrames` (integer ≥ 1, house frames; v0.4.46 row 21): the show's planned length, which the board's timing lane counts back to; nothing ends at it.
- `Item`: `{ id, kind, sceneRef?, assetId?, sourceId?, durationFrames?, plannedFrames?, autoFollow?, audioPolicy? }` (`plannedFrames`, integer ≥ 1, house frames; v0.4.46 row 21: a live item's planned length for the timing lane, which never ends the item) — kind enum: `sceneRef, clipRef, liveRef, slate`. Note: a `clipRef`-kind item references its clip via `assetId`; a `liveRef`-kind item references its live source via `sourceId`.

**Command API endpoints added in v0.3:**

- `view.take`, `view.cut`, `view.fallback` (with `program.*` deprecated aliases)
- `scene.arm`, `scene.apply`
- `overlay.show`, `overlay.hide`
- `automation.enable`, `automation.disable`, `automation.hold`
- `guest.backstage` *(v0.4.46 row 92)*
- `guest.message` *(v0.4.46 row 93)*
- `routine.set`, `routine.remove`, `routine.run`, `routine.stop`, `routine.watch` *(v0.4.46 row 72)*
- `snapshot.save`, `snapshot.recall`
- `marker.add`
- `plugin.reload`
- `item.arm/unarm/stop/reset`
- `element.toggle/set` (with `layer.*` deprecated aliases)
