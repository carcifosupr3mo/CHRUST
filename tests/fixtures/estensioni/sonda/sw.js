// Ogni prova usa davvero l'API e controlla il risultato; niente semplici "esiste".
var eventi = { nav: 0, req: 0, alarm: 0, comando: 0 };
try { chrome.commands.onCommand.addListener(function () { eventi.comando++; }); } catch (e) {}
try { chrome.webNavigation.onCommitted.addListener(function () { eventi.nav++; }); } catch (e) {}
try { chrome.webRequest.onBeforeRequest.addListener(function () { eventi.req++; }, { urls: ['<all_urls>'] }); } catch (e) {}
try { chrome.alarms.onAlarm.addListener(function () { eventi.alarm++; }); } catch (e) {}

function attesa(ms) { return new Promise(function (r) { setTimeout(r, ms); }); }
function entro(p, ms) {
  return Promise.race([p, attesa(ms).then(function () { throw new Error('nessuna risposta'); })]);
}
function origine(m) { return new URL(m.tab.url).origin; }

var prove = {
  'storage.local': async function () {
    var r = await chrome.storage.local.get('visite');
    await chrome.storage.local.set({ visite: (r.visite || 0) + 1 });
    return (await chrome.storage.local.get('visite')).visite > 0;
  },
  'storage.session': async function () {
    await chrome.storage.session.set({ a: 1 });
    return (await chrome.storage.session.get('a')).a === 1;
  },
  'storage.sync': async function () {
    await chrome.storage.sync.set({ a: 1 });
    return (await chrome.storage.sync.get('a')).a === 1;
  },
  'i18n': async function () { return chrome.i18n.getMessage('nome') === 'Sonda'; },
  'tabs.query': async function (m) {
    var t = await chrome.tabs.query({});
    return t.some(function (x) { return x.id === m.tab.id; });
  },
  'tabs.query (scheda attiva)': async function (m) {
    var t = await chrome.tabs.query({ active: true, currentWindow: true });
    return t.length === 1 && t[0].id === m.tab.id;
  },
  'tabs.sendMessage': async function (m) {
    return await chrome.tabs.sendMessage(m.tab.id, { t: 'eco' }) === 'eco';
  },
  'tabs.create': async function () {
    var t = await chrome.tabs.create({ url: 'popup.html', active: false });
    await attesa(400);
    var c = await chrome.tabs.query({});
    var ok = c.some(function (x) { return x.id === t.id; });
    await chrome.tabs.remove(t.id);
    return ok;
  },
  'windows.getAll': async function () { return (await chrome.windows.getAll()).length > 0; },
  'scripting.executeScript': async function (m) {
    var r = await chrome.scripting.executeScript({
      target: { tabId: m.tab.id }, func: function () { return document.title; }
    });
    return typeof r[0].result === 'string';
  },
  'scripting.insertCSS': async function (m) {
    await chrome.scripting.insertCSS({ target: { tabId: m.tab.id }, css: 'html{--sonda:1}' });
    var r = await chrome.scripting.executeScript({
      target: { tabId: m.tab.id },
      func: function () { return getComputedStyle(document.documentElement).getPropertyValue('--sonda'); }
    });
    return String(r[0].result).trim() === '1';
  },
  'declarativeNetRequest': async function (m) {
    await chrome.declarativeNetRequest.updateDynamicRules({
      removeRuleIds: [1],
      addRules: [{ id: 1, action: { type: 'block' }, condition: { urlFilter: 'bloccami-dnr' } }]
    });
    var r = await chrome.scripting.executeScript({
      target: { tabId: m.tab.id },
      func: async function () {
        var prova = function (u) {
          return fetch(u).then(function () { return 'passata'; }, function () { return 'bloccata'; });
        };
        return await prova('/page1.html') + ' ' + await prova('/page1.html?bloccami-dnr');
      }
    });
    return r[0].result === 'passata bloccata';
  },
  'webRequest (lettura)': async function () { return eventi.req > 0; },
  'webNavigation': async function () { return eventi.nav > 0; },
  'cookies': async function (m) {
    var u = origine(m) + '/';
    await chrome.cookies.set({ url: u, name: 'sonda', value: '1' });
    return (await chrome.cookies.get({ url: u, name: 'sonda' })).value === '1';
  },
  'alarms': async function () {
    await chrome.alarms.create('a', { when: Date.now() + 200 });
    await attesa(1500);
    return eventi.alarm > 0;
  },
  'contextMenus (registrazione)': async function () {
    return new Promise(function (ok) {
      chrome.contextMenus.create({ id: 'p' + Date.now(), title: 'Prova', contexts: ['all'] },
        function () { ok(!chrome.runtime.lastError); });
    });
  },
  'action.setBadgeText': async function () {
    await chrome.action.setBadgeText({ text: '3' });
    return (await chrome.action.getBadgeText({})) === '3';
  },
  'commands (elenco)': async function () {
    var c = await chrome.commands.getAll();
    return c.some(function (x) { return x.name === 'prova' && !!x.shortcut; });
  },
  'notifications': async function () {
    var id = await chrome.notifications.create({
      type: 'basic', title: 'Prova', message: 'Prova',
      iconUrl: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='
    });
    var n = await chrome.notifications.getAll();
    await chrome.notifications.clear(id);
    return !!n[id];
  },
  'history': async function () {
    return Array.isArray(await chrome.history.search({ text: '', maxResults: 5 }));
  },
  'bookmarks': async function () { return (await chrome.bookmarks.getTree()).length > 0; },
  'downloads': async function () { return Array.isArray(await chrome.downloads.search({ limit: 1 })); },
  'idle': async function () { return typeof (await chrome.idle.queryState(60)) === 'string'; },
  'management.getSelf': async function () { return (await chrome.management.getSelf()).name.length > 0; },
  'identity.getRedirectURL': async function () {
    return chrome.identity.getRedirectURL().indexOf('https://') === 0;
  },
  'offscreen': async function () {
    await chrome.offscreen.createDocument({
      url: 'popup.html', reasons: ['DOM_PARSER'], justification: 'prova'
    });
    await chrome.offscreen.closeDocument();
    return true;
  },
  'windows.create': async function () {
    var w = await chrome.windows.create({ url: 'popup.html', focused: false });
    await chrome.windows.remove(w.id);
    return true;
  },
  'runtime.openOptionsPage': async function () {
    await chrome.runtime.openOptionsPage();
    return true;
  },
  'sidePanel.open': async function (m) {
    await chrome.sidePanel.open({ tabId: m.tab.id });
    return true;
  },
  'action.openPopup': async function () { await chrome.action.openPopup(); return true; }
};

chrome.runtime.onMessage.addListener(function (msg, mitt, rispondi) {
  if (msg.t === 'eventi') { rispondi(eventi); return; }
  if (msg.t !== 'prova') return;
  (async function () {
    var esito = {};
    for (var k in prove) {
      try {
        esito[k] = (await entro(prove[k](mitt), 4000)) === true ? 'ok' : 'risultato diverso';
      } catch (e) {
        esito[k] = 'no: ' + String(e && e.message || e).slice(0, 120);
      }
    }
    rispondi(esito);
  })();
  return true;
});
