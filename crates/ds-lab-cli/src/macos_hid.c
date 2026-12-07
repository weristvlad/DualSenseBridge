#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOKitLib.h>
#include <IOKit/hid/IOHIDKeys.h>
#include <IOKit/hid/IOHIDManager.h>

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define DS_SONY_VID           0x054Cu
#define DS_DUALSENSE_PID      0x0CE6u
#define DS_DUALSENSE_EDGE_PID 0x0DF2u

#define DS_TRANSPORT_UNKNOWN   0u
#define DS_TRANSPORT_USB       1u
#define DS_TRANSPORT_BLUETOOTH 2u

#define DS_MAX_REPORT_BYTES 1024u
#define DS_HID_RUNLOOP_MODE CFSTR("com.dualsense.dslab.hid")

typedef struct {
    IOHIDManagerRef mgr;
    IOHIDDeviceRef dev;
    CFRunLoopRef run_loop;
    uint16_t pid;
    uint8_t transport;
    bool disconnected;
    bool has_report;
    size_t last_report_len;
    uint8_t callback_buf[DS_MAX_REPORT_BYTES];
    uint8_t last_report[DS_MAX_REPORT_BYTES];
} ds_hid_handle_t;

static bool cf_get_i32_prop(IOHIDDeviceRef dev, CFStringRef key, int32_t *out) {
    CFTypeRef val = IOHIDDeviceGetProperty(dev, key);
    if (!val || CFGetTypeID(val) != CFNumberGetTypeID()) {
        return false;
    }
    return CFNumberGetValue((CFNumberRef)val, kCFNumberSInt32Type, out);
}

static uint8_t detect_transport(IOHIDDeviceRef dev) {
    CFTypeRef val = IOHIDDeviceGetProperty(dev, CFSTR(kIOHIDTransportKey));
    if (!val || CFGetTypeID(val) != CFStringGetTypeID()) {
        return DS_TRANSPORT_UNKNOWN;
    }
    CFStringRef s = (CFStringRef)val;
    if (CFStringCompare(s, CFSTR("USB"), kCFCompareCaseInsensitive) == kCFCompareEqualTo) {
        return DS_TRANSPORT_USB;
    }
    if (CFStringFind(s, CFSTR("Bluetooth"), kCFCompareCaseInsensitive).location != kCFNotFound) {
        return DS_TRANSPORT_BLUETOOTH;
    }
    return DS_TRANSPORT_UNKNOWN;
}

static CFMutableDictionaryRef create_match_dict(int32_t vid, int32_t pid) {
    CFMutableDictionaryRef dict = CFDictionaryCreateMutable(
        kCFAllocatorDefault,
        2,
        &kCFTypeDictionaryKeyCallBacks,
        &kCFTypeDictionaryValueCallBacks
    );
    if (!dict) {
        return NULL;
    }
    CFNumberRef vid_num = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &vid);
    CFNumberRef pid_num = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &pid);
    if (vid_num && pid_num) {
        CFDictionarySetValue(dict, CFSTR(kIOHIDVendorIDKey), vid_num);
        CFDictionarySetValue(dict, CFSTR(kIOHIDProductIDKey), pid_num);
    }
    if (vid_num) CFRelease(vid_num);
    if (pid_num) CFRelease(pid_num);
    return dict;
}

static void ds_input_report_cb(
    void *context,
    IOReturn result,
    void *sender,
    IOHIDReportType type,
    uint32_t report_id,
    uint8_t *report,
    CFIndex report_length
) {
    (void)sender;
    (void)type;
    (void)report_id;
    ds_hid_handle_t *h = (ds_hid_handle_t *)context;
    if (!h || result != kIOReturnSuccess || !report || report_length <= 0) {
        return;
    }
    size_t copy_len = (size_t)report_length;
    if (copy_len > sizeof(h->last_report)) {
        copy_len = sizeof(h->last_report);
    }
    memcpy(h->last_report, report, copy_len);
    h->last_report_len = copy_len;
    h->has_report = true;
    if (h->run_loop) {
        CFRunLoopStop(h->run_loop);
    }
}

