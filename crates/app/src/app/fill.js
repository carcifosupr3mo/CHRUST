// Scrive utente e password nei campi di accesso della pagina. Gira nel mondo isolato: il sito vede
// i campi compilati e gli eventi, non questo script. Non invia mai il modulo.
(function (origin, user, pass) {
  'use strict';
  // la pagina puo' essere cambiata tra la scelta e l'esecuzione
  if (location.origin !== origin) return 'altrove';

  const inputs = [];
  (function walk(root) {
    for (const e of root.querySelectorAll('*')) {
      if (e instanceof HTMLInputElement) inputs.push(e);
      if (e.shadowRoot) walk(e.shadowRoot);
    }
  })(document);

  // un campo che la persona non vede non si compila: puo' essere una trappola del sito
  const usable = (e) => {
    if (e.disabled || e.readOnly) return false;
    if (!e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return false;
    const r = e.getBoundingClientRect();
    return r.width > 4 && r.height > 4 && r.right + scrollX > 0 && r.bottom + scrollY > 0;
  };
  const hints = (e) => (e.getAttribute('autocomplete') || '').toLowerCase().split(/\s+/);
  const has = (e, word) => hints(e).includes(word);
  const name = (e) => [e.name, e.id, e.placeholder, e.getAttribute('aria-label')].join(' ');
  const fields = inputs.filter(usable);

  let active = document.activeElement;
  while (active && active.shadowRoot && active.shadowRoot.activeElement) {
    active = active.shadowRoot.activeElement;
  }

  const passwords = fields.filter((e) => e.type === 'password' && !has(e, 'one-time-code'));
  const known = passwords.filter((e) => !has(e, 'new-password'));
  const password =
    known.find((e) => e === active) ||
    known.find((e) => active && active.form && e.form === active.form) ||
    known.find((e) => has(e, 'current-password')) ||
    known[0] ||
    // una sola password in tutta la pagina: il sito l'ha solo descritta male
    (passwords.length === 1 ? passwords[0] : null);

  const texts = fields.filter(
    (e) =>
      ['text', 'email', 'tel'].includes(e.type) &&
      !has(e, 'one-time-code') &&
      !/search|cerca|captcha|otp/i.test(name(e))
  );
  const isUser = (e) => has(e, 'username') || has(e, 'email');
  const looksUser = (e) => /user|login|utente|account|identifier|e-?mail/i.test(name(e));
  let login = null;
  if (password) {
    const before = texts.filter(
      (e) =>
        e.form === password.form &&
        e.compareDocumentPosition(password) & Node.DOCUMENT_POSITION_FOLLOWING
    );
    login = before.findLast(isUser) || before.findLast(looksUser) || before.at(-1) || null;
  } else {
    // accesso in due pagine: qui c'e' solo l'utente
    const mails = texts.filter((e) => e.type === 'email');
    login =
      texts.find((e) => has(e, 'username')) ||
      texts.find((e) => e === active && (isUser(e) || looksUser(e))) ||
      texts.find((e) => e.type !== 'email' && looksUser(e)) ||
      (mails.length === 1 ? mails[0] : null);
  }

  const value = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
  const write = (e, text) => {
    e.focus();
    value.set.call(e, text);
    e.dispatchEvent(
      new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertReplacementText' })
    );
    e.dispatchEvent(new Event('change', { bubbles: true, composed: true }));
    return value.get.call(e) === text;
  };
  const wroteUser = !!(login && user) && write(login, user);
  const wrotePass = !!(password && pass) && write(password, pass);
  if (wrotePass) return wroteUser || !login || !user ? 'tutto' : 'solo_password';
  return wroteUser ? 'solo_utente' : 'nessuno';
})
