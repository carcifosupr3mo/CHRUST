// Riconoscimento degli elementi per il registratore di azioni: la stessa logica descrive un
// elemento mentre si registra e lo ritrova mentre si ripete. Se i segni non portano tutti allo
// stesso elemento ci si ferma: mai scegliere "quello che somiglia di piu'".
const norm = s => String(s || '').replace(/\s+/g, ' ').trim().slice(0, 120);
const auto = s => /\d{4,}|[0-9a-f]{8,}|^:r|^(ember|react|mui|radix|headlessui)/i.test(s);
const secretName = /pass|pwd|\bpw\b|\bpin\b|otp|cvv|cvc|csc|iban|secret|segret|one-time|cc-|card.?num|numero.?(di.?|della.?)?carta|(security|verif|auth)\w*.?code|codice.?(di.?)?(sicur|verif|acces)/i;
const sendWord = /\b(invia|invio|manda|spedisci|pubblica|conferma|ordina|acquista|compra|paga|prenota|iscriviti|firma|accetta|send|submit|publish|post|confirm|order|buy|pay|book|sign|agree|place)\b/i;
const killWord = /\b(elimina\w*|cancella\w*|rimuov\w*|svuota\w*|distrugg\w*|disdici|disattiva|delete|remove|erase|clear|destroy|discard|deactivate)\b/i;
const vis = e => {
  const r = e.getBoundingClientRect();
  return r.width > 0 && r.height > 0 && (!e.checkVisibility || e.checkVisibility({ checkVisibilityCSS: true }));
};
// una casella disegnata dal sito nasconde quella vera: vale la sua etichetta
const usable = e => vis(e) || (/^(checkbox|radio)$/.test(e.type) && e.labels && [...e.labels].some(vis));
const all = css => { try { return [...document.querySelectorAll(css)] } catch { return [] } };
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
// `__chrustPw`: campo che e' stato di tipo password, anche se ora mostra il testo
const secret = e => e.type === 'password' || !!(window.__chrustPw && window.__chrustPw(e)) || card(e.value) || /cc-|one-time/.test(e.autocomplete || '') || secretName.test(names(e));
// pagina con un controllo "non sono un robot" o con campi di pagamento visibili
const captcha = () => all('iframe[src*="captcha"],iframe[src*="challenges.cloudflare"],.g-recaptcha,.h-captcha,.cf-turnstile,[id*="captcha" i],[class*="captcha" i]').some(e => vis(e) && !e.closest('.grecaptcha-badge'));
const paying = () => all('[autocomplete*="cc-"],iframe[src*="stripe.com"],iframe[src*="paypal"],iframe[src*="adyen"]').some(vis);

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
