//! A quali reti e' collegato il PC, secondo Windows.

use windows::Win32::Networking::NetworkListManager::{
    INetworkListManager, NLM_ENUM_NETWORK_CONNECTED, NetworkListManager,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};

/// Identificativi delle reti collegate. Windows riconosce una rete dal suo router, quindi un'altra
/// rete con gli stessi indirizzi (192.168.1.x) ha un identificativo diverso.
/// Da chiamare fuori dal thread della finestra.
pub fn connected() -> Vec<String> {
    // SAFETY: inizializza COM su questo thread; se lo e' gia' la chiamata non fa danni.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: oggetti COM creati e usati su questo thread; i buffer vivono per la chiamata.
    unsafe {
        let Ok(manager) =
            CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL)
        else {
            return Vec::new();
        };
        let Ok(list) = manager.GetNetworks(NLM_ENUM_NETWORK_CONNECTED) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for _ in 0..32 {
            let mut item = [None];
            let mut n = 0u32;
            if list.Next(&mut item, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            if let Some(id) = item[0].take().and_then(|net| net.GetNetworkId().ok()) {
                out.push(format!("{id:?}"));
            }
        }
        out
    }
}
