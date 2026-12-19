//! One command at a time (SPEC v0.4.44 row 8; split-brain finding C5).
//!
//! A connection's commands already ran in arrival order (`session.tail`), but
//! two connections' commands, and an automation rule's action, interleaved at
//! every await inside a command: `show.load`'s preflight, `show.stop`'s wait
//! for its acknowledgement. A guard read before the await held after it no
//! longer: two `show.load`s each found no package loaded and both loaded, and
//! a command sent while a load's preflight ran found no show.
//!
//! The control plane's commands now take turns, first come first served,
//! across every connection and every rule. A command holds its turn until its
//! change is complete (its send, and `show.stop`'s acknowledgement), and gives
//! it up before its reply waits on the render node (v0.4.44 row 7): no
//! operator waits behind another's acknowledgement.

export class CommandQueue {
  private tail: Promise<void> = Promise.resolve();

  /**
   * Resolves once every earlier holder has released its turn, with this
   * holder's release. Releasing twice is releasing once (a settled promise
   * does not settle again): a release can never open the turn of a holder
   * after this one.
   */
  acquire(): Promise<() => void> {
    let release!: () => void;
    const mine = new Promise<void>((resolve) => (release = resolve));
    const turn = this.tail;
    this.tail = turn.then(() => mine);
    return turn.then(() => release);
  }
}