static void ds_device_removed_cb(void *context, IOReturn result, void *sender) {
    (void)result;
    (void)sender;
    ds_hid_handle_t *h = (ds_hid_handle_t *)context;
    if (!h) {
        return;
    }
    h->disconnected = true;
    if (h->run_loop) {
        CFRunLoopStop(h->run_loop);
    }
}

typedef struct {
    IOHIDDeviceRef dev;
    uint16_t pid;
    uint8_t transport;
    int score;
} ds_candidate_t;

void *ds_hid_open_first(
    uint16_t *out_pid,
    uint8_t *out_transport,
    char *out_name,
    size_t name_cap
) {
    IOHIDManagerRef mgr = IOHIDManagerCreate(kCFAllocatorDefault, kIOHIDOptionsTypeNone);
    if (!mgr) {
        return NULL;
    }

    CFMutableDictionaryRef d_std = create_match_dict((int32_t)DS_SONY_VID, (int32_t)DS_DUALSENSE_PID);
    CFMutableDictionaryRef d_edge = create_match_dict((int32_t)DS_SONY_VID, (int32_t)DS_DUALSENSE_EDGE_PID);
    if (!d_std || !d_edge) {
        if (d_std) CFRelease(d_std);
        if (d_edge) CFRelease(d_edge);
        CFRelease(mgr);
        return NULL;
    }

    const void *dicts[2] = { d_std, d_edge };
    CFArrayRef match_arr = CFArrayCreate(kCFAllocatorDefault, dicts, 2, &kCFTypeArrayCallBacks);
    CFRelease(d_std);
    CFRelease(d_edge);
    if (!match_arr) {
        CFRelease(mgr);
        return NULL;
    }

    IOHIDManagerSetDeviceMatchingMultiple(mgr, match_arr);
    CFRelease(match_arr);

    if (IOHIDManagerOpen(mgr, kIOHIDOptionsTypeNone) != kIOReturnSuccess) {
        CFRelease(mgr);
        return NULL;
    }

    CFSetRef dev_set = IOHIDManagerCopyDevices(mgr);
    if (!dev_set) {
        IOHIDManagerClose(mgr, kIOHIDOptionsTypeNone);
        CFRelease(mgr);
        return NULL;
    }

    CFIndex count = CFSetGetCount(dev_set);
    if (count <= 0) {
        CFRelease(dev_set);
        IOHIDManagerClose(mgr, kIOHIDOptionsTypeNone);
        CFRelease(mgr);
        return NULL;
    }

    IOHIDDeviceRef *raw_devs = (IOHIDDeviceRef *)calloc((size_t)count, sizeof(IOHIDDeviceRef));
    ds_candidate_t *cands = (ds_candidate_t *)calloc((size_t)count, sizeof(ds_candidate_t));
    if (!raw_devs || !cands) {
        free(raw_devs);
        free(cands);
        CFRelease(dev_set);
        IOHIDManagerClose(mgr, kIOHIDOptionsTypeNone);
        CFRelease(mgr);
        return NULL;
    }

    CFSetGetValues(dev_set, (const void **)raw_devs);

    size_t n_cands = 0;
    for (CFIndex i = 0; i < count; i++) {
        IOHIDDeviceRef dev = raw_devs[i];
        if (!dev) continue;

        int32_t vid = 0;
        int32_t pid = 0;
        if (!cf_get_i32_prop(dev, CFSTR(kIOHIDVendorIDKey), &vid) ||
            !cf_get_i32_prop(dev, CFSTR(kIOHIDProductIDKey), &pid)) {
            continue;
        }
        if ((uint32_t)vid != DS_SONY_VID ||
            ((uint32_t)pid != DS_DUALSENSE_PID && (uint32_t)pid != DS_DUALSENSE_EDGE_PID)) {
            continue;
        }

        uint8_t transport = detect_transport(dev);
        int score = 0;
        if (transport == DS_TRANSPORT_USB) {
            score += 100;
        } else if (transport == DS_TRANSPORT_BLUETOOTH) {
            score += 50;
        } else {
            score += 10;
        }

        int32_t usage_page = 0;
        int32_t usage = 0;
        if (cf_get_i32_prop(dev, CFSTR(kIOHIDPrimaryUsagePageKey), &usage_page) &&
            cf_get_i32_prop(dev, CFSTR(kIOHIDPrimaryUsageKey), &usage)) {
            if (usage_page == 0x01 && usage == 0x05) {
                score += 10;
            }
        }

        cands[n_cands].dev = dev;
        cands[n_cands].pid = (uint16_t)pid;
        cands[n_cands].transport = transport;
        cands[n_cands].score = score;
        n_cands++;
    }

    for (size_t i = 0; i < n_cands; i++) {
        for (size_t j = i + 1; j < n_cands; j++) {
            if (cands[j].score > cands[i].score) {
                ds_candidate_t tmp = cands[i];
                cands[i] = cands[j];
                cands[j] = tmp;
            }
        }
    }

    IOHIDDeviceRef chosen = NULL;
    uint16_t chosen_pid = 0;
    uint8_t chosen_transport = DS_TRANSPORT_UNKNOWN;

    for (size_t i = 0; i < n_cands; i++) {
        if (IOHIDDeviceOpen(cands[i].dev, kIOHIDOptionsTypeNone) == kIOReturnSuccess) {
            chosen = cands[i].dev;
            chosen_pid = cands[i].pid;
            chosen_transport = cands[i].transport;
            CFRetain(chosen);
            break;
        }
    }

    free(raw_devs);
    free(cands);
    CFRelease(dev_set);

    if (!chosen) {
        IOHIDManagerClose(mgr, kIOHIDOptionsTypeNone);
        CFRelease(mgr);
        return NULL;
    }

    ds_hid_handle_t *h = (ds_hid_handle_t *)calloc(1, sizeof(ds_hid_handle_t));
    if (!h) {
        IOHIDDeviceClose(chosen, kIOHIDOptionsTypeNone);
        CFRelease(chosen);
        IOHIDManagerClose(mgr, kIOHIDOptionsTypeNone);
        CFRelease(mgr);
        return NULL;
    }

    h->mgr = mgr;
    h->dev = chosen;
    h->run_loop = CFRunLoopGetCurrent();
    h->pid = chosen_pid;
    h->transport = chosen_transport;
    h->disconnected = false;

    IOHIDDeviceRegisterInputReportCallback(
        h->dev,
        h->callback_buf,
        (CFIndex)sizeof(h->callback_buf),
        ds_input_report_cb,
        h
    );
    IOHIDDeviceRegisterRemovalCallback(h->dev, ds_device_removed_cb, h);
    IOHIDDeviceScheduleWithRunLoop(h->dev, h->run_loop, DS_HID_RUNLOOP_MODE);

    if (out_pid) {
        *out_pid = chosen_pid;
    }
    if (out_transport) {
        *out_transport = chosen_transport;
    }
    if (out_name && name_cap > 0) {
        out_name[0] = '\0';
        CFTypeRef name_ref = IOHIDDeviceGetProperty(h->dev, CFSTR(kIOHIDProductKey));
        bool ok = false;
        if (name_ref && CFGetTypeID(name_ref) == CFStringGetTypeID()) {
            ok = CFStringGetCString(
                (CFStringRef)name_ref,
                out_name,
                (CFIndex)name_cap,
                kCFStringEncodingUTF8
            );
        }
        if (!ok || out_name[0] == '\0') {
            const char *fallback = (chosen_pid == DS_DUALSENSE_EDGE_PID)
                ? "DualSense Edge Wireless Controller"
                : "DualSense Wireless Controller";
            snprintf(out_name, name_cap, "%s", fallback);
        }
    }

    return h;
}

