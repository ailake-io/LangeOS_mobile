// Módulo de sensores legado (libhardware "sensors", API de dispositivo 1.3) p/ o HAL de sensores do
// Waydroid (android.hardware.sensors@1.0-service.waydroid sem waydroid.stub_sensors_hal), que o
// carrega de /vendor/lib64/hw/sensors.default.so. Os valores vêm do LangeOS: o langedroid escreve
// "x y z" (m/s²) em /dev/lange-sensors/accel (pasta do host). No aparelho: IIO do kernel -> langedroid.
// Estruturas copiadas do AOSP (hardware/libhardware/include/hardware/{hardware,sensors}.h): ABI estável.
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <pthread.h>

#define TAG(a, b, c, d) (((a) << 24) | ((b) << 16) | ((c) << 8) | (d))
#define ACCEL_FILE "/dev/lange-sensors/accel"
#define HANDLE 1

struct hw_module_t;
struct hw_device_t;
struct hw_module_methods_t { int (*open)(const struct hw_module_t *, const char *, struct hw_device_t **); };
struct hw_module_t {
    uint32_t tag; uint16_t module_api_version; uint16_t hal_api_version;
    const char *id, *name, *author; struct hw_module_methods_t *methods; void *dso;
    uint64_t reserved[32 - 7];
};
struct hw_device_t {
    uint32_t tag; uint32_t version; struct hw_module_t *module;
    uint64_t reserved[12]; int (*close)(struct hw_device_t *);
};
struct sensor_t {
    const char *name, *vendor; int version, handle, type; float maxRange, resolution, power;
    int32_t minDelay; uint32_t fifoReservedEventCount, fifoMaxEventCount;
    const char *stringType, *requiredPermission; int64_t maxDelay; uint64_t flags; void *reserved[2];
};
typedef struct {
    int32_t version, sensor, type, reserved0; int64_t timestamp;
    union { float data[16]; struct { int32_t what, sensor; } meta_data; uint64_t u64[8]; };
    uint32_t flags; uint32_t reserved1[3];
} sensors_event_t;
struct sensors_module_t {
    struct hw_module_t common;
    int (*get_sensors_list)(struct sensors_module_t *, struct sensor_t const **);
    int (*set_operation_mode)(unsigned int);
};
struct sensors_poll_device_1 {
    struct hw_device_t common;
    int (*activate)(struct sensors_poll_device_1 *, int, int);
    int (*setDelay)(struct sensors_poll_device_1 *, int, int64_t);
    int (*poll)(struct sensors_poll_device_1 *, sensors_event_t *, int);
    int (*batch)(struct sensors_poll_device_1 *, int, int, int64_t, int64_t);
    int (*flush)(struct sensors_poll_device_1 *, int);
    int (*inject_sensor_data)(struct sensors_poll_device_1 *, const sensors_event_t *);
    void *reserved_procs[7];
};

_Static_assert(sizeof(sensors_event_t) == 104, "sensors_event_t");

static const struct sensor_t list[] = {{
    .name = "LangeOS Acelerômetro", .vendor = "LangeOS", .version = 1, .handle = HANDLE,
    .type = 1 /* ACCELEROMETER */, .maxRange = 39.2f, .resolution = 0.01f, .power = 0.1f,
    .minDelay = 20000, .maxDelay = 200000, .stringType = "android.sensor.accelerometer", .flags = 0,
}};

static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
static int active, flush_pending;
static int64_t period_ns = 200000000;

static int64_t now_ns(void) { struct timespec t; clock_gettime(CLOCK_BOOTTIME, &t); return t.tv_sec * 1000000000LL + t.tv_nsec; }

