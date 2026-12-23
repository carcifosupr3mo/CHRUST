// Comandi del centro multimediale per una pagina: elenco di cio' che suona, pausa, volume e
// mini-player. Il volume scelto si moltiplica per quello del sito, che resta padrone del suo.
if (!window.__chrustMedia) {
  const base = new WeakMap(), want = new WeakMap(), ours = new WeakSet();
  let level = 1, duck = 1;
  const all = () => {
    const out = [];
    const walk = d => {
      const find = css => Document.prototype.querySelectorAll.call(d, css);
      find('video,audio').forEach(e => out.push(e));
      find('iframe').forEach(i => { try { if (i.contentDocument) walk(i.contentDocument) } catch { /* altro sito */ } });
    };
    walk(document);
    return out;
  };
  const apply = e => {
    if (!base.has(e)) base.set(e, e.volume);
    const v = Math.max(0, Math.min(1, base.get(e) * level * duck));
    if (Math.abs(e.volume - v) > 0.004) { want.set(e, v); e.volume = v }
  };
  // elementi nuovi mentre il volume e' abbassato
  document.addEventListener('play', e => { if (level * duck !== 1) apply(e.target) }, true);
  document.addEventListener('volumechange', e => {
    const el = e.target;
    if (want.has(el) && Math.abs(el.volume - want.get(el)) < 0.004) return;
    // l'ha cambiato il sito, o l'utente nella pagina
    const f = level * duck;
    base.set(el, f > 0 ? Math.min(1, el.volume / f) : el.volume);
    want.delete(el);
  }, true);
  const main = () => {
    const m = all().filter(e => e.readyState > 0 || !e.paused);
    const size = e => (e.videoWidth || 0) * (e.videoHeight || 0);
    return m.filter(e => !e.paused && !e.ended).sort((a, b) => size(b) - size(a))[0]
      || m.filter(e => ours.has(e))[0] || m.sort((a, b) => size(b) - size(a))[0];
  };
  const pipDoc = () => { const e = main(); return (e && e.ownerDocument) || document };
  window.__chrustMedia = {
    state() {
      const m = all(), e = main(), md = navigator.mediaSession && navigator.mediaSession.metadata;
      return {
        n: m.length, playing: m.some(x => !x.paused && !x.ended),
        title: String((md && md.title) || document.title || '').slice(0, 200),
        artist: String((md && md.artist) || '').slice(0, 120),
        t: e ? e.currentTime : 0, d: e && isFinite(e.duration) ? e.duration : 0,
        vol: level, duck, real: e ? e.volume : 0,
        pip: !!pipDoc().pictureInPictureElement,
        canPip: !!(e && e.tagName === 'VIDEO' && e.videoWidth && e.ownerDocument.pictureInPictureEnabled && !e.disablePictureInPicture),
      };
    },
    play(on) {
      if (on) { const p = all().filter(e => ours.has(e)); (p.length ? p : [main()]).forEach(e => { if (e) { ours.delete(e); e.play().catch(() => {}) } }) }
      else all().forEach(e => { if (!e.paused) { ours.add(e); e.pause() } });
    },
    vol(v) { level = v; all().forEach(apply) },
    duck(v) { duck = v; all().forEach(apply) },
    async pip(on) {
      const e = main(), d = pipDoc();
      if (!on) { if (d.pictureInPictureElement) await d.exitPictureInPicture(); return 'chiuso' }
      if (!e || e.tagName !== 'VIDEO') return 'nessun video in questa pagina';
      // la scelta del sito si rispetta
      if (e.disablePictureInPicture || !e.ownerDocument.pictureInPictureEnabled) return 'il sito non lo permette';
      try { await e.requestPictureInPicture(); return 'aperto' } catch (x) { return 'non disponibile: ' + (x && x.name) }
    },
  };
}
