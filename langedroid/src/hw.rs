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

/// Sensores (7h): módulo legado android/sensors em /vendor/lib64/hw; valores em /dev/lange-sensors.
pub const SENSORS_SO: &str = "/usr/lib/lange/sensors.so";
const SENSORS_DIR: &str = "/run/langedroid/sensors";

/// Arquivos nossos dentro do /vendor (somente leitura na imagem): overlay de telefonia e módulo de
/// sensores. O zygote só aceita overlay nas pastas oficiais e a libhardware só procura módulo em
/// lib64/hw: /vendor vira tmpfs que espelha o original (bind de cada item) e ganha pastas reais só no
/// caminho dos arquivos novos. Roda antes dos binds de arquivos (que caem em cima disto).
/// ponytail: sem overlayfs no kernel; com CONFIG_OVERLAY_FS isto vira um mount só.
pub fn vendor_overlay(root: &str, adds: &[(&str, &str)]) -> std::io::Result<()> {
    let adds: Vec<(&str, &str)> = adds.iter().copied().filter(|(_, src)| fs::metadata(src).is_ok()).collect();
    let vendor = format!("{root}/vendor");
    if adds.is_empty() || fs::metadata(format!("{vendor}/.lange")).is_ok() { return Ok(()); }
    let lower = "/run/langedroid/vendor-lower";
    fs::create_dir_all(lower)?;
    mnt(&vendor, lower, "", super::MS_BIND | super::MS_REC, "")?;
    mnt("tmpfs", &vendor, "tmpfs", MS_NOSUID, "mode=0755")?;
    mirror(std::path::Path::new(lower), &vendor, &adds)?;
    fs::write(format!("{vendor}/.lange"), "")
}

/// Espelha `lower` em `dst` (pasta real): item no caminho de um arquivo novo vira pasta real
/// (recursivo); o resto é bind do original.
fn mirror(lower: &std::path::Path, dst: &str, adds: &[(&str, &str)]) -> std::io::Result<()> {
    use std::os::unix::fs::symlink;
    let mut subdirs: Vec<&str> = vec![];
    for (rel, src) in adds {
        match rel.split_once('/') {
            Some((d, _)) => if !subdirs.contains(&d) { subdirs.push(d) },
            None => { fs::copy(src, format!("{dst}/{rel}"))?; fs::set_permissions(format!("{dst}/{rel}"), fs::Permissions::from_mode(0o644))?; }
        }
    }
    let entries: Vec<_> = fs::read_dir(lower).map(|r| r.flatten().collect()).unwrap_or_default();
    for e in &entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let (src, to) = (e.path(), format!("{dst}/{name}"));
        let ft = e.file_type()?;
        if ft.is_symlink() { symlink(fs::read_link(&src)?, &to)?; continue; }
        if ft.is_dir() { fs::create_dir(&to)?; } else { fs::write(&to, "")?; }
        if ft.is_dir() && subdirs.contains(&name.as_str()) { continue; }
        mnt(&src.to_string_lossy(), &to, "", super::MS_BIND | super::MS_REC, "")?;
    }
    for d in subdirs {
        let to = format!("{dst}/{d}");
        if !entries.iter().any(|e| e.file_name().to_string_lossy() == d) { fs::create_dir(&to)?; }
        let sub: Vec<(&str, &str)> = adds.iter().filter_map(|(r, s)| r.strip_prefix(d)?.strip_prefix('/').map(|r| (r, *s))).collect();
        mirror(&lower.join(d), &to, &sub)?;
    }
    Ok(())
}

/// Pasta do host com os valores dos sensores em /dev/lange-sensors do container (antes do pivot_root).
pub fn sensor_mounts(root: &str) -> std::io::Result<()> {
    if fs::metadata(SENSORS_SO).is_err() { return Ok(()); }
    fs::create_dir_all(SENSORS_DIR)?;
    if fs::metadata(format!("{SENSORS_DIR}/accel")).is_err() { set_accel("0 9.81 0")?; }
    let t = format!("{root}/dev/lange-sensors");
    fs::create_dir(&t)?;
    mnt(SENSORS_DIR, &t, "", super::MS_BIND, "")?;
    // só leitura no container: app não finge ser o sensor
    mnt("", &t, "", super::MS_BIND | super::MS_REMOUNT | super::MS_RDONLY, "")
}

/// "X Y Z" em m/s² (troca atômica: o HAL nunca lê pela metade). No aparelho: vem do IIO (étapa 8).
pub fn set_accel(v: &str) -> std::io::Result<()> {
    let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).filter(|x: &f32| x.is_finite() && x.abs() <= 39.2).collect();
    if n.len() != 3 || v.split_whitespace().count() != 3 { return Err(std::io::Error::other("uso: X Y Z (m/s², |v| <= 39.2)")); }
    let tmp = format!("{SENSORS_DIR}/.accel");
    fs::write(&tmp, format!("{} {} {}\n", n[0], n[1], n[2]))?;
    fs::rename(&tmp, format!("{SENSORS_DIR}/accel"))
}
