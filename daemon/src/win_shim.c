/* Small C shim around Windows WASAPI (COM) for the Rust audio engine.
 * Owns COM interface pointers, the WAVEFORMATEX and the notification client
 * so Rust never has to guess vtable layouts. */

#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <objbase.h>
#include <oleauto.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <propsys.h>
#include <functiondiscoverykeys_devpkey.h>
#include <netfw.h>
#include <wchar.h>
#include <wctype.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    char id[512];
    char name[256];
    char adapter[256];
    /* Raw DEVICE_STATE_* bitmask from IMMDevice::GetState:
     * 0x1 active, 0x2 disabled, 0x4 not present, 0x8 unplugged. */
    int state;
} sawt_audio_device;

typedef void (*sawt_device_cb)(void *ctx);
typedef struct sawt_wasapi_stream sawt_wasapi_stream;

typedef struct sawt_notify {
    IMMNotificationClient iface; /* must be first */
    LONG ref;
    CRITICAL_SECTION lock;
    int closed;
    sawt_device_cb cb;
    void *cb_ctx;
} sawt_notify;

struct sawt_wasapi_stream {
    IMMDeviceEnumerator *enumerator;
    IMMDevice *device;
    IAudioClient *client;
    IAudioRenderClient *render;
    HANDLE event;
    int channels;
    int sample_rate;
    int buffer_ms;
    int started;
    int registered;
    sawt_notify *notify;
};

static void set_error_hr(char *errbuf, size_t errlen, const char *what, HRESULT hr)
{
    if (errbuf && errlen > 0) {
        snprintf(errbuf, errlen, "%s (HRESULT 0x%08lX)", what, (unsigned long)hr);
    }
}

static void set_error_text(char *errbuf, size_t errlen, const char *text)
{
    if (errbuf && errlen > 0) {
        snprintf(errbuf, errlen, "%s", text);
    }
}

static void wide_to_utf8(LPCWSTR src, char *dst, size_t dstlen)
{
    if (!dst || dstlen == 0) {
        return;
    }
    dst[0] = '\0';
    if (!src) {
        return;
    }
    int n = WideCharToMultiByte(CP_UTF8, 0, src, -1, dst, (int)dstlen, NULL, NULL);
    if (n <= 0) {
        dst[0] = '\0';
    } else {
        dst[dstlen - 1] = '\0';
    }
}

static wchar_t *utf8_to_wide_alloc(const char *src)
{
    if (!src) {
        return NULL;
    }
    int n = MultiByteToWideChar(CP_UTF8, 0, src, -1, NULL, 0);
    if (n <= 0) {
        return NULL;
    }
    wchar_t *out = (wchar_t *)malloc((size_t)n * sizeof(wchar_t));
    if (!out) {
        return NULL;
    }
    if (MultiByteToWideChar(CP_UTF8, 0, src, -1, out, n) <= 0) {
        free(out);
        return NULL;
    }
    return out;
}

static void prop_to_utf8(IPropertyStore *store, REFPROPERTYKEY key, char *dst, size_t dstlen)
{
    if (dst && dstlen > 0) {
        dst[0] = '\0';
    }
    if (!store) {
        return;
    }
    PROPVARIANT pv;
    PropVariantInit(&pv);
    HRESULT hr = IPropertyStore_GetValue(store, key, &pv);
    if (SUCCEEDED(hr) && pv.vt == VT_LPWSTR && pv.pwszVal) {
        wide_to_utf8(pv.pwszVal, dst, dstlen);
    }
    PropVariantClear(&pv);
}

static void notify_destroy(sawt_notify *n)
{
    if (!n) {
        return;
    }
    DeleteCriticalSection(&n->lock);
    free(n);
}

static ULONG notify_add_ref(sawt_notify *n)
{
    return (ULONG)InterlockedIncrement(&n->ref);
}

