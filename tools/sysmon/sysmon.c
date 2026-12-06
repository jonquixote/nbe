// nbe-sysmon: the machine's GPU, thermal and power state, sampled for the
// dress and the soak logs (the operator's request of 2026-12-06: "per-GPU
// busy % (1 s samples) plus temperature, fan and battery").
//
// One JSON line per sample:
//   {"t":<ms since epoch>,
//    "gpu":{"<IOAccelerator class>":<Device Utilization %>, ...},
//    "temp":{"<SMC key>":<deg C>, ...}, "fan":[<rpm>, ...],
//    "battery":{"pct":<0-100>,"charging":<bool>,"source":"AC Power"|"Battery Power","adapterW":<W>|null},
//    "thermal":<0 nominal .. 4>}
// A field this machine cannot give is left out (a CI VM has no SMC).
//
// Read-only and in-process: IOKit's registry and the SMC user client, the
// power-source API, and the thermal-pressure notify state. No root, no
// subprocess per sample (calling `ioreg` once a second would cost about 12 %
// of a core and skew the run it measures).
//
//   nbe-sysmon [--interval-ms 1000] [--out FILE] [--count N]
//   nbe-sysmon --self-test     (the SMC value decoders)
//
// Built on demand with: clang -O2 -framework IOKit -framework CoreFoundation
//   tools/sysmon/sysmon.c -o target/nbe-sysmon

#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOKitLib.h>
#include <IOKit/ps/IOPowerSources.h>
#include <IOKit/ps/IOPSKeys.h>
#include <notify.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#include <unistd.h>

// --- The SMC user client's wire format (AppleSMC, selector 2) -------------
typedef struct { char major, minor, build, reserved; uint16_t release; } smc_vers;
typedef struct { uint16_t version, length; uint32_t cpu, gpu, mem; } smc_plimit;
typedef struct { uint32_t size; uint32_t type; char attributes; } smc_keyinfo;
typedef struct {
    uint32_t key;
    smc_vers vers;
    smc_plimit plimit;
    smc_keyinfo info;
    char result, status, data8;
    uint32_t data32;
    unsigned char bytes[32];
} smc_data;

enum { SMC_HANDLE = 2, SMC_READ_BYTES = 5, SMC_READ_KEYINFO = 9 };

static uint32_t fourcc(const char *s) { return ((uint32_t)s[0] << 24) | ((uint32_t)s[1] << 16) | ((uint32_t)s[2] << 8) | (uint32_t)s[3]; }

// Decoders, by the key's SMC type. Exposed to --self-test.
static double sp78(const unsigned char *b) { return (double)(int16_t)((b[0] << 8) | b[1]) / 256.0; }
static double fpe2(const unsigned char *b) { return (double)((b[0] << 8) | b[1]) / 4.0; }
static double flt_le(const unsigned char *b) { float f; memcpy(&f, b, 4); return (double)f; }

static int smc_read(io_connect_t c, const char *key, double *out) {
    smc_data in = {0}, res = {0};
    size_t n = sizeof(res);
    in.key = fourcc(key);
    in.data8 = SMC_READ_KEYINFO;
    if (IOConnectCallStructMethod(c, SMC_HANDLE, &in, sizeof(in), &res, &n) != kIOReturnSuccess || res.result != 0) return 0;
    uint32_t type = res.info.type, size = res.info.size;
    memset(&in, 0, sizeof(in));
    in.key = fourcc(key);
    in.info.size = size;
    in.data8 = SMC_READ_BYTES;
    memset(&res, 0, sizeof(res));
    n = sizeof(res);
    if (IOConnectCallStructMethod(c, SMC_HANDLE, &in, sizeof(in), &res, &n) != kIOReturnSuccess || res.result != 0) return 0;
    if (type == fourcc("sp78")) *out = sp78(res.bytes);
    else if (type == fourcc("fpe2")) *out = fpe2(res.bytes);
    else if (type == fourcc("flt ")) *out = flt_le(res.bytes);
    else if (type == fourcc("ui8 ")) *out = res.bytes[0];
    else if (type == fourcc("ui16")) *out = (res.bytes[0] << 8) | res.bytes[1];
    else return 0;
    return 1;
}

