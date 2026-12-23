// Riconoscimento degli elementi per il registratore di azioni: la stessa logica descrive un
// elemento mentre si registra e lo ritrova mentre si ripete. Se i segni non portano tutti allo
// stesso elemento ci si ferma: mai scegliere "quello che somiglia di piu'".
// Mondo isolato: il sito non vede queste funzioni. Qui si ricordano i campi che sono stati
// password anche solo per un momento, comparsi prima o dopo.
const seenPw = window.__chrustSeen || (window.__chrustSeen = (() => {
  const seen = new WeakSet(), sel = 'input[type=password]';
  const add = n => { if (n.nodeType !== 1) return; if (n.matches(sel)) seen.add(n); n.querySelectorAll(sel).forEach(e => seen.add(e)) };
  if (document.documentElement) add(document.documentElement);
  new MutationObserver(l => l.forEach(m => {
    if (m.type === 'attributes') { if (String(m.oldValue).toLowerCase() === 'password' || m.target.type === 'password') seen.add(m.target) }
    else m.addedNodes.forEach(add);
  })).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['type'], attributeOldValue: true });
  return seen;
})());
const norm = s => String(s || '').replace(/\s+/g, ' ').trim().slice(0, 120);
const auto = s => /\d{4,}|[0-9a-f]{8,}|^:r|^(ember|react|mui|radix|headlessui)/i.test(s);
const secretName = /pass|pwd|\bpw\b|\bpin\b|otp|cvv|cvc|csc|iban|secret|segret|one-time|cc-|card.?num|numero.?(di.?|della.?)?carta|(security|verif|auth)\w*.?code|codice.?(di.?)?(sicur|verif|acces)/i;
const sendWord = /\b(invita\w*|invite|trasmett\w*|rinnov\w*|renew|upgrade|installa|install|unisciti|join|vota|vote|attiva|invia|invio|manda|spedisci|pubblica|conferma|ordina|acquista|compra|paga|prenota|iscriviti|firma|accett\w*|condividi|rispondi|trasferisci|versa|procedi|registrati|send|submit|publish|post|confirm|order|buy|pay|book|sign|agree|accept|place|share|reply|transfer|checkout|proceed|register|subscribe)\b/i;
const killWord = /\b(annull\w*\s(\w+\s){0,3}(ordin|abbonament|prenotazion|iscrizion)\w*|cancel\w*\s(\w+\s){0,3}(order|subscription|booking|membership|plan)|reimposta\w*|ripristina\w*|reset|disabilita\w*|disable|azzera\w*|elimina\w*|cancella\w*|rimuov\w*|svuota\w*|cestin\w*|revoc\w*|disiscriv\w*|blocca|distrugg\w*|disdici|disattiva|delete|remove|erase|clear|destroy|discard|deactivate|trash|bin|revoke|unsubscribe|block|ban|leave)\b/i;
const vis = e => {
  const r = e.getBoundingClientRect();
  return r.width > 0 && r.height > 0 && (!e.checkVisibility || e.checkVisibility({ checkVisibilityCSS: true }));
};
// una casella disegnata dal sito nasconde quella vera: vale la sua etichetta
const usable = e => vis(e) || (/^(checkbox|radio)$/.test(e.type) && e.labels && [...e.labels].some(vis));
// dal prototipo: un elemento con `name="querySelectorAll"` nasconderebbe il metodo di `document`
const qsa = Document.prototype.querySelectorAll;
const all = css => { try { return [...qsa.call(document, css)] } catch { return [] } };
const labelOf = e => norm((e.labels && e.labels[0] && e.labels[0].innerText) || e.getAttribute('aria-label') || '');
const textOf = e => /^(INPUT|SELECT|TEXTAREA)$/.test(e.tagName)
  ? (/^(submit|button|reset)$/.test(e.type) ? norm(e.value) : '')
  : norm(e.innerText);
const editable = e => e.isContentEditable || e.tagName === 'TEXTAREA' ||
  (e.tagName === 'INPUT' && !/^(checkbox|radio|submit|button|reset|image|file|hidden|range|color)$/.test(e.type));
const names = e => [e.id, e.name, e.placeholder, e.autocomplete, labelOf(e)].join(' ');
const card = v => {
  v = String(v || '').replace(/[\s-]/g, '');
  if (!/^\d{13,19}$/.test(v)) return false;
  return [...v].reverse().reduce((t, d, i) => t + (i % 2 ? (d * 2 > 9 ? d * 2 - 9 : d * 2) : +d), 0) % 10 === 0;
};
// codici usa e getta: nome esatto, casella da un carattere, o poche cifre
const codeLike = e => /^(code|codice|token|otp|pin|mfa|totp|2fa)$/i.test(e.name || '') || /^(code|codice|token|otp|pin|mfa|totp|2fa)$/i.test(e.id || '')
  || (e.tagName === 'INPUT' && (e.maxLength === 1 || (e.inputMode === 'numeric' && e.maxLength >= 4 && e.maxLength <= 8)));
