//! Atualização A/B do /system (7j). Dois slots (a/b) com uma imagem EROFS cada; a partição misc
//! (4 KiB de texto, como a misc do Android) diz qual slot é o bom e qual tentar. O bootloader lê a
//! misc: slot em teste com tentativas sobrando -> boota ele (gasta uma); acabou -> volta p/ o bom.
//! O sistema confirma o slot novo (mark_good) quando sobe saudável.
//! Partições vêm do bootloader na linha do kernel: lange.slot=a lange.misc=DEV lange.sys_a=DEV lange.sys_b=DEV
//! Pacote = imagem EROFS + 64 bytes de assinatura ed25519 no fim, sobre o SHA-512 da imagem
//! (`openssl pkeyutl -sign -rawin` do digest; ver qemu/run.sh). Chave pública em /etc/lange/ota.pub (32 bytes).
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};

pub const TRIES: u32 = 3;
const MISC_SIZE: usize = 4096;
const EROFS_MAGIC: [u8; 4] = 0xE0F5E1E2u32.to_le_bytes(); // no offset 1024
const PUBKEY: &str = "/etc/lange/ota.pub";
const SIG: u64 = 64;

#[derive(Debug, PartialEq, Default)]
pub struct Misc { pub active: String, pub next: String, pub tries: u32, pub reboot: bool }

impl Misc {
    pub fn parse(t: &str) -> Misc {
        let mut m = Misc { active: "a".into(), ..Default::default() };
        for l in t.trim_end_matches('\0').lines() {
            match l.split_once('=') {
                Some(("active", v)) => m.active = v.into(),
                Some(("next", v)) => m.next = v.into(),
                Some(("tries", v)) => m.tries = v.parse().unwrap_or(0),
                Some(("reboot", v)) => m.reboot = v == "1",
                _ => {}
            }
        }
        m
    }
    pub fn format(&self) -> String {
        format!("active={}\nnext={}\ntries={}\nreboot={}\n", self.active, self.next, self.tries, self.reboot as u8)
    }
}

fn cmdline(k: &str) -> Option<String> {
    let c = fs::read_to_string("/proc/cmdline").ok()?;
    c.split_whitespace().find_map(|w| w.strip_prefix(k)?.strip_prefix('=')).map(String::from)
}

fn read_misc(dev: &str) -> std::io::Result<Misc> {
    let mut b = vec![0; MISC_SIZE];
    fs::File::open(dev)?.read_exact(&mut b)?;
    Ok(Misc::parse(&String::from_utf8_lossy(&b)))
}

fn write_misc(dev: &str, m: &Misc) -> std::io::Result<()> {
    let mut b = m.format().into_bytes();
    b.resize(MISC_SIZE, 0);
    let mut f = OpenOptions::new().write(true).open(dev)?;
    f.write_all(&b)?;
    f.sync_all()
}

fn other(s: &str) -> &'static str { if s == "a" { "b" } else { "a" } }

/// Init, boot saudável: confirma o slot em teste.
pub fn mark_good() -> Option<String> {
    let (slot, misc) = (cmdline("lange.slot")?, cmdline("lange.misc")?);
    let mut m = read_misc(&misc).ok()?;
    if m.next != slot { return None; }
    m.active = slot.clone();
    m.next.clear();
    m.tries = 0;
    write_misc(&misc, &m).ok()?;
    Some(slot)
}

