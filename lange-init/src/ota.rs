//! Atualização A/B do /system (7j). Dois slots (a/b) com uma imagem EROFS cada; a partição misc
//! (4 KiB de texto, como a misc do Android) diz qual slot é o bom e qual tentar. O bootloader lê a
//! misc: slot em teste com tentativas sobrando -> boota ele (gasta uma); acabou -> volta p/ o bom.
//! O sistema confirma o slot novo (mark_good) quando sobe saudável.
//! Partições vêm do bootloader na linha do kernel: lange.slot=a lange.misc=DEV lange.sys_a=DEV lange.sys_b=DEV
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};

pub const TRIES: u32 = 3;
const MISC_SIZE: usize = 4096;
const EROFS_MAGIC: [u8; 4] = 0xE0F5E1E2u32.to_le_bytes(); // no offset 1024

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
    let mut head = [0u8; 1028];
    img.read_exact(&mut head).map_err(|e| format!("{src}: {e}"))?;
    if head[1024..] != EROFS_MAGIC { return Err(format!("{src}: não é imagem EROFS")); }
    let len = img.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    let mut out = OpenOptions::new().write(true).open(&dev).map_err(|e| format!("{dev}: {e}"))?;
    let cap = out.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    if len > cap { return Err(format!("imagem ({len} bytes) maior que o slot {to} ({cap})")); }
    img.seek(SeekFrom::Start(0)).and_then(|_| out.seek(SeekFrom::Start(0))).map_err(|e| e.to_string())?;
    std::io::copy(&mut img, &mut out).and_then(|_| out.sync_all()).map_err(|e| format!("{dev}: {e}"))?;
    let mut m = read_misc(&misc).map_err(|e| format!("{misc}: {e}"))?;
    m.next = to.into();
    m.tries = TRIES;
    m.reboot = true;
    write_misc(&misc, &m).map_err(|e| format!("{misc}: {e}"))?;
    Ok(to.into())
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
}
