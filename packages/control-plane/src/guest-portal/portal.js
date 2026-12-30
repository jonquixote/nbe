// The guest portal's page (SPEC v0.4.46 row 19). Plain browser JavaScript,
// served from this origin only: no framework, no third-party asset.
//
// The link arrives in the URL's fragment (`#g=<guestId>&t=<link>`), which no
// server ever sees; it is kept in this tab's session storage (so a reload
// still works) and stripped from the address bar at once. The page asks the
// control plane whether the link is good (spending nothing), shows the
// guest their own camera and microphone, and on JOIN publishes them (WHIP)
// and plays their return (WHEP): the show without themselves.
//
// A refused link (401) is final: the page says so and stops. It never
// retries a refusal, because every publish attempt the media server admits
// spends one of the link's uses. A network failure is retried, backing off.
"use strict";

(() => {
  const API = "/nbe/v0.3/guest";
  const $ = (id) => document.getElementById(id);
  const status = (text, kind) => {
    const el = $("status");
    el.textContent = text;
    el.className = "status" + (kind ? " " + kind : "");
  };
  const DEAD = "This link has expired, been used up or been withdrawn. Ask the operator for a new one.";
  // To one who was in the show: dropped by it, or the link ran out meanwhile.
  const OVER = "Your call is over. To come back, ask the show for a new link.";

  // The link: from the fragment, else from this tab's storage (a reload).
  const frag = new URLSearchParams(location.hash.slice(1));
  if (frag.get("t")) {
    sessionStorage.setItem("nbe-guest", JSON.stringify({ g: frag.get("g"), t: frag.get("t") }));
    history.replaceState(null, "", location.pathname);
  }
  let link = null;
  try {
    link = JSON.parse(sessionStorage.getItem("nbe-guest") || "null");
  } catch {
    link = null;
  }
  if (!link || !link.g || !link.t || !/^[A-Za-z0-9_-]{1,64}$/.test(link.g)) {
    status("This page needs the link the operator sent you. Open that link.", "bad");
    return;
  }
  const guestId = link.g;
  const auth = { authorization: "Bearer " + link.t };

  let config = null;
  let stream = null;
  let pub = null;
  let ret = null;
  let sessions = [];
  let leaving = false;
  let retryMs = 2000;
  let micOn = true;
  let wasIn = false;
  // The choice of no camera: the guest joins by their voice alone.
  const NONE = "none";

  class Refused extends Error {}

  async function api(path, init) {
    const r = await fetch(API + "/" + guestId + path, init);
    if (r.status === 401) throw new Refused(wasIn ? OVER : DEAD);
    return r;
  }

  function dead(message) {
    leaving = true;
    stop();
    $("ready").hidden = true;
    $("live").hidden = true;
    status(message || (wasIn ? OVER : DEAD), "bad");
  }

  // H.264 (constrained baseline first) then VP8: what the show can decode.
  function preferCodecs(transceiver, kind) {
    const caps = RTCRtpSender.getCapabilities && RTCRtpSender.getCapabilities(kind);
    if (!caps || !transceiver.setCodecPreferences) return;
    const rank = (c) => {
      const m = c.mimeType.toLowerCase();
      if (kind === "audio") return m === "audio/opus" ? 0 : 9;
      if (m === "video/h264") return /profile-level-id=42e0/i.test(c.sdpFmtpLine || "") ? 0 : 1;
      if (m === "video/vp8") return 2;
      if (m === "video/rtx" || m === "video/red" || m === "video/ulpfec") return 3;
      return 9;
    };
    const codecs = caps.codecs.filter((c) => rank(c) < 9).sort((a, b) => rank(a) - rank(b));
    if (codecs.length > 0) transceiver.setCodecPreferences(codecs);
  }

  // Gather every candidate before offering: one POST, no trickle.
  function gathered(pc) {
    if (pc.iceGatheringState === "complete") return Promise.resolve();
    return new Promise((resolve) => {
      const done = () => {
        if (pc.iceGatheringState === "complete") {
          pc.removeEventListener("icegatheringstatechange", done);
          resolve();
        }
      };
      pc.addEventListener("icegatheringstatechange", done);
      setTimeout(resolve, 3000);
    });
  }

  async function negotiate(pc, route) {
    await pc.setLocalDescription(await pc.createOffer());
    await gathered(pc);
    const r = await api("/" + route, {
      method: "POST",
      headers: { "content-type": "application/sdp", ...auth },
      body: pc.localDescription.sdp,
    });
    if (r.status !== 201) {
      const e = new Error((await r.text()) || "the show did not answer");
      e.status = r.status;
      throw e;
    }
    const where = r.headers.get("location");
    if (where) sessions.push(where);
    await pc.setRemoteDescription({ type: "answer", sdp: await r.text() });
    return pc;
  }

  function peer() {
    return new RTCPeerConnection({ iceServers: config.iceServers, bundlePolicy: "max-bundle" });
  }

  async function publish() {
    const pc = peer();
    for (const track of stream.getTracks()) {
      const t = pc.addTransceiver(track, { direction: "sendonly", streams: [stream] });
      preferCodecs(t, track.kind);
    }
    pc.addEventListener("connectionstatechange", () => {
      if (pc !== pub || leaving) return;
      if (pc.connectionState === "connected") {
        retryMs = 2000;
        wasIn = true;
        status("You are connected. The operator puts you on air.", "good");
      } else if (pc.connectionState === "failed") {
        reconnect();
      } else if (pc.connectionState === "disconnected") {
        // Often a moment's loss that heals by itself; a reconnect spends one
        // of the link's uses, so wait before spending it.
        setTimeout(() => pc === pub && !leaving && pc.connectionState !== "connected" && reconnect(), 5000);
      }
    });
    pub = pc;
    return negotiate(pc, "whip");
  }

  async function listen() {
    const pc = peer();
    const t = pc.addTransceiver("audio", { direction: "recvonly" });
    preferCodecs(t, "audio");
    pc.addEventListener("track", (e) => {
      $("ret").srcObject = e.streams[0] || new MediaStream([e.track]);
    });
    ret = pc;
    try {
      await negotiate(pc, "return");
    } catch (e) {
      // The return refused is not the guest refused: they stay on.
      if (e instanceof Refused) {
        $("live").querySelector(".hint").textContent = "You are connected, but the show's sound cannot reach you. Tell the operator.";
        return;
      }
      // The show is not sending the return yet: ask again shortly.
      if (!leaving && pc === ret) setTimeout(() => pc === ret && !leaving && listen().catch(onError), 3000);
    }
  }

  function close(pc) {
    if (pc) pc.close();
  }

  function stop() {
    close(pub);
    close(ret);
    pub = null;
    ret = null;
    for (const where of sessions) fetch(where, { method: "DELETE", headers: auth, keepalive: true }).catch(() => {});
    sessions = [];
  }

  function onError(e) {
    if (e instanceof Refused) return dead();
    if (leaving) return;
    reconnect();
  }

  let reconnecting = false;
  function reconnect() {
    if (reconnecting || leaving) return;
    reconnecting = true;
    stop();
    status("Connection lost. Reconnecting…", "bad");
    const wait = retryMs;
    retryMs = Math.min(retryMs * 2, 15000);
    setTimeout(async () => {
      reconnecting = false;
      try {
        await publish();
        await listen();
      } catch (e) {
        onError(e);
      }
    }, wait);
  }

  async function devices() {
    const all = await navigator.mediaDevices.enumerateDevices();
    for (const [kind, id] of [["videoinput", "camera"], ["audioinput", "microphone"]]) {
      const sel = $(id);
      const current = stream && stream.getTracks().find((t) => (t.kind === "video") === (kind === "videoinput"));
      const chosen = current && current.getSettings().deviceId;
      sel.replaceChildren();
      for (const d of all.filter((x) => x.kind === kind)) {
        const o = document.createElement("option");
        o.value = d.deviceId;
        o.textContent = d.label || (kind === "videoinput" ? "Camera" : "Microphone");
        if (d.deviceId === chosen) o.selected = true;
        sel.append(o);
      }
    }
    const none = document.createElement("option");
    none.value = NONE;
    none.textContent = "No camera, only my voice";
    none.selected = stream !== null && stream.getVideoTracks().length === 0;
    $("camera").append(none);
  }

  async function open(cameraId, micId) {
    if (stream) for (const t of stream.getTracks()) t.stop();
    stream = await navigator.mediaDevices.getUserMedia({
      video: cameraId !== NONE && {
        width: { ideal: 1280 },
        height: { ideal: 720 },
        frameRate: { ideal: 30 },
        ...(cameraId ? { deviceId: { exact: cameraId } } : { facingMode: "user" }),
      },
      audio: {
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
        ...(micId ? { deviceId: { exact: micId } } : {}),
      },
    });
    $("self").srcObject = stream;
    const seen = stream.getVideoTracks().length > 0;
    $("self").hidden = !seen;
    $("unseen").hidden = seen;
    meter();
  }

  let meterCtx = null;
  function meter() {
    if (meterCtx) meterCtx.close();
    meterCtx = new AudioContext();
    // A browser may start an AudioContext suspended until the guest touches
    // the page; the meter must not read as a dead microphone meanwhile.
    if (meterCtx.state === "suspended") {
      meterCtx.resume().catch(() => {});
      const ctxToWake = meterCtx;
      const wake = () => ctxToWake.resume().catch(() => {});
      document.addEventListener("pointerdown", wake, { once: true });
      document.addEventListener("keydown", wake, { once: true });
    }
    const an = meterCtx.createAnalyser();
    an.fftSize = 512;
    meterCtx.createMediaStreamSource(stream).connect(an);
    const buf = new Float32Array(an.fftSize);
    const ctx = meterCtx;
    const draw = () => {
      if (ctx !== meterCtx) return;
      an.getFloatTimeDomainData(buf);
      let peak = 0;
      for (const v of buf) peak = Math.max(peak, Math.abs(v));
      const db = 20 * Math.log10(Math.max(peak, 1e-5));
      $("level").style.width = Math.max(0, Math.min(100, ((db + 60) / 60) * 100)) + "%";
      requestAnimationFrame(draw);
    };
    draw();
  }

  async function start() {
    if (!window.isSecureContext || !navigator.mediaDevices) {
      status("This page must be opened over https (or on the show's own computer) to use your camera.", "bad");
      return;
    }
    try {
      const r = await api("/config", { headers: auth });
      if (r.status === 403) {
        status("The show's guest page is not set up for guests outside its computer yet. Tell the operator.", "bad");
        return;
      }
      if (!r.ok) throw new Error("the show did not answer");
      config = await r.json();
    } catch (e) {
      if (e instanceof Refused) return dead();
      status("The show cannot be reached. Check your connection and reload this page.", "bad");
      return;
    }
    let ready = "Check your picture and your sound, then press JOIN.";
    try {
      await open().catch(async () => {
        // No camera, or not for this page: a voice is a guest too.
        await open(NONE);
        ready = "No camera could be opened, so you join by your voice. For your picture, allow the camera for this page and reload. Or press JOIN.";
      });
      await devices();
    } catch {
      status("Your microphone could not be opened. Allow it for this page, then reload.", "bad");
      return;
    }
    $("camera").addEventListener("change", () => open($("camera").value, $("microphone").value).catch(() => {}));
    $("microphone").addEventListener("change", () => open($("camera").value, $("microphone").value).catch(() => {}));
    $("ready").hidden = false;
    status(ready);
  }

  $("join").addEventListener("click", async () => {
    $("join").disabled = true;
    status("Joining…");
    try {
      await publish();
      $("ready").hidden = true;
      $("live").hidden = false;
      await listen();
    } catch (e) {
      if (e instanceof Refused) return dead();
      $("join").disabled = false;
      status("Could not join: " + (e.message || "the show did not answer") + ". Press JOIN to try again.", "bad");
    }
  });

  $("mute").addEventListener("click", () => {
    micOn = !micOn;
    for (const t of stream.getAudioTracks()) t.enabled = micOn;
    $("mute").textContent = micOn ? "MUTE MY MIC" : "UNMUTE MY MIC";
  });

  $("leave").addEventListener("click", () => {
    leaving = true;
    stop();
    if (stream) for (const t of stream.getTracks()) t.stop();
    sessionStorage.removeItem("nbe-guest");
    $("live").hidden = true;
    status("You have left the show. Thank you.", "good");
  });

  window.addEventListener("pagehide", () => {
    if (!leaving) stop();
  });

  start();
})();