/// Grava `src` (imagem EROFS) no slot inativo e marca p/ o próximo boot.
fn apply(src: &str) -> Result<String, String> {
    let slot = cmdline("lange.slot").ok_or("sem lange.slot (bootloader sem A/B)")?;
    let misc = cmdline("lange.misc").ok_or("sem lange.misc")?;
    let to = other(&slot);
    let dev = cmdline(&format!("lange.sys_{to}")).ok_or(format!("sem lange.sys_{to}"))?;
    let mut img = fs::File::open(src).map_err(|e| format!("{src}: {e}"))?;
    let len = img.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?.checked_sub(SIG).ok_or(format!("{src}: pequeno demais"))?;
    let key = fs::read(PUBKEY).map_err(|e| format!("{PUBKEY}: {e}"))?;
    let mut sig = [0u8; SIG as usize];
    img.seek(SeekFrom::Start(len)).and_then(|_| img.read_exact(&mut sig)).map_err(|e| format!("{src}: {e}"))?;
    let mut head = [0u8; 1028];
    img.seek(SeekFrom::Start(0)).and_then(|_| img.read_exact(&mut head)).map_err(|e| format!("{src}: {e}"))?;
    if head[1024..] != EROFS_MAGIC { return Err(format!("{src}: não é imagem EROFS")); }
    let mut out = OpenOptions::new().read(true).write(true).open(&dev).map_err(|e| format!("{dev}: {e}"))?;
    let cap = out.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    if len > cap { return Err(format!("imagem ({len} bytes) maior que o slot {to} ({cap})")); }
    img.seek(SeekFrom::Start(0)).and_then(|_| out.seek(SeekFrom::Start(0))).map_err(|e| e.to_string())?;
    std::io::copy(&mut (&mut img).take(len), &mut out).and_then(|_| out.sync_all()).map_err(|e| format!("{dev}: {e}"))?;
    // assinatura conferida no que ficou gravado no slot (relido do disco): trocar o pacote no meio não passa.
    // Falhou = slot inativo com lixo, mas a misc não aponta p/ ele.
    verify(&mut out, len, &sig, &key).map_err(|e| format!("{src}: {e}"))?;
    let mut m = read_misc(&misc).map_err(|e| format!("{misc}: {e}"))?;
    m.next = to.into();
    m.tries = TRIES;
    m.reboot = true;
    write_misc(&misc, &m).map_err(|e| format!("{misc}: {e}"))?;
    Ok(to.into())
}

/// Confere `sig` sobre o SHA-512 dos `len` bytes iniciais de `f`.
fn verify(f: &mut fs::File, len: u64, sig: &[u8; SIG as usize], key: &[u8]) -> Result<(), String> {
    use sha2::{Digest, Sha512};
    let key = ed25519_dalek::VerifyingKey::from_bytes(key.try_into().map_err(|_| "chave pública inválida")?).map_err(|_| "chave pública inválida")?;
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut h = Sha512::new();
    std::io::copy(&mut f.take(len), &mut h).map_err(|e| e.to_string())?;
    key.verify_strict(&h.finalize(), &ed25519_dalek::Signature::from_bytes(sig)).map_err(|_| "assinatura inválida".into())
}

/// `lange-update apply IMG | status`
pub fn main(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("apply") if args.len() == 2 => match apply(&args[1]) {
            Ok(to) => {
                println!("[ota] slot {to} gravado; reiniciando");
                unsafe { super::kill(1, super::SIGINT) }; // init reinicia
                0
            }
            Err(e) => { eprintln!("[ota] erro: {e}"); 1 }
        },
        Some("status") => {
            let slot = cmdline("lange.slot").unwrap_or_default();
            match cmdline("lange.misc").map(|d| read_misc(&d)) {
                Some(Ok(m)) => { println!("slot={slot} {}", m.format().replace('\n', " ").trim()); 0 }
                _ => { eprintln!("[ota] sem misc"); 1 }
            }
        }
        _ => { eprintln!("uso: lange-update apply IMG_EROFS | status"); 2 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn misc() {
        let m = Misc { active: "a".into(), next: "b".into(), tries: 3, reboot: true };
        assert_eq!(Misc::parse(&(m.format() + "\0\0\0")), m);
        assert_eq!(Misc::parse(""), Misc { active: "a".into(), ..Default::default() });
        assert_eq!(other("a"), "b");
    }
    #[test]
    fn assinatura() {
        // vetor do openssl (mesmo fluxo do run.sh): pacote = "imagem-teste" + assinatura
        let hex = |h: &str| (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        let key = hex("cf7efa41da3c7039d3d0662e20abf5e6765c0044dc2d6b3a33432d14af7f2e31");
        let sig = hex("7283d89521f7109f65c1cb914b56da81f19ff8e677f1ce569166952c1a05b9501e6b70b4fac85cb5ad06028a195668bf9402456adf55a574fdbb24d8470e110e");
        let p = std::env::temp_dir().join(format!("ota-sig-{}", std::process::id()));
        let check = |img: &[u8]| {
            fs::write(&p, img).unwrap();
            verify(&mut fs::File::open(&p).unwrap(), img.len() as u64, sig.as_slice().try_into().unwrap(), &key)
        };
        assert_eq!(check(b"imagem-teste"), Ok(()));
        assert_eq!(check(b"imagem-teste!"), Err("assinatura inválida".into()));
        let _ = fs::remove_file(&p);
    }
}
