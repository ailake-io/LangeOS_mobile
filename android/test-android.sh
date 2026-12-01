#!/usr/bin/env bash
# Boot LangeOS + container Android no QEMU (emulado: lento). Log completo em build/boot.log.
# ARCH=x86_64: mesmo teste no PC com KVM (rápido). Passa se o init do Android chega ao 2º estágio e o servicemanager (binder) sobe. Uso: ./test-android.sh [timeout_s]
set -uo pipefail
cd "$(dirname "$0")"
# QEMU anterior vivo usando os mesmos discos = log misturado. Aborta em vez de gerar resultado falso.
if pgrep -f "android/build[^ ]*/data.img" >/dev/null; then echo "ERRO: outro QEMU rodando"; exit 2; fi
Q=$PWD/build/qmp.sock; rm -f "$Q" build/touch-*
rm -f build/audio.wav; AUDIO=${AUDIO:-wav:$PWD/build/audio.wav} QMP=$Q QUIET= ANDROID=1 WIFI_AP=1 MODEM_TEST=1 SCREEN_OFF=${SCREEN_OFF:-90} ../qemu/run.sh "${1:-600}" > build/boot.log 2>&1 &
qpid=$!
# Etapa 7 (toque): quando o Android termina o boot, puxa a barra de notificações com swipe no
# virtio-tablet e compara screendumps do QEMU antes/depois.
touched=
while kill -0 $qpid 2>/dev/null; do
  # launcher nativa recebeu a lista de apps do Android (langedroid `apps`)
  icon=$(grep -aoE 'compositor\] icone Galeria [0-9]+ [0-9]+' build/boot.log | head -1)
  if [ -n "$icon" ]; then
    sleep 20
    read -r _ _ _ x y <<<"$icon"
    # tela pode ter apagado no boot (SCREEN_OFF): toque acende (na tela de bloqueio não faz nada)
    python3 qmp.py "$Q" tap 0.5 0.5 && sleep 2
    # sistema começa bloqueado: deslizar p/ cima desbloqueia
    python3 qmp.py "$Q" swipe 0.5 0.8 0.5 0.3 && sleep 3
    # coordenadas em fração da tela (1280x800 no QEMU)
    python3 qmp.py "$Q" tap "$(python3 -c "print($x/1280)")" "$(python3 -c "print($y/800)")" && touched=1
    sleep 30  # compositor grava screen-post-touch.ppm 20 s após soltar (com fsync) + commit do ext4
    # pinça (2 dedos) na Galeria: zoom
    python3 qmp.py "$Q" pinch 0.5 0.5 0.1 0.5 && sleep 5
    # Voltar nativo (◁ da barra de navegação, x = meio - 140) na 1ª tela da Galeria -> tela inicial nativa
    python3 qmp.py "$Q" tap "$(python3 -c "print((640-140)/1280)")" "$(python3 -c "print(776/800)")"
    for _ in $(seq 24); do grep -aq 'key back -> ok home' build/boot.log && break; sleep 5; done
    # painel rápido: puxar a barra de status p/ baixo -> notificações do Android
    python3 qmp.py "$Q" swipe 0.5 0.01 0.5 0.5
    for _ in $(seq 60); do grep -aq 'langedroid\] notifs ->' build/boot.log && break; sleep 5; done  # dumpsys é lento no QEMU
    # volume no máximo: fim da linha do controle (y = barra 32 + 120 + 48)
    python3 qmp.py "$Q" tap 0.99 "$(python3 -c "print(200/800)")"
    for _ in $(seq 24); do grep -aq 'langedroid\] volume 15 ->' build/boot.log && break; sleep 5; done
    # recentes (□, x = meio + 140) e arrastar o cartão da Galeria p/ cima fecha o app
    python3 qmp.py "$Q" swipe 0.5 0.6 0.5 0.1 && sleep 2  # fecha o painel
    python3 qmp.py "$Q" tap "$(python3 -c "print((640+140)/1280)")" "$(python3 -c "print(776/800)")" && sleep 2
    python3 qmp.py "$Q" swipe 0.5 "$(python3 -c "print(252/800)")" 0.5 0.1
    for _ in $(seq 24); do grep -aq 'langedroid\] stop ' build/boot.log && break; sleep 5; done
    # Configurações nativas: início (○) e o 1º ícone da grade
    python3 qmp.py "$Q" tap 0.5 "$(python3 -c "print(776/800)")" && sleep 2
    read -r _ _ _ sx sy <<<"$(grep -aoE 'compositor\] icone Configurações [0-9]+ [0-9]+' build/boot.log | head -1)"
    python3 qmp.py "$Q" tap "$(python3 -c "print($sx/1280)")" "$(python3 -c "print($sy/800)")" && sleep 3
    # Wi-Fi: rede simulada LangeTeste (WIFI_AP) -> senha no teclado da tela -> Android pega IP 192.168.77.x
    tapxy() { python3 qmp.py "$Q" tap "$(python3 -c "print($1/1280)")" "$(python3 -c "print($2/800)")"; }
    for _ in $(seq 24); do grep -aq 'wifi rede LangeTeste' build/boot.log && break; sleep 5; done
    read -r _ _ _ _ wx wy <<<"$(grep -aoE 'compositor\] wifi rede LangeTeste [0-9]+ [0-9]+' build/boot.log | tail -1)"
    [ -n "${wx:-}" ] && tapxy "$wx" "$wy" && sleep 3
    for k in s e n h a 1 2 3 4 5 OK; do
      read -r _ _ _ kx ky <<<"$(grep -aoE "compositor\] tecla $k [0-9]+ [0-9]+" build/boot.log | tail -1)"
      [ -n "${kx:-}" ] && tapxy "$kx" "$ky" && sleep 0.5
    done
    for _ in $(seq 36); do grep -aq 'wifi: COMPLETED LangeTeste 192.168.77' build/boot.log && break; sleep 5; done
    # energia: sem toque a tela apaga (SCREEN_OFF s); um toque acende (e não vira clique)
    for _ in $(seq 30); do grep -aq 'compositor\] tela apagada' build/boot.log && break; sleep 5; done
    python3 qmp.py "$Q" tap 0.5 0.5 && sleep 3
    # telefone: chamada do modem abre a tela de chamada; Atender (Android manda ATA) e Encerrar
    for _ in $(seq 150); do grep -aq 'compositor\] botao atender' build/boot.log && break; sleep 5; done
    if read -r _ _ _ x y < <(grep -ao 'compositor\] botao atender [0-9]* [0-9]*' build/boot.log | tail -1); then
      sleep 3
      python3 qmp.py "$Q" tap "$(python3 -c "print($x/1280)")" "$(python3 -c "print($y/800)")"
      for _ in $(seq 24); do grep -aq 'compositor\] botao encerrar' build/boot.log && break; sleep 5; done
      if read -r _ _ _ x y < <(grep -ao 'compositor\] botao encerrar [0-9]* [0-9]*' build/boot.log | tail -1); then
        sleep 3
        python3 qmp.py "$Q" tap "$(python3 -c "print($x/1280)")" "$(python3 -c "print($y/800)")"
        for _ in $(seq 12); do grep -aq 'compositor\] chamada encerrada' build/boot.log && break; sleep 5; done
      fi
    fi
    # sensores: o script do modem manda o acelerômetro e confere no Android (dumpsys) depois da chamada
    for _ in $(seq 30); do grep -aq 'sensores: Android vê' build/boot.log && break; sleep 5; done
    python3 qmp.py "$Q" quit 2>/dev/null; break
  fi
  sleep 5