void ds_hid_close(void *handle) {
    ds_hid_handle_t *h = (ds_hid_handle_t *)handle;
    if (!h) {
        return;
    }
    if (h->dev) {
        IOHIDDeviceRegisterInputReportCallback(
            h->dev,
            h->callback_buf,
            (CFIndex)sizeof(h->callback_buf),
            NULL,
            NULL
        );
        IOHIDDeviceRegisterRemovalCallback(h->dev, NULL, NULL);
        if (h->run_loop) {
            IOHIDDeviceUnscheduleFromRunLoop(h->dev, h->run_loop, DS_HID_RUNLOOP_MODE);
        }
        IOHIDDeviceClose(h->dev, kIOHIDOptionsTypeNone);
        CFRelease(h->dev);
    }
    if (h->mgr) {
        IOHIDManagerClose(h->mgr, kIOHIDOptionsTypeNone);
        CFRelease(h->mgr);
    }
    free(h);
}

int ds_hid_get_feature(void *handle, uint8_t report_id, uint8_t *buf, size_t len) {
    ds_hid_handle_t *h = (ds_hid_handle_t *)handle;
    if (!h || !h->dev || h->disconnected || !buf || len == 0) {
        return -1;
    }
    buf[0] = report_id;
    CFIndex report_len = (CFIndex)len;
    IOReturn ret = IOHIDDeviceGetReport(
        h->dev,
        kIOHIDReportTypeFeature,
        (CFIndex)report_id,
        buf,
        &report_len
    );
    if (ret != kIOReturnSuccess) {
        return (ret < 0) ? (int)ret : -1;
    }
    return (int)report_len;
}

