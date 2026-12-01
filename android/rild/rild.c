// rild do LangeOS (7i): a imagem do Waydroid traz libril + libreference-ril, mas não o rild.
// Mesmo fluxo do rild do AOSP: event loop -> RIL_Init da lib do modem -> RIL_register (HIDL
// IRadio/slot1) -> thread pool. Uso: rild LIB_DO_MODEM [args da lib, ex.: -s /dev/radio/modem]
#include <dlfcn.h>
#include <stdio.h>
#include <unistd.h>

struct RIL_Env { void *onRequestComplete, *onUnsolicitedResponse, *requestTimedCallback, *onRequestAck; };

static void *sym(void *lib, const char *n) {
    void *p = dlsym(lib, n);
    if (!p) { fprintf(stderr, "rild: %s: %s\n", n, dlerror()); _exit(1); }
    return p;
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "uso: rild LIB [args]\n"); return 2; }
    void *ril = dlopen("libril.so", RTLD_NOW | RTLD_GLOBAL);
    void *vendor = ril ? dlopen(argv[1], RTLD_NOW) : NULL;
    if (!vendor) { fprintf(stderr, "rild: %s\n", dlerror()); return 1; }
    struct RIL_Env env = { sym(ril, "RIL_onRequestComplete"), sym(ril, "RIL_onUnsolicitedResponse"),
                           sym(ril, "RIL_requestTimedCallback"), sym(ril, "RIL_onRequestAck") };
    ((void (*)(void))sym(ril, "RIL_startEventLoop"))();
    const void *(*init)(const struct RIL_Env *, int, char **) = sym(vendor, "RIL_Init");
    // lib faz getopt: argv[0] = nome da lib
    const void *funcs = init(&env, argc - 1, argv + 1);
    if (!funcs) { fprintf(stderr, "rild: RIL_Init falhou\n"); return 1; }
    ((void (*)(const void *))sym(ril, "RIL_register"))(funcs);
    ((void (*)(void))sym(ril, "rilc_thread_pool"))();
    for (;;) pause();
}
