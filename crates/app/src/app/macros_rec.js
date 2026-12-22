// Registrazione: solo gesti veri dell'utente (isTrusted). Password, codici, pagamenti e CAPTCHA
// non si registrano: al loro posto resta un passaggio "tocca a te".
if (window.__chrustRec !== KEY && window === top) {
  window.__chrustRec = KEY;
  const say = step => window.__chrustStep(JSON.stringify({ key: KEY, step }));
  let typing = null, enter = 0, asked = false;
  const human = why => { if (!asked) { asked = true; say({ kind: 'tu', value: why }) } };
  const guarded = e => {
    if (secret(e)) { human('password o codice'); return true }
    if (captcha()) { human('controllo anti-robot'); return true }
    if (paying()) { human('pagamento'); return true }
    asked = false;
    return false;
  };
  const flush = () => {
    const e = typing; typing = null;
    if (!e || !e.isConnected || guarded(e)) return;
    const value = e.isContentEditable ? e.innerText : e.value;
    say({ kind: 'scrivi', target: describe(e), value: String(value).slice(0, 2000) });
  };
  const on = (n, f) => addEventListener(n, e => { if (window.__chrustRec === KEY && e.isTrusted) f(e) }, true);
  on('input', ev => {
    const e = ev.composedPath()[0];
    if (!(e instanceof HTMLElement) || !editable(e)) return;
    const box = e.isContentEditable ? (e.closest('[contenteditable]') || e) : e;
    if (typing && typing !== box) flush();
    if (secret(box)) { guarded(box); return }
    typing = box;
  });
  on('change', ev => {
    const e = ev.target;
    if (typing === e) { flush(); return }
    if (e.tagName === 'SELECT') { if (!guarded(e)) say({ kind: 'scegli', target: describe(e), value: e.multiple ? '' : e.value, send: picksSend(e, e.selectedOptions[0]), kill: picksKill(e, e.selectedOptions[0]) }); return }
    if (/^(checkbox|radio)$/.test(e.type)) { flush(); if (!guarded(e)) say({ kind: 'spunta', target: describe(e), value: String(e.checked), send: sendWord.test(labelOf(e)), kill: killWord.test(labelOf(e)) }) }
  });
  on('keydown', ev => {
    const e = ev.target;
    if (ev.key !== 'Enter' || ev.isComposing || !(e instanceof HTMLInputElement) || !editable(e)) return;
    typing = typing || null; flush();
    enter = Date.now();
    if (!guarded(e)) say({ kind: 'invio', target: describe(e), send: true });
  });
  on('click', ev => {
    const from = ev.composedPath()[0];
    if (!(from instanceof Element)) return;
    const e = from.closest('a,button,input,select,textarea,label,summary,[role=button],[role=link],[role=tab],[role=menuitem],[role=option],[role=switch],[onclick],[contenteditable]') || from;
    // Invio in un modulo preme da solo il suo pulsante: gia' registrato
    if (ev.detail === 0 && Date.now() - enter < 300) return;
    if (typing && typing !== e) flush();
    if (e.tagName === 'SELECT' || e.tagName === 'OPTION' || editable(e) || /^(checkbox|radio|file)$/.test(e.type)) return;
    if (e.tagName === 'LABEL' && e.control) return;
    if (guarded(e)) return;
    say({ kind: 'clic', target: describe(e), send: sends(e), kill: kills(e) });
  });
  addEventListener('pagehide', () => { if (window.__chrustRec === KEY) flush() }, true);
}