// `seenPw`: campo che e' stato di tipo password, anche se ora mostra il testo
const secret = e => e.type === 'password' || seenPw.has(e) || codeLike(e) || card(e.value) || /cc-|one-time/.test(e.autocomplete || '') || secretName.test(names(e));
// pagina con un controllo "non sono un robot" o con campi di pagamento visibili
// questi due controlli non passano da `all`: se qualcosa va storto lo script si ferma, non tace
const must = css => [...qsa.call(document, css)];
const captcha = () => must('iframe[src*="captcha"],iframe[src*="challenges.cloudflare"],.g-recaptcha,.h-captcha,.cf-turnstile,[id*="captcha" i],[class*="captcha" i]').some(e => vis(e) && !e.closest('.grecaptcha-badge'));
const paying = () => must('[autocomplete*="cc-"],iframe[src*="stripe.com"],iframe[src*="paypal"],iframe[src*="adyen"]').some(vis);

const path = e => {
  const out = [];
  for (; e && e.nodeType === 1 && e !== document.documentElement; e = e.parentElement) {
    const same = e.parentElement ? [...e.parentElement.children].filter(c => c.tagName === e.tagName) : [e];
    out.unshift(e.tagName.toLowerCase() + (same.length > 1 ? `:nth-of-type(${same.indexOf(e) + 1})` : ''));
  }
  return out.join('>');
};

/// Segni con cui ritrovare l'elemento; `s` = segno forte, che da solo basta.
const describe = e => {
  const tag = e.tagName.toLowerCase(), css = [];
  const add = (c, s) => { if (all(c).length === 1) css.push({ c, s }) };
  if (e.id && !auto(e.id)) add('#' + CSS.escape(e.id), true);
  for (const a of ['data-testid', 'data-test', 'data-qa', 'name', 'aria-label', 'placeholder', 'title', 'href']) {
    const v = e.getAttribute(a);
    if (v && v.length < 200 && (a === 'name' || a === 'href' || !auto(v))) add(`${tag}[${a}="${CSS.escape(v)}"]`, true);
  }
  if (/^(radio|checkbox)$/.test(e.type) && e.name) add(`${tag}[name="${CSS.escape(e.name)}"][value="${CSS.escape(e.value)}"]`, true);
  add(path(e), false);
  return { tag, type: e.type && typeof e.type === 'string' ? e.type : '', text: textOf(e), label: labelOf(e), css };
};

/// Sotto il punto c'e' (o c'e' dentro il comando) un riquadro: il clic finirebbe a un altro sito.
const FRAMES = 'iframe,frame,object,embed,portal,fencedframe';
const framed = (hit, boxes, x, y) => (hit.matches && hit.matches(FRAMES)) || boxes.some(b => [...b.querySelectorAll(FRAMES)].some(f => {
  const r = f.getBoundingClientRect();
  return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
}));

/// L'elemento descritto da `t`, o il motivo per cui non si puo' usare.
const find = t => {
  const hits = new Map();
  const hit = (list, s) => { if (list.length === 1) hits.set(list[0], (hits.get(list[0]) || false) || s) };
  for (const c of t.css) hit(all(c.c).filter(usable), c.s);
  if (t.text) hit(all(t.tag).filter(e => vis(e) && textOf(e) === t.text), true);
  else if (t.label) hit(all(t.tag).filter(e => usable(e) && labelOf(e) === t.label && e.type === (t.type || e.type)), true);
  if (!hits.size) return { why: 'manca' };
  if (hits.size > 1) return { why: 'ambiguo' };
  const [e, strong] = [...hits][0];
  // resta solo la posizione nella pagina: li' ora c'e' altro
  if (e.tagName.toLowerCase() !== t.tag || !strong) return { why: 'manca' };
  if (t.text && textOf(e) !== t.text) return { why: 'cambiato', now: textOf(e) };
  if (e.disabled || e.getAttribute('aria-disabled') === 'true') return { why: 'spento' };
  return { e };
};

const sends = e => {
  const b = e.closest('button,input,a,[role=button]') || e;
  const isSubmit = !!b.form && (b.type === 'submit' || b.type === 'image');
  return isSubmit || sendWord.test(textOf(b) + ' ' + labelOf(b));
};
const kills = e => {
  const b = e.closest('button,input,a,[role=button]') || e;
  return killWord.test([textOf(b), labelOf(b), b.title, b.id, b.name].join(' '));
};
// una voce di menu puo' agire da sola (`onchange`) o chiamarsi "Elimina"
const picksSend = (e, o) => sendWord.test(labelOf(e) + ' ' + ((o && o.text) || '')) || e.hasAttribute('onchange');
const picksKill = (e, o) => killWord.test(labelOf(e) + ' ' + ((o && o.text) || ''));
