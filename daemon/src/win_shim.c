/* Small C shim around Windows WASAPI (COM) for the Rust audio engine.
 * Owns COM interface pointers, the WAVEFORMATEX and the notification client
 * so Rust never has to guess vtable layouts. */

#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <objbase.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <propsys.h>
#include <functiondiscoverykeys_devpkey.h>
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
