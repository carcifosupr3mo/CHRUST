// Manda a RustPass solo il comando e il dominio della scheda. Nulla torna indietro, tranne l'esito.
const NOT_REGISTERED = "RustPass non è registrato: esegui rustpass --install-browser";
const FAILED = "RustPass non ha risposto: riprova";

chrome.action.onClicked.addListener(async (tab) => {
  const message = { cmd: "show" };
  const url = URL.canParse(tab.url) ? new URL(tab.url) : null;
  if (url?.protocol === "https:") message.domain = url.hostname;
  let problem = "";
  try {
    const reply = await chrome.runtime.sendNativeMessage("com.rustpass.host", message);
    if (reply?.ok !== true) problem = reply?.error === "not_running" ? "Avvia RustPass" : FAILED;
  } catch {
    problem = NOT_REGISTERED;
  }
  chrome.action.setBadgeText({ text: problem && "!" });
  chrome.action.setTitle({ title: problem || "RustPass" });
});
