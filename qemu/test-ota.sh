#!/usr/bin/env bash
# Teste OTA A/B: v1 (slot a) -> atualiza p/ v2 (slot b, confirmado) -> imagem quebrada no slot a ->
# 3 boots falhos -> bootloader volta p/ o b. Exit 0 = passou.
set -uo pipefail
cd "$(dirname "$0")"
rm -f build${ARCH:+/$ARCH}/system_b.img  # slot b limpo
log=$(OTA_TEST=1 ./run.sh 90 2>&1); rc=$?
fail=0
for want in "[ota-test] slot=a versão=1" "[ota] slot b gravado; reiniciando" "[bootloader] slot b (tentativa, sobram 2)" \
            "[ota-test] slot=b versão=2" "OTA: slot b confirmado" "assinatura inválida" "[ota-test] pacote forjado recusado" "[ota] slot a gravado; reiniciando" \
            "[bootloader] slot a (tentativa, sobram 0)" "[bootloader] slot a falhou 3 vezes: volta p/ o slot b" \
            "[ota-test] voltou p/ versão 2 após imagem quebrada" "slot=b active=b next= tries=0"; do
  grep -qF "$want" <<<"$log" || { echo "FALHOU: falta '$want'"; fail=1; }
done
[ $rc -eq 124 ] && { echo "FALHOU: timeout"; fail=1; }
[ $fail -eq 0 ] && echo "PASSOU" || { echo "--- log ---"; grep -aE "ota|bootloader|OTA|panic" <<<"$log" | tail -30; }
exit $fail
