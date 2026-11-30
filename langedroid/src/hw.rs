//! Vibração do Android (7h). O HAL do Waydroid escreve em /sys/class/leds/vibrator/{duration,activate}
//! (gatilho transient de LED). No container essa pasta é um tmpfs nosso; o daemon lê e repassa ao
//! motor do aparelho (LED vibrator do host, se existir).
//! ponytail: sensores ficam no stub do Waydroid; reais pedem serviço HIDL próprio (NDK + AOSP).
use super::{mnt, MS_NOEXEC, MS_NOSUID};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::{fs, thread, time::Duration};

const AID_SYSTEM: u32 = 1000;

/// Montagens no container (antes do pivot_root). /sys/class/leds só existe com CONFIG_LEDS_CLASS.
pub fn container_mounts(root: &str) -> std::io::Result<()> {
    let leds = format!("{root}/sys/class/leds");
    if fs::metadata(&leds).is_err() { return Ok(()); }
    mnt("tmpfs", &leds, "tmpfs", MS_NOSUID | MS_NOEXEC, "mode=0755")?;
    let v = format!("{leds}/vibrator");
    fs::create_dir(&v)?;
    for f in ["activate", "duration", "state"] {
        let p = format!("{v}/{f}");
        fs::write(&p, "0\n")?;
        std::os::unix::fs::chown(&p, Some(AID_SYSTEM), Some(AID_SYSTEM))?; // HAL roda como system
        fs::set_permissions(&p, fs::Permissions::from_mode(0o664))?;
    }
    Ok(())
}

/// Abre caminho do container sem seguir symlink no fim (O_NOFOLLOW) e confere que é arquivo comum.
/// Pelo /proc/PID/root um symlink absoluto criado no container apontaria p/ o host: por isso abre
/// uma vez só, no início, e daí em diante usa o fd (trocar o arquivo depois não afeta).
fn open_in(path: &str) -> Option<fs::File> {
    const O_NOFOLLOW: i32 = 0o400000;
    let f = fs::OpenOptions::new().read(true).write(true).custom_flags(O_NOFOLLOW).open(path).ok()?;
    f.metadata().ok()?.file_type().is_file().then_some(f)
}

/// Thread do container `pid`: repassa vibração. Sai quando o container morre.
pub fn spawn(pid: u32) {
    use std::os::unix::fs::FileExt;
    thread::spawn(move || {
        let v = format!("/proc/{pid}/root/sys/class/leds/vibrator");
        let mut vib = None;
        // HAL escreve duration e liga (activate=1); vibração curta desliga antes da próxima leitura:
        // cada escrita no duration (mtime muda) = uma vibração
        let mut last = None;
        for tick in 0u64.. {
            if fs::metadata(format!("/proc/{pid}")).is_err() { return; }
            // até ~10 s do início (antes de rodar código do Android): depois não abre mais por caminho
            if vib.is_none() && tick < 200 { vib = open_in(&format!("{v}/activate")).zip(open_in(&format!("{v}/duration"))); }
            if let Some((_act, dur)) = &vib {
                let read = |f: &fs::File| { let mut b = [0u8; 16]; let n = f.read_at(&mut b, 0).unwrap_or(0); String::from_utf8_lossy(&b[..n]).trim().to_string() };
                let m = dur.metadata().and_then(|m| m.modified()).ok();
                if last.is_some() && m != last {
                    let ms: u32 = read(dur).parse().unwrap_or(0).min(10_000);
                    eprintln!("[langedroid] vibrar {ms} ms");
                    // motor de verdade (aparelho com LED vibrator no kernel)
                    let _ = fs::write("/sys/class/leds/vibrator/duration", ms.to_string()).and_then(|_| fs::write("/sys/class/leds/vibrator/activate", "1"));
                }
                last = m;
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
}
