//! Wi-Fi (7f). O Android do Waydroid não tem pilha Wi-Fi (sem wpa_supplicant/HAL): o LangeOS conecta
//! e o Android só vê uma placa ethernet. A placa wlan0 vira `eth1` (EthernetService do Android pega
//! eth\d e faz o DHCP), o rádio (phy) vai p/ o net ns do container e o wpa_supplicant roda lá dentro.
//! O shell conversa com o wpa_supplicant pelo socket de controle (protocolo texto do wpa_ctrl).
use std::{fs, os::unix::fs::OpenOptionsExt, os::unix::net::UnixDatagram, path::Path, process::Command, time::Duration};

pub const IFACE: &str = "eth1";
const CONF: &str = "/data/lange/wifi.conf";
const CTRL: &str = "/run/wpa";

fn run(bin: &str, args: &[&str]) -> Result<(), String> {
    let o = Command::new(bin).args(args).output().map_err(|e| format!("{bin}: {e}"))?;
    if o.status.success() { Ok(()) } else { Err(format!("{bin} {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim())) }
}

/// Rádio -> container (pid = init do container) + wpa_supplicant no net ns dele.
pub fn give(pid: u32) -> Result<(), String> {
    // container novo (reinício): a placa já foi renomeada e voltou p/ o host quando o ns antigo morreu
    let dev = ["wlan0", IFACE].into_iter().find(|d| Path::new(&format!("/sys/class/net/{d}/phy80211")).exists()).ok_or("sem placa Wi-Fi")?;
    let phy = fs::read_to_string(format!("/sys/class/net/{dev}/phy80211/name")).map_err(|e| e.to_string())?;
    if dev != IFACE { run("/bin/busybox", &["ip", "link", "set", dev, "name", IFACE])?; }
    run("/usr/sbin/iw", &["phy", phy.trim(), "set", "netns", &pid.to_string()])?;
    if !Path::new(CONF).exists() {
        fs::create_dir_all("/data/lange").map_err(|e| e.to_string())?;
        // senhas ficam aqui: só root lê
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(CONF)
            .and_then(|mut f| std::io::Write::write_all(&mut f, format!("ctrl_interface={CTRL}\nupdate_config=1\n").as_bytes()))
            .map_err(|e| format!("{CONF}: {e}"))?;
    }
    let _ = run("/bin/busybox", &["killall", "wpa_supplicant"]); // de um container anterior
    let _ = fs::remove_file(format!("{CTRL}/{IFACE}"));
    run("/bin/busybox", &["nsenter", "-t", &pid.to_string(), "-n", "/sbin/wpa_supplicant", "-B", "-s", "-i", IFACE, "-c", CONF])
}

/// Um comando no socket de controle do wpa_supplicant.
fn ctrl(cmd: &str) -> Result<String, String> {
    let local = format!("{CTRL}/lange-{}", std::process::id());
    let _ = fs::remove_file(&local);
    let s = UnixDatagram::bind(&local).map_err(|e| e.to_string())?;
    let r = (|| {
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.connect(format!("{CTRL}/{IFACE}"))?;
        s.send(cmd.as_bytes())?;
        let mut buf = vec![0; 16384];
        let n = s.recv(&mut buf)?;
        Ok::<_, std::io::Error>(String::from_utf8_lossy(&buf[..n]).into_owned())
    })().map_err(|e| format!("wpa_supplicant: {e}"));
    let _ = fs::remove_file(&local);
    r
}

fn ctrl_ok(cmd: &str) -> Result<(), String> {
    let r = ctrl(cmd)?;
    if r.trim() == "OK" { Ok(()) } else { Err(format!("wpa_supplicant: {} -> {}", cmd.split(' ').next().unwrap_or(""), r.trim())) }
}

/// Estado + redes: "ESTADO\x1fSSID\x1fIP\x1essid\x1f1(senha)|0\x1e...". Pede um scan novo a cada chamada.
pub fn status() -> Result<String, String> {
    let _ = ctrl("SCAN"); // FAIL-BUSY = scan já rodando
    let st = ctrl("STATUS")?;
    let kv = |k: &str| st.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("").to_string();
    let mut out = format!("{}\x1f{}\x1f{}", kv("wpa_state"), kv("ssid"), kv("ip_address"));
    for n in parse_scan(&ctrl("SCAN_RESULTS")?) { out += &format!("\x1e{}\x1f{}", n.0, n.1 as u8); }
    Ok(out)
}

/// SCAN_RESULTS (bssid\tfreq\tsinal\tflags\tssid) -> [(ssid, tem senha)], mais forte primeiro, sem repetir.
fn parse_scan(r: &str) -> Vec<(String, bool)> {
    let mut v: Vec<(i32, String, bool)> = r.lines().skip(1).filter_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        let ssid = f.get(4)?.to_string();
        (!ssid.is_empty() && !ssid.contains(['\x1e', '\x1f'])).then(|| (f[2].parse().unwrap_or(-100), ssid, f[3].contains("WPA") || f[3].contains("WEP") || f[3].contains("SAE")))
    }).collect();
    v.sort_by_key(|n| -n.0);
    let mut seen = std::collections::HashSet::new();
    v.into_iter().filter(|n| seen.insert(n.1.clone())).map(|n| (n.1, n.2)).collect()
}

/// "SSID_HEX SENHA" (senha vazia = rede aberta). ponytail: uma rede salva só (troca a anterior).
pub fn connect(arg: &str) -> Result<(), String> {
    let (hex, psk) = arg.split_once(' ').unwrap_or((arg, ""));
    if hex.is_empty() || hex.len() > 64 || hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("ssid inválido".into()); }
    // WPA-PSK: 8 a 63 caracteres ASCII visíveis (vai entre aspas p/ o wpa_supplicant)
    if !psk.is_empty() && (!(8..=63).contains(&psk.len()) || !psk.bytes().all(|b| (0x20..0x7f).contains(&b))) { return Err("senha: 8 a 63 caracteres".into()); }
    ctrl_ok("REMOVE_NETWORK all")?;
    let id = ctrl("ADD_NETWORK")?.trim().to_string();
    if id.parse::<u32>().is_err() { return Err(format!("wpa_supplicant: ADD_NETWORK -> {id}")); }
    ctrl_ok(&format!("SET_NETWORK {id} ssid {hex}"))?;
    if psk.is_empty() { ctrl_ok(&format!("SET_NETWORK {id} key_mgmt NONE"))?; } else { ctrl_ok(&format!("SET_NETWORK {id} psk \"{psk}\""))?; }
    ctrl_ok(&format!("SELECT_NETWORK {id}"))?;
    ctrl_ok("SAVE_CONFIG")
}

#[cfg(test)]
mod tests {
    #[test]
    fn scan() {
        let r = "bssid / frequency / signal level / flags / ssid\n\
            02:00:00:00:01:00\t2437\t-30\t[WPA2-PSK-CCMP][ESS]\tLangeTeste\n\
            02:00:00:00:02:00\t2412\t-70\t[ESS]\tCafe\n\
            02:00:00:00:03:00\t2412\t-20\t[ESS]\t\n\
            02:00:00:00:04:00\t2412\t-80\t[WPA2-PSK-CCMP][ESS]\tLangeTeste\n";
        assert_eq!(super::parse_scan(r), vec![("LangeTeste".into(), true), ("Cafe".into(), false)]);
    }
    #[test]
    fn connect_rejects() {
        assert!(super::connect("zz senha1234").is_err());
        assert!(super::connect("4142 curta").is_err());
        assert!(super::connect("414 senha12345").is_err());
    }
}