done
wait $qpid
grep -aq 'Failed to get "write" lock' build/boot.log && { echo "ERRO: disco em uso por outro processo"; exit 2; }
fail=0
for want in "langedroid] open -> ok state=running" "langedroid] rede: eth0 -> container" "init: init second stage started" "init: starting service 'servicemanager'"; do
  grep -qF "$want" build/boot.log && echo "OK    $want" || { echo "FALTA $want"; fail=1; }
done
grep -q "Kernel panic" build/boot.log && { echo "FALHOU: kernel panic"; fail=1; }
grep -qE 'init: Reboot start|InitFatalReboot' build/boot.log && { echo "FALHOU: Android pediu reboot: $(grep -oE "Reboot start, reason: [^,]*|critical process '[^']+'" build/boot.log | head -1)"; fail=1; }
# screenshot do lange-compositor (/data do host = qemu/build/data.img)
# debugfs não aplica o journal do ext4 (QEMU morto antes do commit = blocos velhos): lê de uma
# cópia com o journal aplicado pelo e2fsck.
cp --sparse=always ../qemu/build${ARCH:+/$ARCH}/data.img build/data-ro.img && e2fsck -fy build/data-ro.img >/dev/null 2>&1
rm -f build/screen.ppm build/screen.png build/screen-max.ppm build/screen-max.png
debugfs -R "dump /compositor/screen.ppm build/screen.ppm" build/data-ro.img 2>/dev/null
[ -s build/screen.ppm ] && python3 ppm2png.py build/screen.ppm build/screen.png && echo "screenshot: android/build/screen.png"
debugfs -R "dump /compositor/screen-max.ppm build/screen-max.ppm" build/data-ro.img 2>/dev/null
[ -s build/screen-max.ppm ] && python3 ppm2png.py build/screen-max.ppm build/screen-max.png && echo "quadro mais aceso: android/build/screen-max.png"
# Etapa 6/7: Android visível = >= 30% da tela diferente do fundo do LangeOS (0x101418) e do preto
if [ -s build/screen.ppm ]; then
  lit=$(python3 -c "
d=open('build/screen.ppm','rb').read(); p=d.split(maxsplit=4); w,h,px=int(p[1]),int(p[2]),p[4]
n=sum(1 for i in range(0,w*h*3,3) if px[i:i+3] not in (b'\\x10\\x14\\x18', b'\\x00\\x00\\x00'))
print(n*100//(w*h))")
  [ "$lit" -ge 30 ] && echo "OK    tela Android visível (${lit}% da tela)" || { echo "FALTA tela Android visível (${lit}% da tela)"; fail=1; }
else echo "FALTA screenshot do compositor"; fail=1; fi
if [ -n "$touched" ]; then
  for f in pre post; do rm -f build/touch-$f.ppm; debugfs -R "dump /compositor/screen-$f-touch.ppm build/touch-$f.ppm" build/data-ro.img 2>/dev/null; done
  touch_diff=$(python3 -c "
a=open('build/touch-pre.ppm','rb').read(); b=open('build/touch-post.ppm','rb').read()
assert a[:2]==b[:2]==b'P6' and len(a)==len(b)
n=min(len(a),len(b))//3; print(sum(1 for i in range(0,n*3,3) if a[i:i+3]!=b[i:i+3])*100//max(n,1))" 2>/dev/null || echo 0)
  python3 ppm2png.py build/touch-post.ppm build/touch-post.png 2>/dev/null
  grep -aq 'teclado virtual sempre visível' build/boot.log && echo "OK    teclado virtual do Android habilitado" || { echo "FALTA teclado virtual habilitado"; fail=1; }
  grep -aq 'langedroid\] notifs -> ok' build/boot.log && echo "OK    painel rápido leu as notificações do Android" || { echo "FALTA painel rápido ler notificações"; fail=1; }
  grep -aqE 'compositor\] [1-9][0-9]* ícones do Android' build/boot.log && echo "OK    ícones reais dos apps ($(grep -aoE '[0-9]+ ícones do Android' build/boot.log | tail -1))" || { echo "FALTA ícones reais dos apps"; fail=1; }
  grep -aq 'compositor\] multitouch: 2 dedos -> Android' build/boot.log && echo "OK    multitouch chega ao Android (2 dedos)" || { echo "FALTA multitouch"; fail=1; }
  # som: o bipe do volume sai pelo virtio-sound (gravado em WAV pelo QEMU)
  audio=$(python3 -c "
import wave,array;w=wave.open('build/audio.wav');a=array.array('h',w.readframes(w.getnframes()))
print(max(map(abs,a),default=0))" 2>/dev/null || echo 0)
  [ "$audio" -ge 1000 ] && echo "OK    som do Android sai no alto-falante (pico $audio)" || { echo "FALTA som do Android (pico $audio; $(grep -aoE 'bipe: .{0,120}|cannot open pcm[^\n]{0,80}' build/boot.log | head -1))"; fail=1; }
  grep -aq 'langedroid\] volume 15 -> ok' build/boot.log && echo "OK    volume do painel chega ao Android" || { echo "FALTA volume do painel"; fail=1; }
  grep -aq 'langedroid\] net -> ok on' build/boot.log && echo "OK    barra de status vê a rede do Android" || { echo "FALTA indicador de rede"; fail=1; }
  grep -aq 'langedroid\] stop com.android.gallery3d/[^ ]* -> ok' build/boot.log && echo "OK    recentes fecham o app (deslizar p/ cima)" || { echo "FALTA recentes fecharem o app"; fail=1; }
  # app desenhou: o Android mandou quadros (commits) depois de abrir a Galeria; sem isso a janela fica preta
  app_commits=$(sed -n '/launch com.android.gallery3d/,$p' build/boot.log | grep -aoE 'compositor\] 10s: commits=[0-9]+' | cut -d= -f2 | paste -sd+ | bc)
  [ "${app_commits:-0}" -ge 3 ] && echo "OK    app Android desenha na tela (${app_commits} quadros)" || { echo "FALTA app Android desenhar (${app_commits:-0} quadros; GPU=virgl?)"; fail=1; }
  grep -aq 'key back -> ok home' build/boot.log && echo "OK    voltar no app volta à tela inicial nativa" || { echo "FALTA voltar no app voltar à tela inicial nativa"; fail=1; }
  grep -aq 'wifi: COMPLETED LangeTeste 192.168.77' build/boot.log && echo "OK    Wi-Fi conecta (senha no teclado, Android pega IP)" || { echo "FALTA Wi-Fi conectar ($(grep -aoE 'langedroid\] wifi[^\r]*|compositor\] wifi: [^\r]*' build/boot.log | tail -2 | tr '\n' ' '))"; fail=1; }
  grep -aq 'langedroid\] vibrar [1-9]' build/boot.log && echo "OK    vibração chega do Android ($(grep -ao 'vibrar [0-9]* ms' build/boot.log | head -1))" || { echo "FALTA vibração"; fail=1; }
  grep -aq 'compositor\] bateria 50%' build/boot.log && echo "OK    bateria lida do power_supply (50%)" || { echo "FALTA bateria ($(grep -ao 'compositor\] bateria [^ ]*' build/boot.log | head -1))"; fail=1; }
  grep -aq 'compositor\] tela apagada' build/boot.log && grep -aq 'compositor\] tela acesa' build/boot.log && echo "OK    tela apaga sem toque e acende com toque" || { echo "FALTA tela apagar/acender"; fail=1; }
  grep -aq 'langedroid\] modem: SMS entregue ao Android' build/boot.log && echo "OK    SMS chega ao Android (modem simulado)" || { echo "FALTA SMS chegar ($(grep -ao 'langedroid\] modem[^\r]\{0,60\}' build/boot.log | tail -2 | tr '\n' ' '))"; fail=1; }
  grep -aq 'langedroid\] modem: Android vê a chamada tocando' build/boot.log && echo "OK    chamada chega ao Android (tocando)" || { echo "FALTA chamada chegar"; fail=1; }
  grep -aq 'compositor\] SMS recebido' build/boot.log && echo "OK    aviso de SMS no shell" || { echo "FALTA aviso de SMS no shell"; fail=1; }
  grep -aq 'langedroid\] modem: chamada atendida' build/boot.log && echo "OK    tela de chamada atende (Android manda ATA)" || { echo "FALTA atender pela tela de chamada ($(grep -ao 'compositor\] chamada [^\r]*\|phone-answer[^\r]\{0,60\}' build/boot.log | tail -2 | tr '\n' ' '))"; fail=1; }
  grep -aq 'compositor\] chamada encerrada' build/boot.log && echo "OK    tela de chamada encerra" || { echo "FALTA encerrar chamada"; fail=1; }
  grep -aq 'sensores: Android vê o acelerômetro; último evento: .*9\.6' build/boot.log && echo "OK    acelerômetro chega ao Android ($(grep -ao 'último evento: [^\r]\{0,80\}' build/boot.log | tail -1))" || { echo "FALTA acelerômetro ($(grep -ao 'sensor-check[^\r]\{0,80\}\|sensores: [^\r]\{0,80\}' build/boot.log | tail -1))"; fail=1; }
  grep -aq 'shell Redraw (modo Settings' build/boot.log && echo "OK    Configurações nativas abrem" || { echo "FALTA Configurações nativas abrirem"; fail=1; }
  grep -aq 'launch com.android.gallery3d/[^ ]* -> ok' build/boot.log && echo "OK    launcher nativa abriu a Galeria (langedroid launch)" || { echo "FALTA launcher nativa abrir a Galeria"; fail=1; }
  [ "$touch_diff" -ge 2 ] && echo "OK    toque muda a tela (${touch_diff}% mudou; android/build/touch-post.png)" || { echo "FALTA toque muda a tela (${touch_diff}% mudou)"; fail=1; }
else echo "FALTA teste de toque (boot não completou)"; fail=1; fi
# progresso (informativo)
echo "surfaceflinger iniciado: $(grep -ac "starting service 'surfaceflinger'" build/boot.log)x" \
     "| system_server: $(grep -aqE 'Entered the Android system server|SystemServer: Entered' build/boot.log && echo sim || echo não)" \
     "| compositor clientes: $(grep -ac 'compositor\] cliente conectado' build/boot.log)" \
     "| boot completo: $(grep -aqE 'processing action \(sys.boot_completed=1\)' build/boot.log && echo sim || echo não)"
[ $fail -eq 0 ] && echo PASSOU || { echo "--- últimas linhas init/langedroid ---"; grep -E 'init:|langedroid|\[init\]' build/boot.log | tail -25; }
exit $fail
