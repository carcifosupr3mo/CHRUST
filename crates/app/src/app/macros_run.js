// Un passaggio della ripetizione: ritrova l'elemento, controlla che si possa usare e dice dove
// premere. I gesti veri li fa il motore; qui si scrive solo dove il motore non puo' (menu a
// tendina, testo vuoto).
const out = r => JSON.stringify({ seq: SEQ, ...r });
if (document.readyState === 'loading') return out({ why: 'carica' });
if (captcha()) return out({ why: 'captcha' });
const r = find(STEP.target);
if (!r.e) return out(r);
const e = r.e;
if (secret(e)) return out({ why: 'segreto' });
if (paying()) return out({ why: 'pagamento' });
const facts = { name: textOf(e) || labelOf(e) || e.name || e.id || e.tagName.toLowerCase(), send: STEP.kind === 'invio' || (STEP.kind === 'clic' && sends(e)), kill: STEP.kind === 'clic' && kills(e) };
if (CHECK && STEP.kind === 'spunta') return out({ ok: String(e.checked) === STEP.value, ...facts });
if (CHECK) {
  const now = e.isContentEditable ? e.innerText : e.value;
  const plain = s => String(s).replace(/[^\p{L}\p{N}]+/gu, '').toLowerCase();
  return out({ ok: plain(now) === plain(STEP.value) || String(now).trim() === STEP.value.trim(), ...facts });
}
// il giro di sola lettura: serve a sapere se chiedere conferma prima di toccare qualcosa
if (LOOK) return out({ ok: true, ...facts });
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
    if (!STEP.value) document.execCommand('delete');
  }
  return out({ ok: true, ...facts });
}
const b = seen.getBoundingClientRect();
const x = b.left + b.width / 2, y = b.top + b.height / 2;
const top_ = document.elementFromPoint(x, y);
const mine = top_ && (e === top_ || e.contains(top_) || (e.labels && [...e.labels].some(l => l.contains(top_))));
if (!mine) return out({ why: 'coperto' });
return out({ ok: true, x, y, ...facts });
