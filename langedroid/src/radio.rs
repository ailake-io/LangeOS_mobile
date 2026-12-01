//! Telefonia (7i). A imagem do Waydroid traz o RIL de referência do AOSP (libril + libreference-ril,
//! fala AT com um modem), sem rild: o nosso (android/rild) roda no container e conecta no modem pelo
//! socket /dev/radio/modem. No PC o modem é este arquivo (simulado: SIM, operadora, SMS e chamada
//! de teste via `langedroid ctl modem-sms|modem-call`). No aparelho: modem real (étapa 8).
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Mutex;
use std::{fs, thread};

const HOST_DIR: &str = "/run/langedroid/radio";
const RILD: &str = "/usr/lib/lange/rild";
const AID_RADIO: u32 = 1001;
const OVERLAY: &str = "/usr/lib/lange/LangeTelephony.apk";
const LIB: &str = "/vendor/lib64/libreference-ril.so";

/// Conexão do RIL + chamada em curso (número, estado +CLCC: 0 ativa, 4 tocando).
struct Modem { conn: Option<UnixStream>, call: Option<(String, u8)>, ring_seen: bool, sms_pending: bool }
static MODEM: Mutex<Modem> = Mutex::new(Modem { conn: None, call: None, ring_seen: false, sms_pending: false });

pub fn enabled() -> bool { fs::metadata(RILD).is_ok() }

/// Serviço + HAL + features de telefonia (cópias sobrepostas pelo prop_overrides).
pub fn rc(rc: &str) -> String {
    format!("{rc}\n# langedroid: RIL (telefonia)\nservice vendor.ril-daemon /dev/radio/rild {LIB} -s /dev/radio/modem\n    class main\n    user radio\n    group radio cache inet misc audio log readproc wakelock\n    capabilities BLOCK_SUSPEND NET_ADMIN NET_RAW\n    seclabel u:r:rild:s0\n")
}
pub fn manifest(m: &str) -> String {
    // formato fqname (igual ao resto do manifest do Waydroid)
    m.replacen("</manifest>", "    <hal format=\"hidl\">\n        <name>android.hardware.radio</name>\n        <transport>hwbinder</transport>\n        <fqname>@1.1::IRadio/slot1</fqname>\n        <fqname>@1.1::ISap/slot1</fqname>\n    </hal>\n</manifest>", 1)
}
pub fn features(p: &str) -> String {
    let f: String = ["", ".gsm", ".radio.access", ".data", ".calling", ".messaging", ".subscription"].iter()
        .map(|s| format!("    <feature name=\"android.hardware.telephony{s}\" />\n")).collect();
    p.replacen("</permissions>", &(f + "</permissions>"), 1)
}

/// framework-res do Waydroid desliga voz/SMS/dados (tablet) e o RIL nem procura o rádio: overlay
/// estático (android/telephony-overlay) em /vendor/overlay, vale desde o boot. A imagem não tem essa
/// pasta e o zygote só aceita overlay nas pastas oficiais: /vendor vira tmpfs com bind de cada item
/// original + overlay/. Roda antes dos binds de arquivos (que caem em cima disto).
/// ponytail: sem overlayfs no kernel; com CONFIG_OVERLAY_FS isto vira um mount só.
pub fn vendor_overlay(root: &str) -> std::io::Result<()> {
    use std::os::unix::fs::symlink;
    let vendor = format!("{root}/vendor");
    if fs::metadata(OVERLAY).is_err() || fs::metadata(format!("{vendor}/overlay")).is_ok() { return Ok(()); }
    let lower = "/run/langedroid/vendor-lower";
    fs::create_dir_all(lower)?;
    super::mnt(&vendor, lower, "", super::MS_BIND | super::MS_REC, "")?;
    super::mnt("tmpfs", &vendor, "tmpfs", super::MS_NOSUID, "mode=0755")?;
    for e in fs::read_dir(lower)?.flatten() {
        let (src, dst) = (e.path(), format!("{vendor}/{}", e.file_name().to_string_lossy()));
        let ft = e.file_type()?;
        if ft.is_symlink() { symlink(fs::read_link(&src)?, &dst)?; continue; }
        if ft.is_dir() { fs::create_dir(&dst)?; } else { fs::write(&dst, "")?; }
        super::mnt(&src.to_string_lossy(), &dst, "", super::MS_BIND | super::MS_REC, "")?;
    }
    fs::create_dir(format!("{vendor}/overlay"))?;
    fs::copy(OVERLAY, format!("{vendor}/overlay/LangeTelephony.apk"))?;
    Ok(())
}

