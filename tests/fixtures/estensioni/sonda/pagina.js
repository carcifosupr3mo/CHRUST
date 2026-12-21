document.documentElement.setAttribute('data-sonda', 'attiva');
chrome.runtime.onMessage.addListener(function (m, s, rispondi) { rispondi(m.t); });
document.addEventListener('sonda-eventi', function () {
  chrome.runtime.sendMessage({ t: 'eventi' }, function (r) {
    document.documentElement.setAttribute('data-eventi', JSON.stringify(r));
  });
});
if (location.search.indexOf('sonda=1') >= 0) {
  chrome.runtime.sendMessage({ t: 'prova' }, function (r) {
    var e = chrome.runtime.lastError;
    document.documentElement.setAttribute('data-esito',
      JSON.stringify(r || { errore: String(e && e.message) }));
  });
}
