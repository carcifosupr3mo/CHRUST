// Un passaggio della ripetizione: ritrova l'elemento, controlla che si possa usare e dice dove
// premere. I gesti veri li fa il motore; qui si scrive solo dove il motore non puo' (menu a
// tendina, testo vuoto).
const out = r => JSON.stringify({ seq: SEQ, host: location.hostname, url: location.href, ...r });
// la protezione del clic precedente non deve fermare questo passaggio
if (window.__chrustGuardOff) { window.__chrustGuardOff(); window.__chrustGuardOff = null }
// controllo e azione nello stesso istante: la scheda puo' essere passata a un altro sito
if (!HOSTS.includes(location.hostname.toLowerCase())) return out({ why: 'altrove' });
if (document.readyState === 'loading') return out({ why: 'carica' });
if (captcha()) return out({ why: 'captcha' });
const r = find(STEP.target);
if (!r.e) return out(r);
const e = r.e;
if (secret(e)) return out({ why: 'segreto' });
if (paying()) return out({ why: 'pagamento' });
const voce = STEP.kind === 'scegli' ? [...e.options].find(o => o.value === STEP.value || norm(o.text) === STEP.value) : null;
const facts = {
  name: textOf(e) || labelOf(e) || e.name || e.id || e.tagName.toLowerCase(),
  send: STEP.kind === 'invio' || (STEP.kind === 'clic' && sends(e)) || (STEP.kind === 'scegli' && picksSend(e, voce)) || (STEP.kind === 'spunta' && sendWord.test(labelOf(e))),
  kill: (STEP.kind === 'clic' && kills(e)) || (STEP.kind === 'scegli' && picksKill(e, voce)) || (STEP.kind === 'spunta' && killWord.test(labelOf(e))),
};
if (CHECK && STEP.kind === 'spunta') return out({ ok: String(e.checked) === STEP.value, ...facts });
if (CHECK) {
  const now = e.isContentEditable ? e.innerText : e.value;
  const plain = s => String(s).replace(/[^\p{L}\p{N}]+/gu, '').toLowerCase();
  return out({ ok: plain(now) === plain(STEP.value) || String(now).trim() === STEP.value.trim(), ...facts });
}
// il giro di sola lettura: serve a sapere se chiedere conferma prima di toccare qualcosa
if (LOOK) return out({ ok: true, ...facts });
// ora invia o cancella e nessuno l'ha confermato: si torna a chiedere, senza toccare nulla
if ((facts.send || facts.kill) && !SURE) return out({ ok: true, ...facts });
if (STEP.kind === 'scegli') {
  const o = [...e.options].filter(o => o.value === STEP.value || norm(o.text) === STEP.value);
  if (o.length < 1) return out({ why: 'opzione' });
  e.value = o[0].value;
  e.dispatchEvent(new Event('input', { bubbles: true }));
  e.dispatchEvent(new Event('change', { bubbles: true }));
  return out({ ok: true, done: true, ...facts });
}
if (STEP.kind === 'spunta' && String(e.checked) === STEP.value) return out({ ok: true, done: true, ...facts });
const seen = vis(e) ? e : [...e.labels].find(vis);
seen.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
if (STEP.kind === 'scrivi' || STEP.kind === 'invio') {
  if (!editable(e)) return out({ why: 'cambiato', now: e.type || e.tagName });
  e.focus();
  if (document.activeElement !== e && !e.contains(document.activeElement)) return out({ why: 'fuoco' });
  if (STEP.kind === 'scrivi') {
    if (e.isContentEditable) getSelection().selectAllChildren(e); else if (e.select) e.select();
    // si scrive qui, nel campo appena controllato: niente tasti che un cambio di fuoco dirotti
    if (document.activeElement === e || e.contains(document.activeElement)) document.execCommand(STEP.value ? 'insertText' : 'delete', false, STEP.value);
    if (!e.isContentEditable && e.value !== STEP.value) {
      const p = e.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement;
      Object.getOwnPropertyDescriptor(p.prototype, 'value').set.call(e, STEP.value);
      e.dispatchEvent(new Event('input', { bubbles: true }));
      e.dispatchEvent(new Event('change', { bubbles: true }));
    }
    return out({ ok: true, done: true, ...facts });
  }
  return out({ ok: true, ...facts });
}
const b = seen.getBoundingClientRect();
const x = b.left + b.width / 2, y = b.top + b.height / 2;
const top_ = document.elementFromPoint(x, y);
const mine = top_ && (e === top_ || e.contains(top_) || (e.labels && [...e.labels].some(l => l.contains(top_))));
if (!mine) return out({ why: 'coperto' });
if (framed(top_, [e, seen], x, y)) return out({ why: 'riquadro' });
// il clic che sta per arrivare vale solo su questo elemento: se la pagina ne mette un altro sotto
// il puntatore, non passa
const inside = t => t instanceof Node && (e === t || e.contains(t) || (e.labels && [...e.labels].some(l => l.contains(t))));
const guard = ev => { if (ev.isTrusted && !inside(ev.composedPath()[0])) { ev.preventDefault(); ev.stopImmediatePropagation() } };
const kinds = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'];
const off = () => kinds.forEach(n => removeEventListener(n, guard, true));
window.__chrustGuardOff = off;
kinds.forEach(n => addEventListener(n, guard, true));
setTimeout(off, 700);
return out({ ok: true, x, y, ...facts });