int ds_hid_set_output(void *handle, uint8_t report_id, const uint8_t *buf, size_t len) {
    ds_hid_handle_t *h = (ds_hid_handle_t *)handle;
    if (!h || !h->dev || h->disconnected || !buf || len == 0) {
        return -1;
    }
    IOReturn ret = IOHIDDeviceSetReport(
        h->dev,
        kIOHIDReportTypeOutput,
        (CFIndex)report_id,
        buf,
        (CFIndex)len
    );
    if (ret != kIOReturnSuccess) {
        return (ret < 0) ? (int)ret : -1;
    }
    return 0;
}

int ds_hid_set_feature(void *handle, uint8_t report_id, const uint8_t *buf, size_t len) {
    ds_hid_handle_t *h = (ds_hid_handle_t *)handle;
    if (!h || !h->dev || h->disconnected || !buf || len == 0) {
        return -1;
    }
    IOReturn ret = IOHIDDeviceSetReport(
        h->dev,
        kIOHIDReportTypeFeature,
        (CFIndex)report_id,
        buf,
        (CFIndex)len
    );
    if (ret != kIOReturnSuccess) {
        return (ret < 0) ? (int)ret : -1;
    }
    return 0;
}

int ds_hid_read_input(void *handle, uint8_t *buf, size_t cap, int timeout_ms) {
    ds_hid_handle_t *h = (ds_hid_handle_t *)handle;
    if (!h || !h->dev || !buf || cap == 0) {
        return -1;
    }
    if (h->disconnected) {
        return -2;
    }

    CFRunLoopRef cur_rl = CFRunLoopGetCurrent();
    if (cur_rl != h->run_loop) {
        if (h->run_loop) {
            IOHIDDeviceUnscheduleFromRunLoop(h->dev, h->run_loop, DS_HID_RUNLOOP_MODE);
        }
        h->run_loop = cur_rl;
        IOHIDDeviceScheduleWithRunLoop(h->dev, h->run_loop, DS_HID_RUNLOOP_MODE);
    }

    h->has_report = false;
    CFAbsoluteTime deadline = (timeout_ms >= 0)
        ? (CFAbsoluteTimeGetCurrent() + ((double)timeout_ms / 1000.0))
        : 0.0;

    for (;;) {
        double wait_sec = 1.0;
        if (timeout_ms >= 0) {
            wait_sec = deadline - CFAbsoluteTimeGetCurrent();
            if (wait_sec < 0.0) {
                wait_sec = 0.0;
            }
        }

        CFRunLoopRunResult res = CFRunLoopRunInMode(DS_HID_RUNLOOP_MODE, wait_sec, true);

        if (h->disconnected) {
            return -2;
        }
        if (h->has_report) {
            size_t n = h->last_report_len < cap ? h->last_report_len : cap;
            memcpy(buf, h->last_report, n);
            return (int)n;
        }
        if (res == kCFRunLoopRunFinished) {
            return -2;
        }
        if (timeout_ms >= 0 && CFAbsoluteTimeGetCurrent() >= deadline) {
            return 0;
        }
    }
}