/// Antes do pivot_root: pasta do host (rild + socket do modem) em /dev/radio do container.
pub fn container_mounts(root: &str) -> std::io::Result<()> {
    let t = format!("{root}/dev/radio");
    fs::create_dir(&t)?;
    super::mnt(HOST_DIR, &t, "", super::MS_BIND, "")
}

/// No host, antes do container: copia o rild e abre o socket do modem.
pub fn start() -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(HOST_DIR)?;
    fs::copy(RILD, format!("{HOST_DIR}/rild"))?;
    let sock = format!("{HOST_DIR}/modem");
    let _ = fs::remove_file(&sock);
    let l = UnixListener::bind(&sock)?;
    // só o rild (usuário radio, AID 1001) e root falam com o modem: app no container não finge ser o modem
    std::os::unix::fs::chown(&sock, Some(AID_RADIO), Some(AID_RADIO))?;
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o660))?;
    thread::spawn(move || for c in l.incoming().flatten() {
        eprintln!("[langedroid] modem: RIL conectado");
        let Ok(w) = c.try_clone() else { continue };
        MODEM.lock().unwrap().conn = Some(w);
        serve(c);
    });
    Ok(())
}

fn send(s: &str) -> Result<(), String> {
    let mut m = MODEM.lock().unwrap();
    m.conn.as_mut().ok_or("modem: RIL não conectado")?.write_all(s.as_bytes()).map_err(|e| e.to_string())
}

/// Lê comandos AT (terminam em \r; SMS enviado termina em ^Z) e responde.
fn serve(c: UnixStream) {
    let mut r = BufReader::new(c);
    let mut buf = vec![];
    loop {
        buf.clear();
        match r.read_until(b'\r', &mut buf) { Ok(0) | Err(_) => break, _ => {} }
        let cmd = String::from_utf8_lossy(&buf).trim().to_string();
        if cmd.is_empty() { continue; }
        let out = if cmd.starts_with("AT+CMGS=") {
            // envio de SMS: pede o PDU com "> " e lê até ^Z
            let _ = send("\r\n> ");
            buf.clear();
            if r.read_until(0x1a, &mut buf).is_err() { break; }
            eprintln!("[langedroid] modem: SMS enviado pelo Android");
            "+CMGS: 1\r\nOK".to_string()
        } else { answer(&cmd) };
        if send(&format!("\r\n{out}\r\n")).is_err() { break; }
    }
    eprintln!("[langedroid] modem: RIL desconectou");
    MODEM.lock().unwrap().conn = None;
}

