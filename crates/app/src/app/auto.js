// Riconosce da solo i campi di accesso della pagina e, quando Chrust lo chiede, li compila. Gira nel
// mondo isolato: il sito vede i campi compilati, non questo script. Non invia mai il modulo.
//
// Nel dubbio non compila: iscrizioni, cambi di password, newsletter e contatti restano alla persona,
// che puo' sempre usare il riquadro. Lavora solo quando la pagina cambia.
(function (token, origin, done) {
  'use strict';
  if (self.origin !== origin || location.origin !== origin) return null;
  window.__chrustAuto ||= make();
  return window.__chrustAuto.watch(token, origin, done);

  function make() {
    const LOGIN =
      /\b(log ?in\w*|sign ?in|log ?on|accedi|accesso|entra|entrar|autentica\w*|auth|authenticat\w*|connexion|connecter|anmeld\w*|einloggen|iniciar sesi[oó]n|acceder|identifica\w*|bentornat\w*|welcome back)\b/;
    const SIGN =
      /\b(sign ?up|regist(er|ra|ri|ro)\w*|iscri\w*|create|crea|creare|nuovo account|new account|join|inscri\w*|erstellen|onboarding)\b/;
    // qui la password salvata non c'entra, anche se la parola "accedi" compare accanto
    const OTHER =
      /\b(subscri\w*|abbonati|contatt\w*|contact\w*|avvisami|reset|recover\w*|recuper\w*|forgot\w*|dimenticat\w*|new password|nuova password|(change|cambia|modifica|update|aggiorna)\b.{0,20}\b(password|e ?mail)|(delete|elimina)\b.{0,12}\baccount)\b/;
    const NEVER = /\b(news ?letter\w*|mailing|unsubscribe|disiscri\w*|wait ?list)\b/;
    const CODE =
      /\b(otp|totp|one time|2fa|mfa|pin|cvv2?|cvc2?|csc|iban|captcha|token|codice (di )?(sicurezza|verifica)|(security|verification|auth|sms) ?code)\b/;
    const NEW = /\b(new|nuova|confirm\w*|conferma\w*|repeat|ripeti|retype|again|verify)\b/;
    const SEARCH = /\b(search|cerca|ricerca|query|trova|captcha)\b/;
    const USER = /\b(user\w*|log ?in\w*|sign ?in|utente|account|identifier|nickname)\b/;
    const MAIL = /\be ?mail\b/;
    const NEXT = /\b(next|avanti|continua|continue|prosegui|weiter|suivant|siguiente)\b/;
    const PLACE =
      /^(wp-)?((user|account|customer|member)s?[-_])?(log[-_]?(in|on)|sign[-_]?in|accedi|accesso|auth\w*|sso|sessions?|identifier|connexion|anmelden)([-_.]\w+)?$/;
    const HOST = /^(login|signin|accounts?|auth|sso|idp?|accedi)\./;
    const OPTIONS = {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['type', 'class', 'style', 'hidden', 'disabled', 'readonly', 'open', 'inert'],
    };

    // "userName", "user_name" e "user-name" si leggono allo stesso modo
    const plain = (...t) =>
      t
        .filter((x) => typeof x === 'string')
        .join(' ')
        .slice(0, 600)
        .replace(/([a-z])([A-Z])/g, '$1 $2')
        .replace(/[-_./:\s]+/g, ' ')
        .toLowerCase();
    const attr = (e, n) => e.getAttribute(n) || '';
    const has = (e, word) => attr(e, 'autocomplete').toLowerCase().split(/\s+/).includes(word);
    const name = (e) =>
      plain(
        attr(e, 'name'),
        e.id,
        attr(e, 'placeholder'),
        attr(e, 'aria-label'),
        e.labels?.[0]?.textContent
      );

    const visible = (e) => {
      if (!e.isConnected) return false;
      if (!e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return false;
      const r = e.getBoundingClientRect();
      if (r.width < 24 || r.height < 8) return false;
      if (r.right + scrollX <= 0 || r.bottom + scrollY <= 0) return false;
      if (r.left > Math.max(innerWidth, document.documentElement.scrollWidth)) return false;
      let seen = 1;
      for (let p = e; p; p = p.parentElement || p.getRootNode().host) {
        if (p.inert || (attr(p, 'aria-hidden') === 'true' && e.tabIndex < 0)) return false;
        const s = getComputedStyle(p);
        seen *= Number(s.opacity);
        if (s.clip !== 'auto') return false;
        if (seen < 0.2 || /^inset\((50|100)%|^circle\(0/.test(s.clipPath)) return false;
        // nascosto ritagliandolo in un contenitore minuscolo
        if (p !== e && s.overflow !== 'visible') {
          const box = p.getBoundingClientRect();
          if (box.width < 8 || box.height < 8) return false;
        }
      }
      return true;
    };
    // coperto da altro: la persona non lo vede. Etichette e icone del campo non contano. Vale solo
    // per i campi: le parole di un pulsante contano anche sotto un avviso
    const shown = (e) => {
      if (!visible(e)) return false;
      const r = e.getBoundingClientRect();
      const x = r.left + r.width / 2;
      const y = r.top + r.height / 2;
      const top = x >= 0 && y >= 0 && x < innerWidth && y < innerHeight;
      const hit = top && e.getRootNode().elementFromPoint(x, y);
      if (!hit || hit === e || hit.contains(e) || [...(e.labels || [])].some((l) => l.contains(hit)))
        return true;
      const wrap = e.parentElement;
      return !!wrap && !['FORM', 'BODY'].includes(wrap.tagName) && wrap.contains(hit);
    };
    const usable = (e) => !e.matches(':disabled') && !e.readOnly && shown(e);
    const isText = (e) =>
      ['text', 'email', 'tel'].includes(e.type) &&
      !has(e, 'one-time-code') &&
      !SEARCH.test(name(e)) &&
      !CODE.test(name(e));
    const isUser = (e) => has(e, 'username') || has(e, 'email') || e.type === 'email';
    const looksUser = (e) => isUser(e) || USER.test(name(e)) || MAIL.test(name(e));

    const active = () => {
      let a = document.activeElement;
      while (a?.shadowRoot?.activeElement) a = a.shadowRoot.activeElement;
      return a;
    };
    const buttons = (f) => {
      const go = [...f.elements].filter((b) => ['submit', 'image'].includes(b.type) && visible(b));
      return plain(
        ...go.flatMap((b) => [b.value, (b.textContent || '').trim(), attr(b, 'aria-label')])
      );
    };
    const path = (u) => {
      try {
        return decodeURIComponent(new URL(u, location.href).pathname);
      } catch {
        return '';
      }
    };

    // Che cosa dicono indirizzo, modulo, pulsante e titolo vicino: -1 altro, 1 accesso, 0 non si sa
    const mood = (e) => {
      const f = e.form;
      let good = false;
      let bad = false;
      const judge = (text, strict) => {
        const yes = LOGIN.test(text);
        if (NEVER.test(text)) bad = true;
        else if (OTHER.test(text) && (strict || !yes)) bad = true;
        else if (yes) good = true;
        else if (SIGN.test(text)) bad = true;
      };
      const here = plain(path(location.href));
      if (NEVER.test(here) || OTHER.test(here) || (SIGN.test(here) && !LOGIN.test(here))) bad = true;
      if (f) {
        judge(plain(path(attr(f, 'action'))), true);
        judge(plain(attr(f, 'id'), attr(f, 'name'), attr(f, 'class'), attr(f, 'aria-label')));
        judge(buttons(f));
      }
      // il titolo piu' vicino, senza uscire dalla sezione del modulo
      let box = f || e.parentElement;
      for (let i = 0; box && i < 4 && !['BODY', 'MAIN', 'HTML'].includes(box.tagName); i++) {
        const h = [...box.querySelectorAll('h1,h2,h3,h4,legend,[role=heading]')].find(visible);
        if (h) {
          judge(plain(h.textContent.trim()), true);
          break;
        }
        box = box.parentElement;
        if (box && [...box.querySelectorAll('form')].some((o) => o !== f)) break;
      }
      return bad ? -1 : good ? 1 : 0;
    };
    // il modulo manda i dati a questo sito, o a un nome dello stesso ramo (www, accounts...)
    const stays = (f) => {
      const base = (h) => h.replace(/^www\./, '');
      const here = base(location.hostname);
      const ok = (target) => {
        let u;
        try {
          u = new URL(target, f.baseURI);
        } catch {
          return false;
        }
        if (u.protocol === 'javascript:' || u.origin === location.origin) return true;
        const there = base(u.hostname);
        const near = there === here || there.endsWith('.' + here) || here.endsWith('.' + there);
        return u.protocol === 'https:' && near && there.includes('.');
      };
      // `elements` non comprende i pulsanti immagine
      const images = [...f.getRootNode().querySelectorAll('input[type=image]')];
      const targets = [...f.elements, ...images.filter((b) => b.form === f)].map((b) =>
        attr(b, 'formaction')
      );
      return [attr(f, 'action'), ...targets].filter(Boolean).every(ok);
    };
    const loginPage = () =>
      HOST.test(location.hostname) ||
      location.pathname
        .toLowerCase()
        .split('/')
        .some((s) => PLACE.test(s));

    let inputs = [];
    const known = new Set();
    const roots = new Set();
    const handled = new WeakMap();
    let fresh = [];
    let whole = true;

    const walk = (root) => {
      const add = (e) => {
        if (e instanceof HTMLInputElement && !known.has(e)) {
          known.add(e);
          inputs.push(e);
          gap = 120;
        }
        if (e.shadowRoot && !roots.has(e.shadowRoot)) {
          roots.add(e.shadowRoot);
          watcher.observe(e.shadowRoot, OPTIONS);
          walk(e.shadowRoot);
        }
      };
      if (root instanceof Element) add(root);
      for (const e of root.querySelectorAll('*')) add(e);
    };
    const collect = () => {
      if (whole) {
        walk(document);
        for (const r of roots) walk(r);
      } else {
        for (const n of fresh) if (n.isConnected) walk(n);
      }
      whole = false;
      fresh = [];
      for (const e of known) if (!e.isConnected) known.delete(e);
      inputs = inputs.filter((e) => known.has(e));
    };

    // Il passo di accesso da compilare adesso, oppure `null`
    const find = () => {
      const fields = inputs.filter(usable);
      const act = active();
      const near = (e) => (e === act ? 2 : act?.form && e.form === act.form ? 1 : 0);
      const texts = fields.filter(isText);
      const secrets = fields.filter((e) => e.type === 'password');
      const same = (e) => (o) => o.form === e.form;
      const letter = (e) =>
        e.form && [...e.form.elements].some((o) => o instanceof HTMLTextAreaElement && visible(o));
      const page = loginPage();

      let best = null;
      for (const p of secrets) {
        if (p.value || has(p, 'new-password') || has(p, 'one-time-code')) continue;
        if (CODE.test(name(p)) || NEW.test(name(p))) continue;
        if (secrets.filter(same(p)).length !== 1 || letter(p)) continue;
        if (p.form && !stays(p.form)) continue;
        const group = texts.filter(same(p));
        const m = mood(p);
        if (m < 0 || group.length > 2) continue;
        if (group.length === 2 && m === 0 && !page && !has(p, 'current-password')) continue;
        const before = group.filter(
          (e) => e.compareDocumentPosition(p) & Node.DOCUMENT_POSITION_FOLLOWING
        );
        const login =
          before.findLast(isUser) ||
          before.findLast(looksUser) ||
          (group.length === 1 && before[0]) ||
          null;
        const rank = near(p) * 2 + m;
        if (!best || rank > best.rank) best = { password: p, login, rank };
      }
      if (best) return best;

      // accesso in due passaggi: per ora c'e' solo l'utente
      const isMail = (e) => e.type === 'email' || has(e, 'email') || MAIL.test(name(e));
      const alone = texts.filter(isMail).length === 1;
      for (const e of texts) {
        if (e.value || secrets.some(same(e)) || letter(e)) continue;
        const sure = has(e, 'username');
        if (!sure && texts.filter(same(e)).length > 1) continue;
        const m = mood(e);
        if (m < 0) continue;
        const own = USER.test(name(e));
        // "Utente" e "Avanti": il primo di due passaggi, anche senza la parola "accedi"
        const step = own && e.form && NEXT.test(buttons(e.form));
        const fits =
          sure || step || (m > 0 && (own || isMail(e))) || (page && (own || (isMail(e) && alone)));
        if (!fits) continue;
        const rank = near(e) * 2 + m + (sure ? 1 : 0);
        if (!best || rank > best.rank) best = { password: null, login: e, rank };
      }
      return best;
    };

    // Utenti che la pagina mostra gia' (secondo passaggio): dicono di quale voce si tratta
    const others = (p) => {
      const list = inputs
        .filter((e) => e.form === p.form && e.value && ['hidden', 'text', 'email'].includes(e.type))
        .filter((e) => !usable(e) && looksUser(e))
        .map((e) => e.value);
      const box = p.form || p.closest('main,section,[role=main]') || p.parentElement;
      const text = (box?.innerText || '').slice(0, 3000);
      list.push(...(text.match(/[^\s@<>()",;:]{1,64}@[^\s@<>()",;:]{1,190}\.[a-z]{2,}/gi) || []));
      return list.filter((v) => v.length <= 200).slice(0, 6);
    };
    const describe = (hit) => {
      const e = hit.password || hit.login;
      return { e, key: (hit.password ? 'p' : '') + (hit.login ? 'u' + hit.login.value : '') };
    };

    let token = '';
    let origin = '';
    let found = null;
    let answer = null;
    let ready = false;
    let timer = 0;
    let gap = 120;
    let retries = 0;

    const soon = (ms) => {
      if (!timer && answer && ready) timer = setTimeout(run, ms);
    };
    function run() {
      timer = 0;
      // in secondo piano non si guarda: si riprende quando la scheda torna visibile
      if (!answer || document.hidden) return;
      collect();
      const hit = find();
      if (hit) {
        const { e, key } = describe(hit);
        if (handled.get(e) !== key) {
          const r = e.getBoundingClientRect();
          const k = devicePixelRatio;
          found = { ...hit, key };
          return finish({
            token,
            passo: !hit.password ? 'utente' : hit.login && !hit.login.value ? 'tutto' : 'password',
            utente: (hit.login?.value || '').slice(0, 200),
            altri: hit.password && !hit.login ? others(hit.password) : [],
            campo: [r.left * k, r.top * k, r.width * k, r.height * k],
          });
        }
      }
      gap = Math.min(gap * 2, 2000);
      // un campo che compare con un'animazione puo' non cambiare piu' il documento
      if (retries < 4 && inputs.some((e) => (e.type === 'password' || isText(e)) && !shown(e))) {
        retries++;
        soon(400 * retries);
      }
    }
    const watcher = new MutationObserver((list) => {
      let useful = false;
      for (const m of list) {
        if (m.type !== 'childList') {
          useful ||= inputs.length > 0;
          continue;
        }
        useful ||= m.removedNodes.length > 0 && inputs.length > 0;
        for (const n of m.addedNodes) {
          if (!(n instanceof Element)) continue;
          useful = true;
          retries = 0;
          if (fresh.length < 500) fresh.push(n);
          else whole = true;
        }
      }
      if (useful) soon(gap);
    });
    const nudge = (e) => {
      if (e.type === 'focusin') {
        if (!(e.composedPath()[0] instanceof HTMLInputElement)) return;
        gap = 120;
      }
      if (e.type === 'visibilitychange' || inputs.length) soon(gap);
    };
    const events = ['focusin', 'transitionend', 'animationend', 'visibilitychange'];
    function listen(on) {
      watcher.disconnect();
      clearTimeout(timer);
      timer = 0;
      const act = on ? 'addEventListener' : 'removeEventListener';
      for (const k of events) document[act](k, nudge, true);
      if (!on) return;
      watcher.observe(document, OPTIONS);
      for (const r of roots) {
        if (r.host.isConnected) watcher.observe(r, OPTIONS);
        else roots.delete(r);
      }
    }
    function finish(value) {
      const tell = answer;
      answer = null;
      listen(false);
      if (tell) tell(value);
    }

    const value = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
    const put = (e, text, focus) => {
      if (focus) e.focus();
      value.set.call(e, text);
      e.dispatchEvent(
        new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertReplacementText' })
      );
      e.dispatchEvent(new Event('change', { bubbles: true, composed: true }));
      return value.get.call(e) === text;
    };

    return {
      // Promessa del prossimo passo di accesso. `done`: quello di prima non va piu' segnalato
      watch(t, o, done) {
        finish(null);
        if (done && found) {
          const { e, key } = describe(found);
          handled.set(e, key);
        }
        token = t;
        origin = o;
        found = null;
        gap = 120;
        retries = 0;
        whole = true;
        return new Promise((tell) => {
          answer = tell;
          listen(true);
          // prima che la pagina sia pronta, cio' che si scrive spesso viene cancellato
          const start = () => {
            ready = true;
            soon(120);
          };
          if (ready || document.readyState === 'complete') return start();
          addEventListener('load', start, { once: true });
          setTimeout(start, 1500);
        });
      },
      // Scrive nei campi segnalati, se tutto e' ancora com'era
      write(t, o, user, pass) {
        const moved = () => self.origin !== o || location.origin !== o;
        if (t !== token || o !== origin || !found || moved() || document.hidden) return 'cambiata';
        collect();
        const now = find();
        if (!now || now.password !== found.password || now.login !== found.login) return 'cambiata';
        if (describe(now).key !== found.key) return 'cambiata';
        const { login, password } = now;
        // la persona sta scrivendo altrove: i campi si riempiono, il cursore resta dov'e'
        const a = active();
        const busy =
          a &&
          a !== login &&
          a !== password &&
          (a.isContentEditable || a.matches('input,textarea,select,iframe'));
        let wrote = '';
        if (login && !login.value && user && put(login, user, !busy)) wrote = 'utente';
        if (password) {
          // la pagina ha appena reagito al nome utente: il campo dev'essere ancora lo stesso
          if (!pass || moved() || password.type !== 'password') return 'cambiata';
          if (password.value || !usable(password)) return 'cambiata';
          if (put(password, pass, !busy)) wrote = 'password';
        }
        return wrote ? wrote + (busy ? ' altrove' : '') : 'nessuno';
      },
    };
  }
})