static int activate(struct sensors_poll_device_1 *d, int h, int en) {
    (void)d; if (h != HANDLE) return -EINVAL;
    pthread_mutex_lock(&mu); active = en; pthread_mutex_unlock(&mu); return 0;
}
static int set_delay(struct sensors_poll_device_1 *d, int h, int64_t ns) {
    (void)d; if (h != HANDLE) return -EINVAL;
    pthread_mutex_lock(&mu); period_ns = ns < 20000000 ? 20000000 : ns > 200000000 ? 200000000 : ns; pthread_mutex_unlock(&mu); return 0;
}
static int batch(struct sensors_poll_device_1 *d, int h, int f, int64_t ns, int64_t t) { (void)f; (void)t; return set_delay(d, h, ns); }
static int flush(struct sensors_poll_device_1 *d, int h) {
    (void)d; if (h != HANDLE) return -EINVAL;
    pthread_mutex_lock(&mu); flush_pending++; pthread_mutex_unlock(&mu); return 0;
}
static int inject(struct sensors_poll_device_1 *d, const sensors_event_t *e) { (void)d; (void)e; return -EINVAL; }

// Bloqueia até ter evento: confirmação de flush ou leitura do acelerômetro a cada período.
// ponytail: lê o arquivo por período (polling); evento por mudança/inotify se o custo importar
static int poll_events(struct sensors_poll_device_1 *d, sensors_event_t *ev, int count) {
    (void)d;
    if (count < 1) return 0;
    for (;;) {
        pthread_mutex_lock(&mu);
        int f = flush_pending, on = active; int64_t p = period_ns;
        if (f) flush_pending--;
        pthread_mutex_unlock(&mu);
        memset(ev, 0, sizeof *ev);
        if (f) {
            ev->version = 0x103405; /* META_DATA_VERSION */
            ev->type = 0; /* META_DATA */
            ev->meta_data.what = 1; /* FLUSH_COMPLETE */
            ev->meta_data.sensor = HANDLE;
            return 1;
        }
        struct timespec ts = { p / 1000000000, p % 1000000000 };
        nanosleep(&ts, NULL);
        if (!on) continue;
        float x = 0, y = 9.81f, z = 0;
        FILE *fp = fopen(ACCEL_FILE, "re");
        if (fp) { if (fscanf(fp, "%f %f %f", &x, &y, &z) != 3) { x = 0; y = 9.81f; z = 0; } fclose(fp); }
        ev->version = sizeof *ev;
        ev->sensor = HANDLE;
        ev->type = 1;
        ev->timestamp = now_ns();
        ev->data[0] = x; ev->data[1] = y; ev->data[2] = z;
        ev->data[3] = 3; /* SENSOR_STATUS_ACCURACY_HIGH */
        return 1;
    }
}

static int dev_close(struct hw_device_t *d) { (void)d; return 0; }

static struct sensors_poll_device_1 device;

static int open_dev(const struct hw_module_t *m, const char *id, struct hw_device_t **out) {
    if (strcmp(id, "poll")) return -EINVAL;
    device.common.tag = TAG('H', 'W', 'D', 'T');
    device.common.version = 0x01030001; /* SENSORS_DEVICE_API_VERSION_1_3 */
    device.common.module = (struct hw_module_t *)m;
    device.common.close = dev_close;
    device.activate = activate;
    device.setDelay = set_delay;
    device.poll = poll_events;
    device.batch = batch;
    device.flush = flush;
    device.inject_sensor_data = inject;
    *out = &device.common;
    return 0;
}

static int get_list(struct sensors_module_t *m, struct sensor_t const **l) { (void)m; *l = list; return 1; }
static int set_mode(unsigned int mode) { return mode == 0 ? 0 : -EINVAL; }

static struct hw_module_methods_t methods = { .open = open_dev };

__attribute__((visibility("default"))) struct sensors_module_t HMI = {
    .common = {
        .tag = TAG('H', 'W', 'M', 'T'), .module_api_version = 1 /* SENSORS_MODULE_API_VERSION_0_1 */,
        .hal_api_version = 0, .id = "sensors", .name = "LangeOS sensores", .author = "LangeOS", .methods = &methods,
    },
    .get_sensors_list = get_list,
    .set_operation_mode = set_mode,
};
