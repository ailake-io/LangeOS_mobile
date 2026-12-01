# Estratégia de Desenvolvimento — LangeOS

Revisão do Blueprint e plano prático. Data: 2026-11-26.

## 1. Riscos no Blueprint (corrigir expectativa cedo)

| Item | Problema | Ajuste |
|---|---|---|
| Play Integrity "green" (§4B.3) | Expor `ro.boot.verifiedbootstate=green` **não** passa no Play Integrity. A integridade DEVICE/STRONG usa atestado de chave em hardware + lista de aparelhos certificados pelo Google. OS custom não passa; apps de banco que exigem isso não vão rodar. | Tratar como limitação conhecida. Mirar em BASIC integrity + microG. |
| GMS/OpenGApps (§4B.2) | Distribuir GMS pré-instalado exige licença Google (certificação). OpenGApps está parado. | Padrão: microG. GMS só instalado pelo usuário (como faz Waydroid). |
| libhybris (Fase 2) | Funciona, mas cada aparelho = meses de port. | Começar só com aparelhos de **kernel mainline** (postmarketOS). libhybris depois. |
| "Tudo do zero" | Compositor, container e HAL do zero = anos. | Reusar: **Smithay** (compositor Wayland em Rust), **Waydroid/LXC** (container Android), **PipeWire**. Diferencial nosso fica no que é novo. |
| 220 MB no boot (§5A) | Viável, mas só medindo. | Orçamento de RAM medido em CI a cada fase. |
| Input do host no container | O ueventd do Android criava `/dev/input/event*` a partir do `/sys` do host: o container lia o touchscreen direto (toque duplicado). | Resolvido: `/dev/input` do container é tmpfs read-only só com os FIFOs do Waydroid. |
| SELinux do container (§6.1) | A política SELinux é global no kernel: carregar a sepolicy do Android (necessária p/ `servicemanager`/`apexd`) vale também p/ o host. Hoje: permissivo. | Antes do modo enforcing: política unificada host + container (domínios do LangeOS + sepolicy Android), carregada pelo `lange-init`. |
| 32-bit (§5) | Núcleos ARMv9 não executam AArch32; zygote32 gasta RAM residente. | Android **64-bit only** por padrão (`langedroid`); `--allow-32bit` + `CONFIG_COMPAT` p/ apps legados. |
| Freezer "libera a RAM" (§5A) | `cgroup freezer` só para a CPU; a RAM continua ocupada. | Freeze + `memory.reclaim` (páginas vão p/ zram). Implementado no `langedroid`. |

## 2. Princípios

1. **QEMU primeiro, sempre.** Todo componente roda e é testado no QEMU aarch64 antes de hardware real. Rápido, reproduzível, automatizável.
2. **Fatia vertical, não camadas completas.** Boot → init → container → tela, mínimo de cada, funcionando junto. Depois aprofunda.
3. **Reusar onde não somos diferentes; escrever onde somos.** Diferenciais: `lange-init` + perfis de hardware, orquestrador LangeDroid com freezer, proxy de permissões, firewall eBPF.
4. **Um aparelho real por vez.** Primeiro alvo: aparelho com mainline bom (ex: PinePhone / Pixel 3a via postmarketOS).

## 3. Ordem revisada