/// Resposta a um comando AT (linhas + OK/ERROR).
fn answer(cmd: &str) -> String {
    let mut m = MODEM.lock().unwrap();
    let c = cmd.to_ascii_uppercase();
    let ok = |l: &str| format!("{l}\r\nOK");
    match c.as_str() {
        "AT+CPIN?" => ok("+CPIN: READY"),
        "AT+CFUN?" => ok("+CFUN: 1"),
        "AT+CSQ" => ok("+CSQ: 20,99"),
        "AT+CREG?" => ok("+CREG: 2,1,\"0001\",\"00000001\""),
        "AT+CGREG?" => ok("+CGREG: 2,1,\"0001\",\"00000001\""),
        "AT+CGSN" => ok("358240051111110"),
        "AT+CIMI" => ok("001010123456789"),
        "AT+CSMS=1" => ok("+CSMS: 1,1,1"),
        // sem CDMA nem multimodo (reference-ril pergunta)
        _ if c.starts_with("AT+CTEC") || c.starts_with("AT+WRMP") || c.starts_with("AT+CCSS") => "ERROR".into(),
        _ if c.contains("+COPS?") => ok("+COPS: 0,0,\"LangeNet\"\r\n+COPS: 0,1,\"Lange\"\r\n+COPS: 0,2,\"00101\""),
        // arquivo do SIM não existe (6A82): o Android usa os padrões
        _ if c.starts_with("AT+CRSM=") => ok("+CRSM: 106,130"),
        "AT+CLCC" => match m.call.clone() {
            Some((n, st)) => {
                if st == 4 && !m.ring_seen { m.ring_seen = true; eprintln!("[langedroid] modem: Android vê a chamada tocando"); }
                ok(&format!("+CLCC: 1,1,{st},0,0,\"{n}\",{}", if n.starts_with('+') { 145 } else { 129 }))
            }
            None => "OK".into(),
        },
        "ATA" => match &mut m.call {
            Some(call) => { call.1 = 0; eprintln!("[langedroid] modem: chamada atendida"); "OK".into() }
            None => "ERROR".into(),
        },
        _ if c == "ATH" || c.starts_with("AT+CHLD=1") || c == "AT+CHLD=0" => {
            if m.call.take().is_some() { eprintln!("[langedroid] modem: chamada encerrada"); }
            "OK".into()
        }
        // número não vai p/ o log
        _ if c.starts_with("ATD") => { eprintln!("[langedroid] modem: Android ligou p/ um número"); "OK".into() }
        "AT+CNMA=1" if m.sms_pending => { m.sms_pending = false; eprintln!("[langedroid] modem: SMS entregue ao Android"); "OK".into() }
        _ => "OK".into(),
    }
}

/// `NUM` (dígitos, + opcional): chamada chegando.
pub fn call(num: &str) -> Result<(), String> {
    if !valid_num(num) { return Err("número inválido".into()); }
    { let mut m = MODEM.lock().unwrap(); m.call = Some((num.into(), 4)); m.ring_seen = false; }
    send("\r\nRING\r\n")
}

/// `NUM TEXTO`: SMS chegando.
pub fn sms(arg: &str) -> Result<(), String> {
    let (num, text) = arg.split_once(' ').ok_or("uso: NUM TEXTO")?;
    if !valid_num(num) { return Err("número inválido".into()); }
    let p = pdu(num, text)?;
    MODEM.lock().unwrap().sms_pending = true;
    send(&format!("\r\n+CMT: ,{}\r\n{p}\r\n", p.len() / 2 - 1)) // tamanho sem o SMSC ("00")
}

fn valid_num(n: &str) -> bool {
    let d = n.strip_prefix('+').unwrap_or(n);
    (1..=20).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit())
}

/// SMS-DELIVER em hex (sem SMSC, texto UCS-2, até 70 caracteres).
fn pdu(num: &str, text: &str) -> Result<String, String> {
    let ucs: Vec<u16> = text.encode_utf16().collect();
    if ucs.is_empty() || ucs.len() > 70 { return Err("texto: 1 a 70 caracteres".into()); }
    let digits = num.strip_prefix('+').unwrap_or(num);
    let mut sw: Vec<u8> = digits.bytes().collect();
    if sw.len() % 2 == 1 { sw.push(b'F'); }
    let oa: String = sw.chunks(2).map(|p| format!("{}{}", p[1] as char, p[0] as char)).collect();
    let toa = if num.starts_with('+') { "91" } else { "81" };
    let ud: String = ucs.iter().map(|u| format!("{u:04X}")).collect();
    // 00 SMSC | 04 deliver | OA | PID 00 | DCS 08 (UCS-2) | data fixa | UDL | UD
    Ok(format!("0004{:02X}{toa}{oa}0008{}{:02X}{ud}", digits.len(), "62113001000000", ucs.len() * 2))
}

#[cfg(test)]
mod tests {
    #[test]
    fn pdu() {
        assert_eq!(super::pdu("+5511987", "Oi").unwrap(), "00040791551189F700086211300100000004004F0069");
        assert!(super::pdu("1", "").is_err());
        assert!(!super::valid_num("12a"));
        assert!(super::manifest("<manifest>\n</manifest>").contains("@1.1::IRadio/slot1"));
    }
}
