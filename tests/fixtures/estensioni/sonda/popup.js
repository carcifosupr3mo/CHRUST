chrome.storage.local.get('visite').then(function (r) {
  document.getElementById('t').textContent = 'Visite contate: ' + (r.visite || 0);
  document.title = 'Sonda pronta';
});