| # | Etapa | Entregável verificável | Status |
|---|---|---|---|
| 1 | `lange-init` (PID 1, supervisor, perfis) | testes + boot QEMU | ✅ |
| 2 | Kernel LTS próprio enxuto (binder, memfd, psi, cgroups, hardening) | boot QEMU com `kernel/build.sh` | ✅ 6.18.65, Image 6.8 MB |
| 3 | init: shutdown/reboot por sinal, cgroup v2 por serviço, log | `poweroff` limpo no QEMU (`qemu/test-boot.sh`) | ✅ sinais + cgroup v2 (`memory_max`) + log em `/data` |
| 4 | Rootfs EROFS read-only + ZRAM no boot | boot de EROFS, `zram0` ativo | ✅ `/system` EROFS lz4 ro, `/data` ext4, zram = ½ RAM |
| 5 | Orquestrador LangeDroid (Rust): namespaces + cgroup freezer, sem Android ainda | congela/descongela container de teste, mede RAM | ✅ `langedroid`; ocioso 9.2 MB → 0.3 MB |
| 6 | Android real no container (imagem Waydroid/LineageOS 20) | app Android abre no QEMU | ✅ boot completo em ~2,5 min; Launcher na tela (QEMU `GPU=virgl`) |
| 7 | Compositor Smithay + launcher mínima (virtio-gpu) | janela nativa + janela Android na tela | ✅ `lange-compositor` sem root: launcher nativa (grade com ícones reais, páginas, recentes, ◁ ○ □), tela de bloqueio com PIN, painel rápido (notificações, brilho, volume, Bloquear), barra de status (rede, bateria, hora), teclado virtual, internet, toque e multitouch. Pendente p/ hardware real: desempenho (composição por GPU; hoje ~260 ms/quadro sob TCG), Wi-Fi |
| 7b | Ver no PC: `ARCH=x86_64` (KVM, ~20 s até o Android), `VNC=n` (mouse = toque), GPU virgl padrão | usar a interface no PC antes do celular | ✅ |
| 7c | Google Play opcional (`GAPPS=1`: imagem GAPPS do Waydroid; o usuário baixa) | Play Store na launcher | ✅ falta login + registro do aparelho |
| 7d | Áudio: ALSA direto (HAL do Waydroid aponta p/ `hw:0`, sem PulseAudio); QEMU Intel HDA | bipe do volume sai no WAV do QEMU | ✅ x86 + ARM |
| 7e | Configurações nativas do LangeOS (brilho, volume, PIN, rede, sobre) | app nativo no QEMU | ✅ rede só mostra o estado (escolher Wi-Fi vem na 7f) |
| 7f | Wi-Fi (`mac80211_hwsim` no QEMU, wpa_supplicant, ponte p/ o Android) | conectar numa rede simulada | ✅ x86: senha no teclado da tela, Android pega IP por DHCP (placa vira eth1). ARM e símbolos no teclado pendentes |
| 7g | Energia: bateria (`power_supply`), suspensão, tela apaga | teste com bateria simulada | ✅ x86: bateria `test_power` na barra, tela apaga+bloqueia após `SCREEN_OFF` s, toque acende; suspensão real (`/sys/power/state`) fica p/ o aparelho (fonte de despertar) |
| 7h | Sensores (rotação, proximidade) e vibração: HAL Rust no lugar dos stubs | eventos simulados chegam ao Android | vibração ✅ (HAL do Waydroid → sysfs falso do langedroid → motor do host); sensores adiados p/ étapa 8: o serviço do Waydroid é só stub (não carrega módulo legado; testado) e a imagem não traz sensors@1.0-impl → serviço HIDL/AIDL próprio |
| 7i | Telefonia: modem via RIL do aparelho; no PC só modem simulado | chamada/SMS simulados | ✅ x86: rild próprio (NDK) + libreference-ril da imagem; modem AT simulado no langedroid; overlay liga voz/SMS/dados; SMS e chamada chegam; tela de chamada (atender/recusar/encerrar) e aviso de SMS no shell. Modem real: étapa 8 |
| 7j | Atualização OTA A/B do `/system` EROFS | atualizar e voltar no QEMU | ✅ x86: slots a/b (EROFS) + misc; `lange-update apply`; init confirma após 15 s; bootloader (run.sh no PC) volta após 3 boots falhos; pacote assinado (ed25519, conferido no slot gravado); slot só confirmado sem serviço morto por sinal. ARM: OTA e boot ✅. Bootloader real: étapa 8 |
| — | Pendência ARM (QEMU aarch64) | — | ❌ desde o kernel ARM recompilado (01/12): system_server cai em loop, PackageManager recusa todas as APKs do sistema ("resources.arsc ... aligned"); x86 ok, APKs íntegras, independe de config 7f–7h, audit e /data. Investigar antes da étapa 8 |
| 8 | Primeiro aparelho físico | boot no hardware | |
| 9 | Proxy de permissões, firewall eBPF, AVB | — | |
| 10 | Integração com a distro Langeos desktop (`docs/INTEGRACAO-DESKTOP.md`) | pareamento + clipboard + notificações | planejado |

Rust dentro do kernel (§2 Camada 1) adiado: precisa `bindgen` + versão Rust casada com o kernel; nenhum driver nosso precisa disso ainda.

## 4. Processo

- Repositório: github.com/ailake-io/LangeOS_mobile (privado).
- `qemu/test-boot.sh`: teste de boot automatizado (rodar antes de fechar qualquer etapa).
- Cada etapa só fecha com entregável verificável da tabela.