// One GPU can show as several IOAccelerator entries of one class (the
// Radeon did on 2026-12-05): one key per class, the highest value.
enum { MAX_GPUS = 8 };

static void gpu_json(FILE *f) {
    io_iterator_t it = 0;
    io_name_t names[MAX_GPUS];
    long long pcts[MAX_GPUS];
    int n = 0;
    if (IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching("IOAccelerator"), &it) == KERN_SUCCESS) {
        io_object_t s;
        while ((s = IOIteratorNext(it))) {
            io_name_t cls;
            IOObjectGetClass(s, cls);
            CFTypeRef stats = IORegistryEntryCreateCFProperty(s, CFSTR("PerformanceStatistics"), kCFAllocatorDefault, 0);
            if (stats && CFGetTypeID(stats) == CFDictionaryGetTypeID()) {
                CFNumberRef v = CFDictionaryGetValue(stats, CFSTR("Device Utilization %"));
                long long pct;
                if (v && CFNumberGetValue(v, kCFNumberLongLongType, &pct)) {
                    int k = 0;
                    while (k < n && strcmp(names[k], cls)) k++;
                    if (k == n && n < MAX_GPUS) { strcpy(names[n], cls); pcts[n] = pct; n++; }
                    else if (k < n && pct > pcts[k]) pcts[k] = pct;
                }
            }
            if (stats) CFRelease(stats);
            IOObjectRelease(s);
        }
        IOObjectRelease(it);
    }
    fputs("\"gpu\":{", f);
    for (int k = 0; k < n; k++) fprintf(f, "%s\"%s\":%lld", k ? "," : "", names[k], pcts[k]);
    fputs("}", f);
}

// The SMC keys worth reporting on an Intel MacBook Pro: CPU proximity and
// die, GPU proximity and die (discrete), the palm rest. Keys the machine
// lacks are skipped.
static const char *TEMP_KEYS[] = {"TC0P", "TC0D", "TC0E", "TC0F", "TCXC", "TG0P", "TG0D", "TG1D", "TB0T", "Ts0P", NULL};

static void smc_json(FILE *f, io_connect_t c) {
    double v;
    int first = 1;
    fputs(",\"temp\":{", f);
    for (int i = 0; c && TEMP_KEYS[i]; i++) {
        if (smc_read(c, TEMP_KEYS[i], &v) && v > -40 && v < 150) {
            fprintf(f, "%s\"%s\":%.1f", first ? "" : ",", TEMP_KEYS[i], v);
            first = 0;
        }
    }
    fputs("},\"fan\":[", f);
    double nf = 0;
    if (c && smc_read(c, "FNum", &nf)) {
        for (int i = 0; i < (int)nf && i < 4; i++) {
            char key[5];
            snprintf(key, sizeof(key), "F%dAc", i);
            if (smc_read(c, key, &v)) fprintf(f, "%s%.0f", i ? "," : "", v);
        }
    }
    fputs("]", f);
}

static void battery_json(FILE *f) {
    CFTypeRef info = IOPSCopyPowerSourcesInfo();
    CFArrayRef list = info ? IOPSCopyPowerSourcesList(info) : NULL;
    fputs(",\"battery\":{", f);
    int wrote = 0;
    for (CFIndex i = 0; list && i < CFArrayGetCount(list) && !wrote; i++) {
        CFDictionaryRef d = IOPSGetPowerSourceDescription(info, CFArrayGetValueAtIndex(list, i));
        if (!d) continue;
        CFNumberRef cur = CFDictionaryGetValue(d, CFSTR(kIOPSCurrentCapacityKey));
        CFNumberRef max = CFDictionaryGetValue(d, CFSTR(kIOPSMaxCapacityKey));
        CFBooleanRef chg = CFDictionaryGetValue(d, CFSTR(kIOPSIsChargingKey));
        CFStringRef src = CFDictionaryGetValue(d, CFSTR(kIOPSPowerSourceStateKey));
        int c = 0, m = 100;
        if (cur) CFNumberGetValue(cur, kCFNumberIntType, &c);
        if (max) CFNumberGetValue(max, kCFNumberIntType, &m);
        char s[64] = "unknown";
        if (src) CFStringGetCString(src, s, sizeof(s), kCFStringEncodingUTF8);
        fprintf(f, "\"pct\":%d,\"charging\":%s,\"source\":\"%s\"", m ? c * 100 / m : c, chg && CFBooleanGetValue(chg) ? "true" : "false", s);
        wrote = 1;
    }
    CFDictionaryRef ad = IOPSCopyExternalPowerAdapterDetails();
    if (ad) {
        CFNumberRef w = CFDictionaryGetValue(ad, CFSTR(kIOPSPowerAdapterWattsKey));
        int watts = 0;
        if (w && CFNumberGetValue(w, kCFNumberIntType, &watts)) fprintf(f, "%s\"adapterW\":%d", wrote ? "," : "", watts);
        else fprintf(f, "%s\"adapterW\":null", wrote ? "," : "");
        CFRelease(ad);
    } else {
        fprintf(f, "%s\"adapterW\":null", wrote ? "," : "");
    }
    fputs("}", f);
    if (list) CFRelease(list);
    if (info) CFRelease(info);
}