static ULONG notify_release_ref(sawt_notify *n)
{
    ULONG left = (ULONG)InterlockedDecrement(&n->ref);
    if (left == 0) {
        notify_destroy(n);
    }
    return left;
}

static HRESULT notify_signal(sawt_notify *n)
{
    if (!n) {
        return S_OK;
    }
    /* Hold a temporary reference so close() can never free the object while
     * this callback is in flight. The callback itself is a static Rust fn
     * that only sets an atomic flag, and cb/cb_ctx are copied under the lock. */
    notify_add_ref(n);
    EnterCriticalSection(&n->lock);
    int closed = n->closed;
    sawt_device_cb cb = closed ? NULL : n->cb;
    void *cb_ctx = closed ? NULL : n->cb_ctx;
    LeaveCriticalSection(&n->lock);
    if (cb) {
        cb(cb_ctx);
    }
    notify_release_ref(n);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE notify_QueryInterface(
    IMMNotificationClient *This, REFIID riid, void **ppvObject)
{
    if (!ppvObject) {
        return E_POINTER;
    }
    if (IsEqualIID(riid, &IID_IUnknown) || IsEqualIID(riid, &IID_IMMNotificationClient)) {
        *ppvObject = This;
        notify_add_ref((sawt_notify *)This);
        return S_OK;
    }
    *ppvObject = NULL;
    return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE notify_AddRef(IMMNotificationClient *This)
{
    return notify_add_ref((sawt_notify *)This);
}

static ULONG STDMETHODCALLTYPE notify_Release(IMMNotificationClient *This)
{
    return notify_release_ref((sawt_notify *)This);
}

static HRESULT STDMETHODCALLTYPE notify_OnDeviceStateChanged(
    IMMNotificationClient *This, LPCWSTR pwstrDeviceId, DWORD dwNewState)
{
    (void)pwstrDeviceId;
    (void)dwNewState;
    return notify_signal((sawt_notify *)This);
}

static HRESULT STDMETHODCALLTYPE notify_OnDeviceAdded(
    IMMNotificationClient *This, LPCWSTR pwstrDeviceId)
{
    (void)pwstrDeviceId;
    return notify_signal((sawt_notify *)This);
}

static HRESULT STDMETHODCALLTYPE notify_OnDeviceRemoved(
    IMMNotificationClient *This, LPCWSTR pwstrDeviceId)
{
    (void)pwstrDeviceId;
    return notify_signal((sawt_notify *)This);
}

static HRESULT STDMETHODCALLTYPE notify_OnDefaultDeviceChanged(
    IMMNotificationClient *This, EDataFlow flow, ERole role, LPCWSTR pwstrDeviceId)
{
    (void)flow;
    (void)role;
    (void)pwstrDeviceId;
    return notify_signal((sawt_notify *)This);
}

static HRESULT STDMETHODCALLTYPE notify_OnPropertyValueChanged(
    IMMNotificationClient *This, LPCWSTR pwstrDeviceId, const PROPERTYKEY key)
{
    (void)pwstrDeviceId;
    (void)key;
    return notify_signal((sawt_notify *)This);
}

static IMMNotificationClientVtbl sawt_notify_vtbl = {
    notify_QueryInterface,
    notify_AddRef,
    notify_Release,
    notify_OnDeviceStateChanged,
    notify_OnDeviceAdded,
    notify_OnDeviceRemoved,
    notify_OnDefaultDeviceChanged,
    notify_OnPropertyValueChanged,
};

static void close_notify(sawt_wasapi_stream *s)
{
    if (!s || !s->notify) {
        return;
    }
    if (s->registered && s->enumerator) {
        IMMDeviceEnumerator_UnregisterEndpointNotificationCallback(
            s->enumerator, &s->notify->iface);
        s->registered = 0;
    }
    EnterCriticalSection(&s->notify->lock);
    s->notify->closed = 1;
    s->notify->cb = NULL;
    s->notify->cb_ctx = NULL;
    LeaveCriticalSection(&s->notify->lock);
    notify_release_ref(s->notify);
    s->notify = NULL;
}

static void release_stream_resources(sawt_wasapi_stream *s)
{
    if (!s) {
        return;
    }
    if (s->client && s->started) {
        IAudioClient_Stop(s->client);
        s->started = 0;
    }
    if (s->render) {
        IAudioRenderClient_Release(s->render);
        s->render = NULL;
    }
    if (s->client) {
        IAudioClient_Release(s->client);
        s->client = NULL;
    }
    if (s->event) {
        CloseHandle(s->event);
        s->event = NULL;
    }
    if (s->device) {
        IMMDevice_Release(s->device);
        s->device = NULL;
    }
    if (s->enumerator) {
        IMMDeviceEnumerator_Release(s->enumerator);
        s->enumerator = NULL;
    }
}

int sawt_com_init(void)
{
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (hr == S_OK || hr == S_FALSE) {
        return 0;
    }
    return (int)hr;
}

void sawt_com_uninit(void)
{
    CoUninitialize();
}

/* --- Read-only Windows Firewall (INetFwPolicy2) inspection -----------------
 * Never modifies rules. Caller must have COM initialized on this thread. */

static int port_list_has(const wchar_t *list, int port)
{
    if (!list || list[0] == L'\0') {
        return 1; /* empty LocalPorts means any port */
    }
    const wchar_t *p = list;
    while (*p) {
        while (*p == L' ' || *p == L'\t' || *p == L',') {
            p++;
        }
        if (!*p) {
            break;
        }
        const wchar_t *start = p;
        while (*p && *p != L',') {
            p++;
        }
        const wchar_t *end = p;
        while (end > start && (end[-1] == L' ' || end[-1] == L'\t')) {
            end--;
        }
        if (end - start == 1 && start[0] == L'*') {
            return 1;
        }
        long a = -1;
        long b = -1;
        int phase = 0;
        int digits = 0;
        for (const wchar_t *q = start; q < end; q++) {
            wchar_t c = *q;
            if (c >= L'0' && c <= L'9') {
                long d = (long)(c - L'0');
                if (phase == 0) {
                    if (a < 0) {
                        a = 0;
                    }
                    a = a * 10 + d;
                    if (a > 65535) {
                        a = 65535;
                    }
                } else {
                    if (b < 0) {
                        b = 0;
                    }
                    b = b * 10 + d;
                    if (b > 65535) {
                        b = 65535;
                    }
                }
                digits = 1;
            } else if (c == L'-' && phase == 0) {
                phase = 1;
                digits = 0;
            } else {
                a = -1;
                b = -1;
                break;
            }
        }
        if (a >= 0 && (phase == 0 || (phase == 1 && digits))) {
            if (phase == 1) {
                if (b < 0) {
                    b = a;
                }
            } else {
                b = a;
            }
            if ((long)port >= a && (long)port <= b) {
                return 1;
            }
        }
    }
    return 0;
}

static int wide_path_eq_ignore_case(BSTR bstr, const wchar_t *path)
{
    if (!bstr || !path) {
        return 0;
    }
    UINT len = SysStringLen(bstr);
    UINT i = 0;
    for (; i < len && path[i] != L'\0'; i++) {
        wint_t a = towlower((wint_t)bstr[i]);
        wint_t b = towlower((wint_t)path[i]);
        if (a != b) {
            return 0;
        }
    }
    return i == len && path[i] == L'\0';
}

static int firewall_rule_matches(INetFwRule *rule, int port, const wchar_t *exe_path,
                                  LONG active_profiles)
{
    VARIANT_BOOL enabled = VARIANT_FALSE;
    if (FAILED(INetFwRule_get_Enabled(rule, &enabled)) || enabled == VARIANT_FALSE) {
        return 0;
    }
    NET_FW_RULE_DIRECTION dir = NET_FW_RULE_DIR_MAX;
    if (FAILED(INetFwRule_get_Direction(rule, &dir)) || dir != NET_FW_RULE_DIR_IN) {
        return 0;
    }
    NET_FW_ACTION action = NET_FW_ACTION_MAX;
    if (FAILED(INetFwRule_get_Action(rule, &action)) || action != NET_FW_ACTION_ALLOW) {
        return 0;
    }
    LONG rule_profiles = 0;
    if (FAILED(INetFwRule_get_Profiles(rule, &rule_profiles))) {
        return 0;
    }
    /* A rule with no profile bits applies everywhere; otherwise it must
     * intersect the currently active profiles whose firewall is enabled. */
    if (rule_profiles != 0 && (rule_profiles & active_profiles) == 0) {
        return 0;
    }
    LONG proto = -1;
    /* 6 = TCP, 256 = ANY (NET_FW_IP_PROTOCOL_ANY). */
    if (FAILED(INetFwRule_get_Protocol(rule, &proto)) || (proto != 6 && proto != 256)) {
        return 0;
    }
    BSTR ports = NULL;
    if (FAILED(INetFwRule_get_LocalPorts(rule, &ports))) {
        return 0;
    }
    int ports_ok = 1;
    if (ports) {
        ports_ok = port_list_has(ports, port);
        SysFreeString(ports);
    }
    if (!ports_ok) {
        return 0;
    }
    BSTR app = NULL;
    if (FAILED(INetFwRule_get_ApplicationName(rule, &app))) {
        return 0;
    }
    int app_ok = 1;
    if (app && SysStringLen(app) > 0) {
        if (!exe_path || exe_path[0] == L'\0') {
            app_ok = 0;
        } else {
            app_ok = wide_path_eq_ignore_case(app, exe_path);
        }
    }
    if (app) {
        SysFreeString(app);
    }
    return app_ok;
}

int sawt_firewall_check(int port, const wchar_t *exe_path, int *supported, int *enabled,
                        int *allowed, char *detail, size_t detail_len)
{
    if (supported) {
        *supported = 0;
    }
    if (enabled) {
        *enabled = 0;
    }
    if (allowed) {
        *allowed = -1;
    }
    if (detail && detail_len > 0) {
        detail[0] = '\0';
    }
    if (!supported || !enabled || !allowed) {
        return 0;
    }

    INetFwPolicy2 *policy = NULL;
    INetFwRules *rules = NULL;
    IUnknown *unknown = NULL;
    IEnumVARIANT *iter = NULL;
    HRESULT hr = S_OK;

    hr = CoCreateInstance(&CLSID_NetFwPolicy2, NULL, CLSCTX_INPROC_SERVER,
                          &IID_INetFwPolicy2, (void **)&policy);
    if (FAILED(hr) || !policy) {
        set_error_hr(detail, detail_len, "create firewall policy object", hr);
        return 0;
    }

    LONG profiles = 0;
    hr = INetFwPolicy2_get_CurrentProfileTypes(policy, &profiles);
    if (FAILED(hr)) {
        goto fail;
    }
    static const NET_FW_PROFILE_TYPE2 profile_list[3] = {
        NET_FW_PROFILE2_DOMAIN,
        NET_FW_PROFILE2_PRIVATE,
        NET_FW_PROFILE2_PUBLIC,
    };
    int any_enabled = 0;
    int queried = 0;
    LONG active_profiles = 0;
    for (int i = 0; i < 3; i++) {
        if ((profiles & (LONG)profile_list[i]) == 0) {
            continue;
        }
        VARIANT_BOOL profile_enabled = VARIANT_FALSE;
        hr = INetFwPolicy2_get_FirewallEnabled(policy, profile_list[i], &profile_enabled);
        if (FAILED(hr)) {
            continue;
        }
        queried = 1;
        if (profile_enabled != VARIANT_FALSE) {
            any_enabled = 1;
            active_profiles |= (LONG)profile_list[i];
        }
    }
    if (!queried) {
        hr = E_FAIL;
        goto fail;
    }
    if (!any_enabled) {
        INetFwPolicy2_Release(policy);
        *supported = 1;
        *enabled = 0;
        *allowed = 1;
        set_error_text(detail, detail_len, "firewall off");
        return 0;
    }

    hr = INetFwPolicy2_get_Rules(policy, &rules);
    if (FAILED(hr) || !rules) {
        goto fail;
    }
    hr = INetFwRules_get__NewEnum(rules, &unknown);
    if (FAILED(hr) || !unknown) {
        goto fail;
    }
    hr = unknown->lpVtbl->QueryInterface(unknown, &IID_IEnumVARIANT, (void **)&iter);
    unknown->lpVtbl->Release(unknown);
    unknown = NULL;
    if (FAILED(hr) || !iter) {
        goto fail;
    }

    int matched = 0;
    long checked = 0;
    while (checked < 10000) {
        VARIANT var;
        VariantInit(&var);
        ULONG fetched = 0;
        hr = iter->lpVtbl->Next(iter, 1, &var, &fetched);
        if (FAILED(hr)) {
            VariantClear(&var);
            goto fail;
        }
        if (fetched == 0) {
            VariantClear(&var);
            break;
        }
        checked++;
        int rule_ok = 0;
        if (var.vt == VT_DISPATCH && var.pdispVal) {
            INetFwRule *rule = NULL;
            HRESULT rhr = var.pdispVal->lpVtbl->QueryInterface(
                var.pdispVal, &IID_INetFwRule, (void **)&rule);
            if (SUCCEEDED(rhr) && rule) {
                rule_ok = firewall_rule_matches(rule, port, exe_path, active_profiles);
                INetFwRule_Release(rule);
            }
        }
        VariantClear(&var);
        if (rule_ok) {
            matched = 1;
            break;
        }
    }

    iter->lpVtbl->Release(iter);
    iter = NULL;
    INetFwRules_Release(rules);
    rules = NULL;
    INetFwPolicy2_Release(policy);
    policy = NULL;
    *supported = 1;
    *enabled = 1;
    *allowed = matched ? 1 : 0;
    if (detail && detail_len > 0) {
        snprintf(detail, detail_len, matched ? "matching inbound allow rule found"
                                             : "no matching inbound allow rule");
    }
    return 0;

fail:
    if (iter) {
        iter->lpVtbl->Release(iter);
    }
    if (unknown) {
        unknown->lpVtbl->Release(unknown);
    }
    if (rules) {
        INetFwRules_Release(rules);
    }
    if (policy) {
        INetFwPolicy2_Release(policy);
    }
    *supported = 0;
    *enabled = 0;
    *allowed = -1;
    set_error_hr(detail, detail_len, "firewall query failed", hr);
    return 0;
}

int sawt_wasapi_list(sawt_audio_device *out, int max_count)
{
    if (!out || max_count <= 0) {
        return 0;
    }
    IMMDeviceEnumerator *enumerator = NULL;
    IMMDeviceCollection *collection = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_MMDeviceEnumerator, NULL, CLSCTX_ALL,
                                  &IID_IMMDeviceEnumerator, (void **)&enumerator);
    if (FAILED(hr) || !enumerator) {
        return FAILED(hr) ? (int)hr : (int)E_FAIL;
    }
    hr = IMMDeviceEnumerator_EnumAudioEndpoints(
        enumerator, eRender, DEVICE_STATEMASK_ALL, &collection);
    if (FAILED(hr) || !collection) {
        IMMDeviceEnumerator_Release(enumerator);
        return FAILED(hr) ? (int)hr : (int)E_FAIL;
    }
    UINT count = 0;
    hr = IMMDeviceCollection_GetCount(collection, &count);
    if (FAILED(hr)) {
        IMMDeviceCollection_Release(collection);
        IMMDeviceEnumerator_Release(enumerator);
        return (int)hr;
    }
    int written = 0;
    for (UINT i = 0; i < count && written < max_count; i++) {
        IMMDevice *device = NULL;
        if (FAILED(IMMDeviceCollection_Item(collection, i, &device)) || !device) {
            continue;
        }
        sawt_audio_device *slot = &out[written];
        memset(slot, 0, sizeof(*slot));
        DWORD state = 0;
        if (FAILED(IMMDevice_GetState(device, &state))) {
            state = 0;
        }
        LPWSTR id = NULL;
        if (SUCCEEDED(IMMDevice_GetId(device, &id)) && id) {
            wide_to_utf8(id, slot->id, sizeof(slot->id));
            CoTaskMemFree(id);
        }
        IPropertyStore *store = NULL;
        if (SUCCEEDED(IMMDevice_OpenPropertyStore(device, STGM_READ, &store)) && store) {
            prop_to_utf8(store, &PKEY_Device_FriendlyName, slot->name, sizeof(slot->name));
            if (slot->name[0] == '\0') {
                prop_to_utf8(store, &PKEY_Device_DeviceDesc, slot->name, sizeof(slot->name));
            }
            prop_to_utf8(store, &PKEY_DeviceInterface_FriendlyName, slot->adapter,
                         sizeof(slot->adapter));
            IPropertyStore_Release(store);
        }
        slot->state = (int)state;
        IMMDevice_Release(device);
        written++;
    }
    IMMDeviceCollection_Release(collection);
    IMMDeviceEnumerator_Release(enumerator);
    return written;
}

int sawt_wasapi_open(const char *device_id_utf8, int sample_rate, int channels,
                     int buffer_ms, sawt_device_cb cb, void *cb_ctx,
                     sawt_wasapi_stream **out, char *errbuf, size_t errlen)
{
    if (!out) {
        return (int)E_POINTER;
    }
    *out = NULL;
    if (errbuf && errlen > 0) {
        errbuf[0] = '\0';
    }
    if (!device_id_utf8 || device_id_utf8[0] == '\0') {
        set_error_text(errbuf, errlen, "empty audio device id");
        return (int)E_INVALIDARG;
    }
    int rate = sample_rate > 0 ? sample_rate : 48000;
    int ch = channels > 0 ? channels : 1;
    int buf_ms = buffer_ms > 0 ? buffer_ms : 60;

    sawt_wasapi_stream *s = (sawt_wasapi_stream *)calloc(1, sizeof(*s));
    if (!s) {
        set_error_text(errbuf, errlen, "out of memory");
        return (int)E_OUTOFMEMORY;
    }
    s->channels = ch;
    s->sample_rate = rate;
    s->buffer_ms = buf_ms;
    s->notify = (sawt_notify *)calloc(1, sizeof(*s->notify));
    if (!s->notify) {
        set_error_text(errbuf, errlen, "out of memory");
        free(s);
        return (int)E_OUTOFMEMORY;
    }
    InitializeCriticalSection(&s->notify->lock);
    s->notify->iface.lpVtbl = &sawt_notify_vtbl;
    s->notify->ref = 1;
    s->notify->closed = 0;
    s->notify->cb = cb;
    s->notify->cb_ctx = cb_ctx;

    wchar_t *wide_id = NULL;
    HRESULT hr = S_OK;
    int result = 0;

    wide_id = utf8_to_wide_alloc(device_id_utf8);
    if (!wide_id) {
        set_error_text(errbuf, errlen, "invalid device id encoding");
        result = (int)E_INVALIDARG;
        goto cleanup;
    }

    hr = CoCreateInstance(&CLSID_MMDeviceEnumerator, NULL, CLSCTX_ALL,
                          &IID_IMMDeviceEnumerator, (void **)&s->enumerator);
    if (FAILED(hr) || !s->enumerator) {
        set_error_hr(errbuf, errlen, "create audio device enumerator", hr);
        result = FAILED(hr) ? (int)hr : (int)E_FAIL;
        goto cleanup;
    }

    hr = IMMDeviceEnumerator_GetDevice(s->enumerator, wide_id, &s->device);
    if (FAILED(hr) || !s->device) {
        set_error_hr(errbuf, errlen, "open audio device", hr);
        result = FAILED(hr) ? (int)hr : (int)E_FAIL;
        goto cleanup;
    }
    free(wide_id);
    wide_id = NULL;

    DWORD state = 0;
    hr = IMMDevice_GetState(s->device, &state);
    if (FAILED(hr)) {
        set_error_hr(errbuf, errlen, "query audio device state", hr);
        result = (int)hr;
        goto cleanup;
    }
    if ((state & DEVICE_STATE_ACTIVE) == 0) {
        if (errbuf && errlen > 0) {
            snprintf(errbuf, errlen, "audio device is not active (state 0x%lX)",
                     (unsigned long)state);
        }
        result = (int)E_FAIL;
        goto cleanup;
    }

    hr = IMMDevice_Activate(s->device, &IID_IAudioClient, CLSCTX_ALL, NULL,
                            (void **)&s->client);
    if (FAILED(hr) || !s->client) {
        set_error_hr(errbuf, errlen, "activate WASAPI audio client", hr);
        result = FAILED(hr) ? (int)hr : (int)E_FAIL;
        goto cleanup;
    }

    WAVEFORMATEX fmt;
    memset(&fmt, 0, sizeof(fmt));
    fmt.wFormatTag = WAVE_FORMAT_PCM;
    fmt.nChannels = (WORD)ch;
    fmt.nSamplesPerSec = (DWORD)rate;
    fmt.wBitsPerSample = 16;
    fmt.nBlockAlign = (WORD)(ch * 2);
    fmt.nAvgBytesPerSec = (DWORD)(rate * ch * 2);
    fmt.cbSize = 0;

    DWORD flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK |
                  AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM |
                  AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    REFERENCE_TIME buffer_duration = (REFERENCE_TIME)buf_ms * 10000;
    hr = IAudioClient_Initialize(s->client, AUDCLNT_SHAREMODE_SHARED, flags,
                                 buffer_duration, 0, &fmt, NULL);
    if (FAILED(hr)) {
        set_error_hr(errbuf, errlen, "initialize WASAPI audio client", hr);
        result = (int)hr;
        goto cleanup;
    }

    s->event = CreateEventW(NULL, FALSE, FALSE, NULL);
    if (!s->event) {
        hr = HRESULT_FROM_WIN32(GetLastError());
        set_error_hr(errbuf, errlen, "create WASAPI event", hr);
        result = (int)hr;
        goto cleanup;
    }
    hr = IAudioClient_SetEventHandle(s->client, s->event);
    if (FAILED(hr)) {
        set_error_hr(errbuf, errlen, "set WASAPI event handle", hr);
        result = (int)hr;
        goto cleanup;
    }

    UINT32 buffer_frames = 0;
    hr = IAudioClient_GetBufferSize(s->client, &buffer_frames);
    if (FAILED(hr)) {
        set_error_hr(errbuf, errlen, "query WASAPI buffer size", hr);
        result = (int)hr;
        goto cleanup;
    }
    REFERENCE_TIME latency = 0;
    hr = IAudioClient_GetStreamLatency(s->client, &latency);
    if (FAILED(hr)) {
        set_error_hr(errbuf, errlen, "query WASAPI stream latency", hr);
        result = (int)hr;
        goto cleanup;
    }
    hr = IAudioClient_GetService(s->client, &IID_IAudioRenderClient,
                                 (void **)&s->render);
    if (FAILED(hr) || !s->render) {
        set_error_hr(errbuf, errlen, "get WASAPI render client", hr);
        result = FAILED(hr) ? (int)hr : (int)E_FAIL;
        goto cleanup;
    }

    hr = IMMDeviceEnumerator_RegisterEndpointNotificationCallback(
        s->enumerator, &s->notify->iface);
    if (FAILED(hr)) {
        set_error_hr(errbuf, errlen, "register WASAPI device notifications", hr);
        result = (int)hr;
        goto cleanup;
    }
    s->registered = 1;
    *out = s;
    return 0;

cleanup:
    free(wide_id);
    close_notify(s);
    release_stream_resources(s);
    free(s);
    return result;
}

int sawt_wasapi_start(sawt_wasapi_stream *s)
{
    if (!s || !s->client) {
        return (int)E_POINTER;
    }
    HRESULT hr = IAudioClient_Start(s->client);
    if (FAILED(hr)) {
        return (int)hr;
    }
    s->started = 1;
    return 0;
}

int sawt_wasapi_stop(sawt_wasapi_stream *s)
{
    if (!s || !s->client) {
        return (int)E_POINTER;
    }
    HRESULT hr = IAudioClient_Stop(s->client);
    s->started = 0;
    return FAILED(hr) ? (int)hr : 0;
}

int sawt_wasapi_close(sawt_wasapi_stream *s)
{
    if (!s) {
        return 0;
    }
    if (s->started && s->client) {
        IAudioClient_Stop(s->client);
        s->started = 0;
    }
    close_notify(s);
    release_stream_resources(s);
    free(s);
    return 0;
}

int sawt_wasapi_wait(sawt_wasapi_stream *s, int timeout_ms)
{
    if (!s || !s->event) {
        return -1;
    }
    DWORD r = WaitForSingleObject(s->event, timeout_ms < 0 ? 0 : (DWORD)timeout_ms);
    if (r == WAIT_FAILED) {
        return -1;
    }
    return (int)r;
}

int sawt_wasapi_buffer_frames(sawt_wasapi_stream *s, unsigned *frames)
{
    if (!s || !s->client || !frames) {
        return (int)E_POINTER;
    }
    UINT32 n = 0;
    HRESULT hr = IAudioClient_GetBufferSize(s->client, &n);
    if (FAILED(hr)) {
        return (int)hr;
    }
    *frames = (unsigned)n;
    return 0;
}

int sawt_wasapi_padding(sawt_wasapi_stream *s, unsigned *padding)
{
    if (!s || !s->client || !padding) {
        return (int)E_POINTER;
    }
    UINT32 n = 0;
    HRESULT hr = IAudioClient_GetCurrentPadding(s->client, &n);
    if (FAILED(hr)) {
        return (int)hr;
    }
    *padding = (unsigned)n;
    return 0;
}

int sawt_wasapi_render(sawt_wasapi_stream *s, const unsigned char *pcm_s16le, unsigned frames)
{
    if (!s || !s->render) {
        return (int)E_POINTER;
    }
    if (frames == 0) {
        return 0;
    }
    BYTE *data = NULL;
    HRESULT hr = IAudioRenderClient_GetBuffer(s->render, (UINT32)frames, &data);
    if (FAILED(hr)) {
        return (int)hr;
    }
    if (!data) {
        IAudioRenderClient_ReleaseBuffer(s->render, (UINT32)frames,
                                         AUDCLNT_BUFFERFLAGS_SILENT);
        return (int)E_POINTER;
    }
    size_t bytes = (size_t)frames * (size_t)s->channels * 2u;
    if (pcm_s16le) {
        memcpy(data, pcm_s16le, bytes);
    } else {
        memset(data, 0, bytes);
    }
    hr = IAudioRenderClient_ReleaseBuffer(s->render, (UINT32)frames, 0);
    if (FAILED(hr)) {
        return (int)hr;
    }
    return 0;
}

int sawt_wasapi_stream_latency_ms(sawt_wasapi_stream *s, double *ms)
{
    if (!s || !s->client || !ms) {
        return (int)E_POINTER;
    }
    REFERENCE_TIME latency = 0;
    HRESULT hr = IAudioClient_GetStreamLatency(s->client, &latency);
    if (FAILED(hr)) {
        return (int)hr;
    }
    *ms = (double)latency / 10000.0;
    return 0;
}
