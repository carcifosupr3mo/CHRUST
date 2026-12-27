// Lettura e gesti per Claude, nel mondo isolato della pagina (dopo `macros.js`): il sito non vede
// queste funzioni e non puo' falsificarne le risposte. ARGS arriva da Chrust.
//
// Ogni elemento utilizzabile riceve un numero. I numeri non si riusano mai, nemmeno cambiando
// pagina: un numero letto prima non puo' indicare un elemento arrivato dopo.
const out = r => JSON.stringify({ host: location.hostname, url: location.href, title: clean(document.title).slice(0, 200), last: refs.n, ...r });
const refs = window.__chrustRefs || (window.__chrustRefs = { n: 0, of: new WeakMap(), at: new Map() });
refs.n = Math.max(refs.n, ARGS.start);
// caratteri invisibili o che capovolgono il testo: servono solo a nascondere istruzioni
const clean = s => String(s || '').replace(/[\u2028\u2029]/g, ' ').replace(/[\u00AD\u034F\u061C\u115F\u1160\u17B4\u17B5\u180B-\u180F\u200B-\u200F\u202A-\u202E\u2060-\u206F\u3164\uFE00-\uFE0F\uFEFF\uFFA0\uFFF9-\uFFFB]|[\u{E0000}-\u{E0FFF}]/gu, '');
// per i confronti con cio' che la persona ha approvato: come `norm`, ma senza tagliare
const flat = s => String(s || '').replace(/\s+/g, ' ').trim();
const refOf = e => {
  let n = refs.of.get(e);
  if (!n) { n = ++refs.n; refs.of.set(e, n); refs.at.set(n, new WeakRef(e)) }
  return n;
};
const ACTIVE = 'a[href],button,input,select,textarea,summary,[contenteditable=""],[contenteditable=true],[role=button],[role=link],[role=checkbox],[role=radio],[role=tab],[role=menuitem],[role=option],[role=switch],[role=combobox],[role=textbox],[onclick]';
const LEAF = ACTIVE.replace(',[onclick]', '');
const control = n => n.matches(LEAF) || (n.hasAttribute('onclick') && !n.querySelector(ACTIVE) && (n.innerText || '').length <= 200);
// come `vis`, ma scarta anche il testo trasparente, minuscolo o del colore dello sfondo
const shown = e => {
  if (e.checkVisibility && !e.checkVisibility({ checkVisibilityCSS: true, checkOpacity: true })) return false;
  const s = getComputedStyle(e);
  return s.display === 'contents' || parseFloat(s.fontSize) >= 5;
};
const plainColor = e => {
  const s = getComputedStyle(e), col = s.color.match(/[\d.]+/g) || [];
  if (col.length > 3 && +col[3] < 0.15) return false;
  for (let b = e; b; b = b.parentElement) {
    const bs = getComputedStyle(b);
    if (bs.backgroundImage !== 'none') return true;
    const bg = bs.backgroundColor.match(/[\d.]+/g) || [];
    if (bg.length > 3 && +bg[3] < 0.5) continue;
    if (bg.length < 3) return true;
    return [0, 1, 2].some(i => Math.abs(bg[i] - col[i]) > 12);
  }
  return [0, 1, 2].some(i => 255 - col[i] > 12);
};
const kindOf = e => {
  const role = e.getAttribute('role');
  if (e.tagName === 'A' || role === 'link') return 'link';
  if (e.tagName === 'SELECT' || role === 'combobox' && !editable(e)) return 'menu';
  if (/^(checkbox|radio)$/.test(e.type) || /^(checkbox|radio|switch)$/.test(role || '')) return 'casella';
  if (editable(e) || role === 'textbox') return 'campo';
  return 'pulsante';
};
// tutto cio' che dice a che cosa serve un comando, anche se e' solo un'icona
const referred = e => (e.getAttribute('aria-labelledby') || '').split(/\s+/).map(i => i && document.getElementById(i)).filter(Boolean).map(x => norm(x.innerText)).join(' ');
const altOf = e => [...e.querySelectorAll('img[alt],[aria-label],[title],svg title')].slice(0, 6).map(x => norm(x.alt || x.getAttribute('aria-label') || x.getAttribute('title') || x.textContent)).join(' ');
const known = e => textOf(e) || labelOf(e) || norm(referred(e)) || norm(e.placeholder || e.title) || norm(altOf(e));
const nameOf = e => known(e) || norm(e.name || e.id);
const grantWord = /(?<!\p{L})(consent\p{L}*|acconsent\p{L}*|autorizz\p{L}*|approv\p{L}*|conced\p{L}*|allow|authori[sz]e|approve|grant|permett\p{L}*|ok|s[iì]|yes)(?!\p{L})/iu;
// scritte dei pulsanti che pubblicano o inoltrano; come parole comuni ("Posta in arrivo") sono innocue
const pushWord = /(?<!\p{L})(posta|twitta|inoltra|dona|tweet|repost|forward|donate)(?!\p{L})/iu;
const holder = e => e.closest('button,input,select,a,[role=button],[role=menuitem],[role=option]') || e;
const wording = e => { const b = holder(e); return [textOf(b), labelOf(b), referred(b), b.title, altOf(b), b.name, b.id].join(' ') };
// pagine di accesso e di consenso: li' anche "Continua" concede qualcosa
const gate = /(^|\.)(accounts?|login|auth|oauth|sso|signin|idp)\./i.test(location.hostname) || /oauth|authorize|consent|saml/i.test(location.pathname);
const quote = s => '"' + clean(s).replace(/"/g, "'") + '"';
const tagOf = e => {
  const kind = kindOf(e);
  if (/^(INPUT|TEXTAREA)$/.test(e.tagName) && secret(e)) return `[campo riservato ${quote(labelOf(e) || e.placeholder)}: lo compila la persona]`;
  let t = `[${refOf(e)} ${kind} ${quote(nameOf(e))}`;
  if (kind === 'campo') {
    const v = norm(e.isContentEditable ? e.innerText : e.value);
    if (v) t += ` = ${quote(v)}`;
  }
  if (kind === 'casella') t += (e.checked || e.getAttribute('aria-checked') === 'true') ? ' spuntata' : ' vuota';
  if (e.tagName === 'SELECT') t += ` scelto ${quote(norm((e.selectedOptions[0] || {}).text))}, voci: ${[...e.options].slice(0, 40).map(o => quote(norm(o.text))).join(' ')}`;
  if (e.disabled || e.getAttribute('aria-disabled') === 'true') t += ' spento';
  return t + ']';
};

const read = () => {
  const parts = [];
  let size = 0;
  const limit = 400000;
  const put = s => { if (size < limit) { parts.push(s); size += s.length } };
  const walk = n => {
    if (size >= limit) return;
    if (n.nodeType === 3) {
      const s = clean(n.data).replace(/\s+/g, ' ');
      if (s.trim() && n.parentElement && plainColor(n.parentElement)) put(s);
      return;
    }
    if (n.nodeType !== 1 && n.nodeType !== 11) return;
    if (n.nodeType === 1) {
      if (/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|SVG|CANVAS|OBJECT|EMBED)$/i.test(n.tagName)) return;
      if (n.tagName === 'IFRAME' || n.tagName === 'FRAME') {
        if (vis(n)) { let h = ''; try { h = new URL(n.src).hostname } catch {} put(`\n[riquadro di ${quote(h)}: non leggibile]\n`) }
        return;
      }
      if (control(n) && usable(n)) { if (n.type !== 'hidden') put(' ' + tagOf(n) + ' '); if (n.tagName !== 'SUMMARY') return }
      if (!shown(n)) return;
      if (n.tagName === 'BR') return put('\n');
      if (n.tagName === 'IMG') { if (n.alt && vis(n)) put(` [immagine ${quote(norm(n.alt))}] `); return }
    }
    const s = n.nodeType === 1 ? getComputedStyle(n).display : '';
    const block = s && !/^(inline|contents)/.test(s);
    const cell = /^table-cell/.test(s);
    if (block && !cell) put('\n');
    if (/^H[1-6]$/.test(n.tagName || '')) put('#'.repeat(+n.tagName[1]) + ' ');
    if (n.tagName === 'LI') put('- ');
    (n.shadowRoot || n).childNodes.forEach(walk);
    if (n.shadowRoot) n.childNodes.forEach(c => { if (c.nodeType === 1 && c.assignedSlot) walk(c) });
    if (cell) put(' | ');
    else if (block) put('\n');
  };
  if (document.body) walk(document.body);
  const text = parts.join('').replace(/[ \t]+/g, ' ').replace(/ ?\n ?/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
  const size_ = 16000, from = ARGS.part * size_;
  return out({
    ok: true, text: text.slice(from, from + size_), parts: Math.max(1, Math.ceil(text.length / size_)),
    selected: clean(String(getSelection())).trim().slice(0, 4000), captcha: captcha(),
  });
};

// moduli di ricerca: premere Invio o "Cerca" non manda niente a nessuno
const seeks = e => {
  const button = !editable(e);
  if (button && (sendWord.test(wording(e)) || killWord.test(wording(e)) || grantWord.test(wording(e)))) return false;
  const field = x => x.type === 'search' || x.getAttribute('role') === 'searchbox' || /^(q|query|search|cerca|ricerca)$/i.test(x.name || '');
  const f = e.form;
  if (!f) return !button && (field(e) || !!e.closest('[role=search],search'));
  // una casella di ricerca dentro un modulo piu' grande non lo rende innocuo
  const texts = [...f.elements].filter(x => editable(x) && vis(x));
  return texts.length === 1 && field(texts[0]) && (button || e === texts[0])
    && (f.getAttribute('method') || 'get').toLowerCase() === 'get';
};
/// Che cosa c'e' attorno al comando: la riga, il messaggio, il modulo. Per la conferma.
const near = e => {
  const b = holder(e), own = norm(nameOf(b));
  // altri comandi con la stessa scritta (uno per riga): il contesto deve distinguere questo
  // i metodi si prendono dal prototipo: la pagina puo' oscurare quelli del documento
  const root = b.getRootNode();
  const alike = [...(root instanceof Document ? qsa : DocumentFragment.prototype.querySelectorAll).call(root, ACTIVE)].filter(x => usable(x) && norm(nameOf(x)) === own && (x === b || (!b.contains(x) && !x.contains(b))));
  let box = b;
  for (let p = b.parentElement; p && p !== document.body && p !== document.documentElement; p = p.parentElement) {
    if (alike.some(x => x !== b && p.contains(x))) break;
    box = p;
    if (p.matches('tr,li,[role=row],[role=listitem],[role=dialog],dialog,article,form,fieldset,section') || (p.innerText || '').length > 300) break;
  }
  let to = '';
  if (b.tagName === 'A') try { const u = new URL(b.href); to = u.host === location.host ? '' : ` (porta a ${u.host || u.protocol})` } catch {}
  const which = alike.length > 1 ? ` (${alike.indexOf(b) + 1} di ${alike.length})` : '';
  return norm(clean(box.innerText || '')).replace(/"/g, "'") + which + to;
};
/// Che cosa partirebbe premendo: i campi compilati del modulo, mai quelli riservati.
const contents = e => {
  const b = holder(e), f = b.form;
  let list = f ? [...f.elements] : [];
  for (let p = b.parentElement, i = 0; !f && p && p !== document.body && i < 6 && !list.length; p = p.parentElement, i++)
    list = [...p.querySelectorAll('input,textarea,select,[contenteditable=""],[contenteditable=true]')];
  const all_ = list.filter(x => x !== b && vis(x) && (editable(x) || x.tagName === 'SELECT') && !secret(x)).map(x => {
    const v = flat(x.tagName === 'SELECT' ? (x.selectedOptions[0] || {}).text : x.isContentEditable ? x.innerText : x.value);
    return v && clean(`${nameOf(x)}: ${v.length > 90 ? v.slice(0, 89) + '…' : v}`);
  }).filter(Boolean);
  return { fields: all_.slice(0, 6), more: Math.max(0, all_.length - 6) };
};
/// Contorno attorno al comando mentre la persona decide.
const unmark = () => { if (window.__chrustMark) { window.__chrustMark.remove(); window.__chrustMark = null } };
const mark = e => {
  unmark();
  const r = e.getBoundingClientRect(), d = document.createElement('div');
  d.style.cssText = `all:initial;position:absolute;pointer-events:none;box-sizing:border-box;z-index:2147483647;border:3px solid #2563EB;border-radius:6px;box-shadow:0 0 0 4px rgba(37,99,235,.3);left:${r.left + scrollX - 5}px;top:${r.top + scrollY - 5}px;width:${r.width + 10}px;height:${r.height + 10}px`;
  document.documentElement.append(d);
  window.__chrustMark = d;
  setTimeout(() => d.remove(), 320000);
};
/// Nella pagina c'e' una password gia' scritta: premere un comando puo' essere l'accesso.
const holdsPassword = () => {
  const look = root => [...root.querySelectorAll('*')].some(x =>
    (x instanceof HTMLInputElement && x.type === 'password' && x.value !== '') || (x.shadowRoot && look(x.shadowRoot)));
  return look(document.documentElement);
};
/// Premere questo elemento puo' inviare, concedere o cancellare qualcosa?
const risks = e => {
  const b = holder(e), said = wording(e);
  // qui Chrust ha scritto una password: ogni clic lo decide la persona
  if (ARGS.filled) return true;
  if (seeks(b)) return false;
  // un comando senza nome (sola icona) non si sa che cosa fa; un link normale porta a una pagina
  // `href="#"` o con `onclick`: e' un pulsante travestito da link
  const href = b.getAttribute('href') || '';
  const link = b.tagName === 'A' && /^https?:$/.test(b.protocol) && href !== '' && !href.startsWith('#')
    && b.getAttribute('role') !== 'button' && !b.hasAttribute('onclick');
  if (!link && !/^(checkbox|radio)$/.test(b.type) && !known(b)) return true;
  if (gate && !link && !editable(b)) return true;
  // un interruttore cambia subito un'impostazione
  if (b.getAttribute('role') === 'switch' || e.getAttribute('role') === 'switch') return true;
  const button = b.tagName === 'BUTTON' || b.getAttribute('role') === 'button' || /^(submit|button)$/.test(b.type) || (b.tagName === 'A' && !link);
  if (!link && holdsPassword()) return true;
  return kills(b) || sends(b) || killWord.test(said) || sendWord.test(said) || (!link && grantWord.test(said)) || (button && pushWord.test(said));
};
const deepAt = (x, y) => {
  let e = document.elementFromPoint(x, y);
  while (e && e.shadowRoot) { const i = e.shadowRoot.elementFromPoint(x, y); if (!i || i === e) break; e = i }
  return e;
};

const act = () => {
  if (window.__chrustGuardOff) { window.__chrustGuardOff(); window.__chrustGuardOff = null }
  unmark();
  if (captcha()) return out({ why: 'captcha' });
  const e = (refs.at.get(ARGS.ref) || { deref() {} }).deref();
  if (!e || !e.isConnected || !usable(e)) return out({ why: 'manca' });
  if (e.disabled || e.getAttribute('aria-disabled') === 'true') return out({ why: 'spento' });
  if (secret(e)) return out({ why: 'segreto' });
  if (paying()) return out({ why: 'pagamento' });
  const name = clean(nameOf(e) || e.tagName.toLowerCase()).replace(/"/g, "'");
  // serve solo per le conferme: su pagine grandi costa
  let found;
  const around = () => found ?? (found = near(e));
  const pick = ARGS.kind === 'scegli';
  if (pick && e.tagName !== 'SELECT') return out({ why: 'non-menu' });
  const options = pick ? [...e.options].filter(o => norm(o.text) === norm(ARGS.value) || o.value === ARGS.value) : [];
  if (pick && options.length !== 1) return out({ why: 'opzione' });
  if (ARGS.kind === 'scrivi' && !editable(e)) return out({ why: 'non-campo' });
  const enter = ARGS.kind === 'scrivi' && ARGS.enter;
  const risky = pick ? picksSend(e, options[0]) || picksKill(e, options[0])
    : enter ? !seeks(e)
    : ARGS.kind === 'clic' ? risks(e) : false;
  if (risky && !ARGS.sure && !ARGS.look) return out({ why: enter ? 'conferma-invio' : 'conferma', name, near: around() });
  // la persona ha approvato QUESTO pulsante: se la scritta e' cambiata non vale piu'
  if ((ARGS.sure || ARGS.look) && flat(name) !== flat(ARGS.name)) return out({ why: 'cambiato', name, near: around() });
  // piu' pulsanti uguali (una riga ciascuno): dal telefono la persona ha approvato questo testo
  if ((ARGS.sure || ARGS.look) && flat(ARGS.near) !== flat(around())) return out({ why: 'contesto', name, near: around() });
  const place = vis(e) ? e : [...(e.labels || [])].find(vis) || e;
  place.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
  if (ARGS.look) { mark(place); return out({ ok: true, name, near: around(), ...contents(e) }) }
  if (pick) {
    e.value = options[0].value;
    e.dispatchEvent(new Event('input', { bubbles: true }));
    e.dispatchEvent(new Event('change', { bubbles: true }));
    return out({ ok: true, done: true, name });
  }
  if (ARGS.kind === 'scrivi') {
    e.focus();
    const root = e.getRootNode();
    const focused = () => root.activeElement === e || e.contains(root.activeElement);
    if (!focused()) return out({ why: 'fuoco' });
    if (e.isContentEditable) getSelection().selectAllChildren(e); else if (e.select) e.select();
    document.execCommand(ARGS.value ? 'insertText' : 'delete', false, ARGS.value);
    if (!e.isContentEditable && e.value !== ARGS.value && (e.tagName === 'TEXTAREA' || e.tagName === 'INPUT')) {
      const p = e.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement;
      Object.getOwnPropertyDescriptor(p.prototype, 'value').set.call(e, ARGS.value);
      e.dispatchEvent(new Event('input', { bubbles: true }));
      e.dispatchEvent(new Event('change', { bubbles: true }));
    }
    return out({ ok: true, done: true, enter: enter && focused(), name });
  }
  const b = place.getBoundingClientRect();
  const x = b.left + b.width / 2, y = b.top + b.height / 2;
  const inside = t => t instanceof Node && (e === t || e.contains(t) || place.contains(t) || [...(e.labels || [])].some(l => l.contains(t)));
  const hit = deepAt(x, y);
  if (!inside(hit)) return out({ why: 'coperto' });
  // un riquadro di un altro sito sotto il puntatore: il clic andrebbe a lui
  if (framed(hit, [e, place], x, y)) return out({ why: 'riquadro' });
  // il clic cadrebbe su un altro comando contenuto in questo, che nessuno ha controllato
  const inner = hit.closest ? hit.closest(ACTIVE) : null;
  if (inner && inner !== e && e.contains(inner) && risks(inner)) return out({ why: 'annidato', name: clean(nameOf(inner)) });
  // il clic in arrivo vale solo su questo elemento
  const guard = ev => { if (ev.isTrusted && !inside(ev.composedPath()[0])) { ev.preventDefault(); ev.stopImmediatePropagation() } };
  const kinds = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'];
  const off = () => kinds.forEach(n => removeEventListener(n, guard, true));
  window.__chrustGuardOff = off;
  kinds.forEach(n => addEventListener(n, guard, true));
  setTimeout(off, 700);
  return out({ ok: true, x, y, name });
};

const scroll = () => {
  const area = document.scrollingElement || document.documentElement;
  const h = innerHeight * 0.85;
  if (ARGS.value === 'inizio') scrollTo(0, 0);
  else if (ARGS.value === 'fine') scrollTo(0, area.scrollHeight);
  else scrollBy({ top: ARGS.value === 'su' ? -h : h, behavior: 'instant' });
  return out({ ok: true, y: Math.round(scrollY), height: area.scrollHeight, end: scrollY + innerHeight >= area.scrollHeight - 4 });
};

// controllo e azione nello stesso istante: la scheda puo' essere passata a un altro sito
if (location.hostname.toLowerCase().replace(/\.$/, '') !== ARGS.host) return out({ why: 'altrove' });
if (document.readyState === 'loading') return out({ why: 'carica' });
return ARGS.kind === 'leggi' ? read() : ARGS.kind === 'scorri' ? scroll() : act();