static int self_test(void) {
    int bad = 0;
    unsigned char a[2] = {0x34, 0x80};        // sp78 52.5
    unsigned char b[2] = {0xFF, 0x00};        // sp78 -1.0
    unsigned char c[2] = {0x21, 0xC0};        // fpe2 2160.0
    float fl = 1234.5f;
    unsigned char d[4];
    memcpy(d, &fl, 4);
    if (sp78(a) != 52.5) { fprintf(stderr, "sp78 52.5: %f\n", sp78(a)); bad++; }
    if (sp78(b) != -1.0) { fprintf(stderr, "sp78 -1.0: %f\n", sp78(b)); bad++; }
    if (fpe2(c) != 2160.0) { fprintf(stderr, "fpe2 2160: %f\n", fpe2(c)); bad++; }
    if (flt_le(d) != 1234.5) { fprintf(stderr, "flt 1234.5: %f\n", flt_le(d)); bad++; }
    if (fourcc("TC0P") != 0x54433050) { fprintf(stderr, "fourcc\n"); bad++; }
    if (sizeof(smc_data) != 80) { fprintf(stderr, "smc_data is %zu bytes, the SMC wants 80\n", sizeof(smc_data)); bad++; }
    puts(bad ? "self-test FAILED" : "self-test ok");
    return bad ? 1 : 0;
}

static volatile sig_atomic_t stop = 0;
static void on_signal(int s) { (void)s; stop = 1; }

int main(int argc, char **argv) {
    long interval = 1000, count = -1;
    const char *out = NULL;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--self-test")) return self_test();
        if (!strcmp(argv[i], "--interval-ms") && i + 1 < argc) interval = atol(argv[++i]);
        else if (!strcmp(argv[i], "--out") && i + 1 < argc) out = argv[++i];
        else if (!strcmp(argv[i], "--count") && i + 1 < argc) count = atol(argv[++i]);
    }
    FILE *f = out ? fopen(out, "a") : stdout;
    if (!f) { perror(out); return 1; }
    signal(SIGTERM, on_signal);
    signal(SIGINT, on_signal);

    io_connect_t smc = 0;
    io_service_t svc = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AppleSMC"));
    if (svc) {
        if (IOServiceOpen(svc, mach_task_self(), 0, &smc) != kIOReturnSuccess) smc = 0;
        IOObjectRelease(svc);
    }
    int token = 0;
    int have_thermal = notify_register_check("com.apple.system.thermalpressurelevel", &token) == NOTIFY_STATUS_OK;

    for (long n = 0; !stop && (count < 0 || n < count); n++) {
        struct timeval tv;
        gettimeofday(&tv, NULL);
        fprintf(f, "{\"t\":%lld,", (long long)tv.tv_sec * 1000 + tv.tv_usec / 1000);
        gpu_json(f);
        smc_json(f, smc);
        battery_json(f);
        uint64_t level = 0;
        if (have_thermal && notify_get_state(token, &level) == NOTIFY_STATUS_OK) fprintf(f, ",\"thermal\":%llu", (unsigned long long)level);
        fputs("}\n", f);
        fflush(f);
        if (count < 0 || n + 1 < count) usleep((useconds_t)interval * 1000);
    }
    if (smc) IOServiceClose(smc);
    if (out) fclose(f);
    return 0;
}
