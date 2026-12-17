/* Windows setup helper shims: URL download, Authenticode verification and
 * visible elevated installer launch for the hidden `sawt setup` command.
 * Compiled only for Windows targets (see build.rs). */

#define _WIN32_WINNT 0x0600
#define COBJMACROS
#include <windows.h>
#include <wincrypt.h>
#include <wintrust.h>
#include <softpub.h>
#include <urlmon.h>
#include <winhttp.h>
#include <shellapi.h>
#include <wchar.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static GUID sawt_generic_verify_v2 = WINTRUST_ACTION_GENERIC_VERIFY_V2;

static void set_error(char *errbuf, size_t errlen, const char *fmt, ...)
{
    if (!errbuf || errlen == 0) {
        return;
    }
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(errbuf, errlen, fmt, ap);
    va_end(ap);
    errbuf[errlen - 1] = '\0';
}

static void set_error_text(char *errbuf, size_t errlen, const char *text)
{
    if (errbuf && errlen > 0) {
        snprintf(errbuf, errlen, "%s", text);
        errbuf[errlen - 1] = '\0';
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

/* Official-host allowlist enforced on the initial URL and every redirect. */
static int setup_host_allowed(const wchar_t *host)
{
    static const wchar_t *allowed[] = {
        L"dl.google.com",
        L"developer.android.com",
        L"vb-audio.com",
        L"download.vb-audio.com",
        L"shop.vb-audio.com",
    };
    if (!host || !host[0]) {
        return 0;
    }
    for (size_t i = 0; i < sizeof(allowed) / sizeof(allowed[0]); i++) {
        if (_wcsicmp(host, allowed[i]) == 0) {
            return 1;
        }
    }
    return 0;
}

typedef struct {
    wchar_t host[256];
    wchar_t path[2048];
} setup_url_parts;

static int setup_parse_allowed_url(const wchar_t *url, setup_url_parts *parts)
{
    if (!url || !parts) {
        return 0;
    }
    size_t len = wcslen(url);
    if (len == 0 || len >= 2048) {
        return 0;
    }
    URL_COMPONENTS uc;
    memset(&uc, 0, sizeof(uc));
    uc.dwStructSize = sizeof(uc);
    uc.lpszScheme = NULL;
    uc.dwSchemeLength = 0;
    uc.lpszHostName = parts->host;
    uc.dwHostNameLength = (DWORD)(sizeof(parts->host) / sizeof(parts->host[0]));
    uc.lpszUrlPath = parts->path;
    uc.dwUrlPathLength = (DWORD)(sizeof(parts->path) / sizeof(parts->path[0]));
    uc.dwExtraInfoLength = 0;
    if (!WinHttpCrackUrl(url, (DWORD)len, 0, &uc)) {
        return 0;
    }
    if (uc.nScheme != INTERNET_SCHEME_HTTPS || uc.nPort != INTERNET_DEFAULT_HTTPS_PORT) {
        return 0;
    }
    if (uc.dwUserNameLength != 0 || uc.dwPasswordLength != 0) {
        return 0;
    }
    if (!setup_host_allowed(parts->host)) {
        return 0;
    }
    if (parts->path[0] != L'/') {
        return 0;
    }
    /* WinHttpCrackUrl writes the path without the query string; append it. */
    if (uc.dwExtraInfoLength > 0) {
        if (!uc.lpszExtraInfo) {
            return 0;
        }
        size_t plen = wcslen(parts->path);
        size_t elen = wcslen(uc.lpszExtraInfo);
        if (plen + elen + 1 >= sizeof(parts->path) / sizeof(parts->path[0])) {
            return 0;
        }
        wcsncat(parts->path, uc.lpszExtraInfo, elen);
    }
    return 1;
}

static int setup_resolve_location(const wchar_t *current_url, const wchar_t *location,
                                  wchar_t *next, size_t next_cap)
{
    if (!location || !location[0] || next_cap == 0) {
        return 0;
    }
    setup_url_parts cur;
    if (!setup_parse_allowed_url(current_url, &cur)) {
        return 0;
    }
    if (wcsncmp(location, L"https://", 8) == 0) {
        if (wcslen(location) + 1 > next_cap) {
            return 0;
        }
        wcscpy(next, location);
    } else if (wcsncmp(location, L"//", 2) == 0) {
        if (7 + wcslen(location) + 1 > next_cap) {
            return 0;
        }
        swprintf(next, next_cap, L"https:%ls", location);
    } else if (location[0] == L'/') {
        if (wcslen(cur.host) + 8 + wcslen(location) + 1 > next_cap) {
            return 0;
        }
        swprintf(next, next_cap, L"https://%ls%ls", cur.host, location);
    } else {
        /* Relative to the directory of the current path. */
        const wchar_t *slash = wcsrchr(cur.path, L'/');
        size_t dir_len = slash ? (size_t)(slash - cur.path + 1) : 1;
        if (wcslen(cur.host) + 8 + dir_len + wcslen(location) + 1 > next_cap) {
            return 0;
        }
        swprintf(next, next_cap, L"https://%ls%.*ls%ls", cur.host, (int)dir_len, cur.path,
                 location);
    }
    setup_url_parts check;
    return setup_parse_allowed_url(next, &check);
}

#define SAWT_DOWNLOAD_MAX_BYTES (64u * 1024u * 1024u)

/* Download a URL to a file with WinHTTP: HTTPS only, official hosts only on
 * every redirect (max 5), bounded size, bounded time, no UI/browser. Returns
 * 0 on success and nonzero with a readable error on failure. */
int sawt_download_url(const wchar_t *url, const wchar_t *dest, char *err, size_t errlen)
{
    if (err && errlen > 0) {
        err[0] = '\0';
    }
    if (!url || !url[0] || !dest || !dest[0]) {
        set_error_text(err, errlen, "missing download URL or destination");
        return -1;
    }
    DeleteFileW(dest);
    wchar_t current[4096];
    if (wcslen(url) + 1 > sizeof(current) / sizeof(current[0])) {
        set_error_text(err, errlen, "download URL is too long");
        return -1;
    }
    wcscpy(current, url);
    setup_url_parts parts;
    if (!setup_parse_allowed_url(current, &parts)) {
        set_error(err, errlen, "refusing non-official or non-HTTPS URL");
        return -1;
    }

    int result = -1;
    HINTERNET session = NULL;
    HINTERNET connect = NULL;
    HINTERNET request = NULL;
    HANDLE file = INVALID_HANDLE_VALUE;
    BYTE *buffer = NULL;

    session = WinHttpOpen(L"SawtPlus-Setup/3.0", WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                          WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    if (!session) {
        set_error(err, errlen, "WinHttpOpen failed (Win32 error %lu)",
                  (unsigned long)GetLastError());
        goto cleanup;
    }
    WinHttpSetTimeouts(session, 15000, 15000, 30000, 60000);

    for (int redirect = 0; redirect <= 5; redirect++) {
        if (!setup_parse_allowed_url(current, &parts)) {
            set_error(err, errlen, "refusing redirect to non-official host");
            goto cleanup;
        }
        connect = WinHttpConnect(session, parts.host, INTERNET_DEFAULT_HTTPS_PORT, 0);
        if (!connect) {
            set_error(err, errlen, "WinHttpConnect failed (Win32 error %lu)",
                      (unsigned long)GetLastError());
            goto cleanup;
        }
        request = WinHttpOpenRequest(connect, L"GET", parts.path, NULL, WINHTTP_NO_REFERER,
                                     WINHTTP_DEFAULT_ACCEPT_TYPES, WINHTTP_FLAG_SECURE);
        if (!request) {
            set_error(err, errlen, "WinHttpOpenRequest failed (Win32 error %lu)",
                      (unsigned long)GetLastError());
            goto cleanup;
        }
        if (!WinHttpSendRequest(request, WINHTTP_NO_ADDITIONAL_HEADERS, 0,
                                WINHTTP_NO_REQUEST_DATA, 0, 0, 0)) {
            set_error(err, errlen, "WinHttpSendRequest failed (Win32 error %lu)",
                      (unsigned long)GetLastError());
            goto cleanup;
        }
        if (!WinHttpReceiveResponse(request, NULL)) {
            set_error(err, errlen, "WinHttpReceiveResponse failed (Win32 error %lu)",
                      (unsigned long)GetLastError());
            goto cleanup;
        }
        DWORD status = 0;
        DWORD status_len = sizeof(status);
        if (!WinHttpQueryHeaders(request,
                                 WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                                 WINHTTP_HEADER_NAME_BY_INDEX, &status, &status_len,
                                 WINHTTP_NO_HEADER_INDEX)) {
            set_error(err, errlen, "WinHttpQueryHeaders(status) failed (Win32 error %lu)",
                      (unsigned long)GetLastError());
            goto cleanup;
        }
        if (status >= 300 && status < 400) {
            wchar_t location[2048];
            DWORD loc_len = sizeof(location);
            if (!WinHttpQueryHeaders(request, WINHTTP_QUERY_LOCATION,
                                     WINHTTP_HEADER_NAME_BY_INDEX, location, &loc_len,
                                     WINHTTP_NO_HEADER_INDEX)) {
                set_error(err, errlen, "redirect %lu without a usable Location header",
                          (unsigned long)status);
                goto cleanup;
            }
            location[(sizeof(location) / sizeof(location[0])) - 1] = L'\0';
            wchar_t next_url[4096];
            if (!setup_resolve_location(current, location, next_url,
                                        sizeof(next_url) / sizeof(next_url[0]))) {
                set_error_text(err, errlen, "refusing redirect to non-official host");
                goto cleanup;
            }
            wcscpy(current, next_url);
            WinHttpCloseHandle(request);
            request = NULL;
            WinHttpCloseHandle(connect);
            connect = NULL;
            continue;
        }
        if (status < 200 || status >= 300) {
            set_error(err, errlen, "HTTP status %lu from official server",
                      (unsigned long)status);
            goto cleanup;
        }

        file = CreateFileW(dest, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS,
                           FILE_ATTRIBUTE_NORMAL, NULL);
        if (file == INVALID_HANDLE_VALUE) {
            set_error(err, errlen, "cannot create destination file (Win32 error %lu)",
                      (unsigned long)GetLastError());
            goto cleanup;
        }
        buffer = (BYTE *)malloc(65536);
        if (!buffer) {
            set_error_text(err, errlen, "out of memory during download");
            goto cleanup;
        }
        unsigned long long total = 0;
        for (;;) {
            DWORD avail = 0;
            if (!WinHttpQueryDataAvailable(request, &avail)) {
                set_error(err, errlen, "WinHttpQueryDataAvailable failed (Win32 error %lu)",
                          (unsigned long)GetLastError());
                goto cleanup;
            }
            if (avail == 0) {
                break;
            }
            DWORD want = avail > 65536 ? 65536 : avail;
            DWORD got = 0;
            if (!WinHttpReadData(request, buffer, want, &got)) {
                set_error(err, errlen, "WinHttpReadData failed (Win32 error %lu)",
                          (unsigned long)GetLastError());
                goto cleanup;
            }
            if (got == 0) {
                break;
            }
            total += got;
            if (total > SAWT_DOWNLOAD_MAX_BYTES) {
                set_error_text(err, errlen, "download exceeded the maximum allowed size");
                goto cleanup;
            }
            DWORD written = 0;
            if (!WriteFile(file, buffer, got, &written, NULL) || written != got) {
                set_error(err, errlen, "writing destination file failed (Win32 error %lu)",
                          (unsigned long)GetLastError());
                goto cleanup;
            }
        }
        CloseHandle(file);
        file = INVALID_HANDLE_VALUE;
        result = 0;
        break;
    }
    if (result != 0) {
        set_error_text(err, errlen, "too many HTTP redirects");
    }

cleanup:
    if (buffer) {
        free(buffer);
    }
    if (file != INVALID_HANDLE_VALUE) {
        CloseHandle(file);
    }
    if (request) {
        WinHttpCloseHandle(request);
    }
    if (connect) {
        WinHttpCloseHandle(connect);
    }
    if (session) {
        WinHttpCloseHandle(session);
    }
    if (result != 0) {
        DeleteFileW(dest);
        return 1;
    }
    DWORD attrs = GetFileAttributesW(dest);
    if (attrs == INVALID_FILE_ATTRIBUTES || (attrs & FILE_ATTRIBUTE_DIRECTORY)) {
        set_error_text(err, errlen, "download completed but destination file is missing");
        return 1;
    }
    return 0;
}

static void close_trust_state(WINTRUST_DATA *wd)
{
    if (!wd) {
        return;
    }
    wd->dwStateAction = WTD_STATEACTION_CLOSE;
    WinVerifyTrust(NULL, &sawt_generic_verify_v2, wd);
}

static int wide_contains_icase_ascii(const wchar_t *haystack, const wchar_t *needle)
{
    if (!needle || needle[0] == L'\0') {
        return 1;
    }
    if (!haystack) {
        return 0;
    }
    size_t nlen = wcslen(needle);
    for (const wchar_t *p = haystack; *p; p++) {
        size_t i = 0;
        for (; i < nlen && p[i]; i++) {
            wchar_t a = p[i];
            wchar_t b = needle[i];
            if (a >= L'A' && a <= L'Z') {
                a = (wchar_t)(a - L'A' + L'a');
            }
            if (b >= L'A' && b <= L'Z') {
                b = (wchar_t)(b - L'A' + L'a');
            }
            if (a != b) {
                break;
            }
        }
        if (i == nlen) {
            return 1;
        }
    }
    return 0;
}

/* Verify an Authenticode signature (WinVerifyTrust generic verify v2) and
 * require a case-insensitive ASCII substring match in the signer simple name
 * or subject. Returns:
 *   0 valid signature and matching signer
 *   1 invalid signature / verification failure
 *   2 signer does not match expected subject substring
 *   3 file is unsigned (no signature present) */
int sawt_verify_authenticode(const wchar_t *path, const wchar_t *expected_subject_substr,
                             char *signer_utf8, size_t signer_len, char *err, size_t errlen)
{
    if (signer_utf8 && signer_len > 0) {
        signer_utf8[0] = '\0';
    }
    if (err && errlen > 0) {
        err[0] = '\0';
    }
    if (!path || !path[0] || !expected_subject_substr) {
        set_error_text(err, errlen, "missing path or expected signer");
        return 1;
    }

    WINTRUST_FILE_INFO file_info;
    memset(&file_info, 0, sizeof(file_info));
    file_info.cbStruct = sizeof(file_info);
    file_info.pcwszFilePath = path;

    WINTRUST_DATA wd;
    memset(&wd, 0, sizeof(wd));
    wd.cbStruct = sizeof(wd);
    wd.dwUIChoice = WTD_UI_NONE;
    wd.fdwRevocationChecks = WTD_REVOKE_NONE;
    wd.dwUnionChoice = WTD_CHOICE_FILE;
    wd.pFile = &file_info;
    wd.dwStateAction = WTD_STATEACTION_VERIFY;
    wd.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;

    LONG status = WinVerifyTrust(NULL, &sawt_generic_verify_v2, &wd);
    if (status != ERROR_SUCCESS) {
        close_trust_state(&wd);
        if (status == TRUST_E_NOSIGNATURE || status == TRUST_E_SUBJECT_FORM_UNKNOWN ||
            status == TRUST_E_PROVIDER_UNKNOWN) {
            set_error_text(err, errlen, "file is unsigned or has no embedded signature");
            return 3;
        }
        set_error(err, errlen, "WinVerifyTrust failed (status 0x%08lX)",
                  (unsigned long)status);
        return 1;
    }

    int result = 1;
    DWORD encoding = 0;
    DWORD content = 0;
    DWORD format = 0;
    HCERTSTORE store = NULL;
    HCRYPTMSG msg = NULL;
    PCERT_INFO cert_info = NULL;
    PCCERT_CONTEXT cert = NULL;
    wchar_t *simple = NULL;
    wchar_t *subject = NULL;

    if (!CryptQueryObject(CERT_QUERY_OBJECT_FILE, path,
                          CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
                          CERT_QUERY_FORMAT_FLAG_BINARY, 0, &encoding, &content, &format,
                          &store, &msg, NULL)) {
        set_error(err, errlen, "CryptQueryObject failed (Win32 error %lu)",
                  (unsigned long)GetLastError());
        goto cleanup;
    }

    DWORD cert_info_size = 0;
    if (!CryptMsgGetParam(msg, CMSG_SIGNER_CERT_INFO_PARAM, 0, NULL, &cert_info_size) ||
        cert_info_size == 0) {
        set_error(err, errlen, "CryptMsgGetParam(signer cert info) failed (Win32 error %lu)",
                  (unsigned long)GetLastError());
        goto cleanup;
    }
    cert_info = (PCERT_INFO)malloc(cert_info_size);
    if (!cert_info) {
        set_error_text(err, errlen, "out of memory reading signer cert info");
        goto cleanup;
    }
    if (!CryptMsgGetParam(msg, CMSG_SIGNER_CERT_INFO_PARAM, 0, cert_info, &cert_info_size)) {
        set_error(err, errlen, "CryptMsgGetParam(signer cert info data) failed (Win32 error %lu)",
                  (unsigned long)GetLastError());
        goto cleanup;
    }
    cert = CertFindCertificateInStore(store, X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0,
                                      CERT_FIND_SUBJECT_CERT, cert_info, NULL);
    if (!cert) {
        set_error(err, errlen, "CertFindCertificateInStore failed (Win32 error %lu)",
                  (unsigned long)GetLastError());
        goto cleanup;
    }

    DWORD simple_len = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, NULL, NULL, 0);
    if (simple_len > 1) {
        simple = (wchar_t *)calloc(simple_len, sizeof(wchar_t));
        if (simple) {
            CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, NULL, simple, simple_len);
        }
    }
    DWORD subject_len = CertNameToStrW(X509_ASN_ENCODING, &cert->pCertInfo->Subject,
                                       CERT_X500_NAME_STR, NULL, 0);
    if (subject_len > 1) {
        subject = (wchar_t *)calloc(subject_len, sizeof(wchar_t));
        if (subject) {
            CertNameToStrW(X509_ASN_ENCODING, &cert->pCertInfo->Subject, CERT_X500_NAME_STR,
                           subject, subject_len);
        }
    }
    if (simple) {
        wide_to_utf8(simple, signer_utf8, signer_len);
    }
    if ((!simple || simple[0] == L'\0') && subject) {
        wide_to_utf8(subject, signer_utf8, signer_len);
    }

    if (!wide_contains_icase_ascii(simple, expected_subject_substr) &&
        !wide_contains_icase_ascii(subject, expected_subject_substr)) {
        char signer_buf[512];
        wide_to_utf8(simple ? simple : subject, signer_buf, sizeof(signer_buf));
        set_error(err, errlen, "signer mismatch: found '%s'", signer_buf);
        result = 2;
        goto cleanup;
    }
    result = 0;

cleanup:
    if (simple) {
        free(simple);
    }
    if (subject) {
        free(subject);
    }
    if (cert_info) {
        free(cert_info);
    }
    if (cert) {
        CertFreeCertificateContext(cert);
    }
    if (msg) {
        CryptMsgClose(msg);
    }
    if (store) {
        CertCloseStore(store, 0);
    }
    close_trust_state(&wd);
    return result;
}

/* Launch an installer visibly with UAC elevation (ShellExecuteExW "runas"),
 * wait for it to exit (up to 30 minutes) and return its exit code.
 * Returns:
 *   0 process ran and exited (exit_code set; cancelled is 0)
 *   1 user cancelled the UAC elevation prompt (cancelled set to 1)
 *  -1 launch failed (err filled)
 *  -2 wait/exit-code query failed or timed out (err filled) */
int sawt_shell_execute_runas(const wchar_t *path, const wchar_t *workdir, DWORD *exit_code,
                             int *cancelled, char *err, size_t errlen)
{
    if (exit_code) {
        *exit_code = 0;
    }
    if (cancelled) {
        *cancelled = 0;
    }
    if (err && errlen > 0) {
        err[0] = '\0';
    }
    if (!path || !path[0]) {
        set_error_text(err, errlen, "empty installer path");
        return -1;
    }

    SHELLEXECUTEINFOW sei;
    memset(&sei, 0, sizeof(sei));
    sei.cbSize = sizeof(sei);
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.hwnd = NULL;
    sei.lpVerb = L"runas";
    sei.lpFile = path;
    sei.lpParameters = NULL;
    sei.lpDirectory = workdir;
    sei.nShow = SW_SHOWNORMAL;
    sei.hInstApp = NULL;

    if (!ShellExecuteExW(&sei)) {
        DWORD e = GetLastError();
        if (e == ERROR_CANCELLED) {
            if (cancelled) {
                *cancelled = 1;
            }
            set_error_text(err, errlen, "elevation request cancelled (ERROR_CANCELLED)");
            return 1;
        }
        set_error(err, errlen, "ShellExecuteExW failed (Win32 error %lu)",
                  (unsigned long)e);
        return -1;
    }
    if (!sei.hProcess) {
        set_error_text(err, errlen, "ShellExecuteExW returned no process handle");
        return -1;
    }

    const DWORD timeout_ms = 30u * 60u * 1000u;
    DWORD wait = WaitForSingleObject(sei.hProcess, timeout_ms);
    if (wait == WAIT_OBJECT_0) {
        DWORD code = 0;
        if (!GetExitCodeProcess(sei.hProcess, &code)) {
            set_error(err, errlen, "GetExitCodeProcess failed (Win32 error %lu)",
                      (unsigned long)GetLastError());
            CloseHandle(sei.hProcess);
            return -2;
        }
        if (exit_code) {
            *exit_code = code;
        }
        CloseHandle(sei.hProcess);
        return 0;
    }
    if (wait == WAIT_TIMEOUT) {
        set_error_text(err, errlen, "installer did not exit within 30 minutes");
    } else {
        set_error(err, errlen, "WaitForSingleObject failed (Win32 error %lu)",
                  (unsigned long)GetLastError());
    }
    CloseHandle(sei.hProcess);
    return -2;
}
