/// The script in every page: it puts the page's biggest clip over the whole
/// frame when asked, and hides the scroll bars, which belong to the hand on
/// the page and not to its viewers.
///
/// It runs in every frame of the page, in a world of its own the page's
/// scripts cannot see. A clip in a frame of another site (an embedded player)
/// is reached by a message handed down from frame to frame: each fills with
/// its own biggest clip or frame. The top layer (`popover`) is used because
/// nothing in the page can sit over it, and no box around the clip can cut or
/// move it.
enum Fill {
    static let script = """
    (() => {
      if (window.__nbe) return;
      const bars = document.createElement('style');
      bars.textContent = '*{scrollbar-width:none!important}*::-webkit-scrollbar{display:none!important}';
      const hide = () => { if (!bars.isConnected) document.documentElement?.append(bars); };
      hide();
      document.addEventListener('DOMContentLoaded', hide);
      const KEY = 'nbe-fill-7c1f';
      let held = null;
      const area = (e) => {
        const r = e.getBoundingClientRect();
        const s = getComputedStyle(e);
        if (s.display === 'none' || s.visibility === 'hidden') return 0;
        return Math.max(0, r.width) * Math.max(0, r.height);
      };
      const all = (root, out) => {
        for (const e of root.querySelectorAll('*')) {
          if (e.tagName === 'VIDEO' || e.tagName === 'IFRAME') out.push(e);
          if (e.shadowRoot) all(e.shadowRoot, out);
        }
        return out;
      };
      const pick = () => {
        let best = null, size = 0;
        for (const e of all(document, [])) {
          // A playing clip beats a frame or a still one of its size.
          const a = area(e) * (e.tagName === 'VIDEO' && !e.paused ? 4 : 1);
          if (a > size) { best = e; size = a; }
        }
        return size >= 10000 ? best : null;
      };
      const clear = () => {
        if (!held) return;
        const h = held; held = null;
        try { h.e.hidePopover(); } catch {}
        if (h.popover === null) h.e.removeAttribute('popover'); else h.e.setAttribute('popover', h.popover);
        if (h.style === null) h.e.removeAttribute('style'); else h.e.setAttribute('style', h.style);
        if (h.e.tagName === 'IFRAME') h.e.contentWindow?.postMessage({ [KEY]: 'clear' }, '*');
      };
      const fill = () => {
        clear();
        const e = pick();
        if (!e || typeof e.showPopover !== 'function') return false;
        held = { e, style: e.getAttribute('style'), popover: e.getAttribute('popover') };
        e.setAttribute('popover', 'manual');
        for (const [k, v] of Object.entries({
          position: 'fixed', inset: '0', width: '100vw', height: '100vh', 'max-width': 'none', 'max-height': 'none',
          'min-width': '0', 'min-height': '0', margin: '0', padding: '0', border: '0', transform: 'none',
          'object-fit': 'contain', background: '#000', opacity: '1', visibility: 'visible', display: 'block',
        })) e.style.setProperty(k, v, 'important');
        e.showPopover();
        if (e.tagName === 'IFRAME') e.contentWindow?.postMessage({ [KEY]: 'fill' }, '*');
        return true;
      };
      window.addEventListener('message', (m) => {
        const what = m.data && m.data[KEY];
        if (!what || m.source !== window.parent || window.parent === window) return;
        m.stopImmediatePropagation();
        if (what === 'fill') fill(); else clear();
      }, true);
      window.__nbe = { fill, clear };
    })();
    """
}

/// The page's own background, taken away or put back (v0.4.46 row 88): what
/// is on the page stays. The sheet WebKit lays under a page is the host's to
/// take away (`PageHost.dress`).
enum SeeThrough {
    static func script(_ on: Bool) -> String {
        """
        (() => {
          window.__nbeClear?.remove();
          window.__nbeClear = null;
          if (!\(on)) return;
          const none = document.createElement('style');
          none.textContent = 'html,body{background:transparent!important}';
          window.__nbeClear = none;
          const put = () => { if (window.__nbeClear === none && !none.isConnected) document.documentElement?.append(none); };
          put();
          document.addEventListener('DOMContentLoaded', put);
        })();
        """
    }
}
