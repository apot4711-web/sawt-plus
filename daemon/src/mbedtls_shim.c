/* Tiny C shim around system mbedTLS for the Rust TLS client.
 * Owns all mbedTLS structs/sizes and exposes only opaque pointers and byte
 * buffers, so Rust never guesses struct layouts or allocates opaque buffers. */

#ifndef _WIN32
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#if defined(_WIN32)
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#else
#include <sys/socket.h>
#endif

#include <mbedtls/build_info.h>
#include <mbedtls/ctr_drbg.h>
#include <mbedtls/entropy.h>
#include <mbedtls/error.h>
#include <mbedtls/net_sockets.h>
#include <mbedtls/sha256.h>
#include <mbedtls/ssl.h>
#include <mbedtls/version.h>
#include <mbedtls/x509_crt.h>

#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif

#if defined(_WIN32)
static INIT_ONCE sawt_wsa_once = INIT_ONCE_STATIC_INIT;
static BOOL CALLBACK sawt_wsa_init(PINIT_ONCE once, PVOID param, PVOID *ctx)
{
    (void)once;
    (void)param;
    (void)ctx;
    WSADATA data;
    return WSAStartup(MAKEWORD(2, 2), &data) == 0;
}
static void sawt_ensure_wsa(void)
{
    InitOnceExecuteOnce(&sawt_wsa_once, sawt_wsa_init, NULL, NULL);
}
#endif

typedef struct sawt_tls_ctx {
    mbedtls_ssl_context ssl;
    mbedtls_ssl_config conf;
    mbedtls_entropy_context entropy;
    mbedtls_ctr_drbg_context drbg;
    int ssl_inited;
    int conf_inited;
    int entropy_inited;
    int drbg_inited;
    int setup_done;
} sawt_tls_ctx;

static int sawt_ssl_send(void *ctx, const unsigned char *buf, size_t len)
{
#if defined(_WIN32)
    SOCKET fd = (SOCKET)(uintptr_t)ctx;
    for (;;) {
        int n = send(fd, (const char *)buf, (int)len, 0);
        if (n >= 0) {
            return n;
        }
        int err = WSAGetLastError();
        if (err == WSAEINTR) {
            continue;
        }
        if (err == WSAEWOULDBLOCK) {
            return MBEDTLS_ERR_SSL_WANT_WRITE;
        }
        return MBEDTLS_ERR_NET_SEND_FAILED;
    }
#else
    int fd = (int)(intptr_t)ctx;
    for (;;) {
        ssize_t n = send(fd, buf, len, MSG_NOSIGNAL);
        if (n >= 0) {
            return (int)n;
        }
        if (errno == EINTR) {
            continue;
        }
        if (errno == EAGAIN || errno == EWOULDBLOCK) {
            return MBEDTLS_ERR_SSL_WANT_WRITE;
        }
        return MBEDTLS_ERR_NET_SEND_FAILED;
    }
#endif
}

static int sawt_ssl_recv(void *ctx, unsigned char *buf, size_t len)
{
#if defined(_WIN32)
    SOCKET fd = (SOCKET)(uintptr_t)ctx;
    for (;;) {
        int n = recv(fd, (char *)buf, (int)len, 0);
        if (n >= 0) {
            return n;
        }
        int err = WSAGetLastError();
        if (err == WSAEINTR) {
            continue;
        }
        if (err == WSAEWOULDBLOCK) {
            return MBEDTLS_ERR_SSL_WANT_READ;
        }
        return MBEDTLS_ERR_NET_RECV_FAILED;
    }
#else
    int fd = (int)(intptr_t)ctx;
    for (;;) {
        ssize_t n = recv(fd, buf, len, 0);
        if (n >= 0) {
            return (int)n;
        }
        if (errno == EINTR) {
            continue;
        }
        if (errno == EAGAIN || errno == EWOULDBLOCK) {
            return MBEDTLS_ERR_SSL_WANT_READ;
        }
        return MBEDTLS_ERR_NET_RECV_FAILED;
    }
#endif
}

void sawt_tls_free(void *opaque)
{
    sawt_tls_ctx *ctx = (sawt_tls_ctx *)opaque;
    if (ctx == NULL) {
        return;
    }
    if (ctx->ssl_inited) {
        mbedtls_ssl_free(&ctx->ssl);
    }
    if (ctx->conf_inited) {
        mbedtls_ssl_config_free(&ctx->conf);
    }
    if (ctx->drbg_inited) {
        mbedtls_ctr_drbg_free(&ctx->drbg);
    }
    if (ctx->entropy_inited) {
        mbedtls_entropy_free(&ctx->entropy);
    }
    free(ctx);
}

int sawt_tls_version_check(char *errbuf, size_t errlen)
{
    char runtime[32];
    memset(runtime, 0, sizeof(runtime));
    mbedtls_version_get_string(runtime);
    if (strcmp(runtime, MBEDTLS_VERSION_STRING) != 0) {
        if (errbuf != NULL && errlen > 0) {
            snprintf(errbuf, errlen,
                     "mbedTLS runtime version %s does not match compiled %s",
                     runtime, MBEDTLS_VERSION_STRING);
        }
        return -1;
    }
    return 0;
}

void *sawt_tls_new(void)
{
#if defined(_WIN32)
    sawt_ensure_wsa();
#endif
    if (sawt_tls_version_check(NULL, 0) != 0) {
        return NULL;
    }
    sawt_tls_ctx *ctx = (sawt_tls_ctx *)calloc(1, sizeof(*ctx));
    if (ctx == NULL) {
        return NULL;
    }
    mbedtls_ssl_init(&ctx->ssl);
    ctx->ssl_inited = 1;
    mbedtls_ssl_config_init(&ctx->conf);
    ctx->conf_inited = 1;
    mbedtls_entropy_init(&ctx->entropy);
    ctx->entropy_inited = 1;
    mbedtls_ctr_drbg_init(&ctx->drbg);
    ctx->drbg_inited = 1;
    static const unsigned char pers[] = "sawt-plus-rust-tls";
    int ret = mbedtls_ctr_drbg_seed(&ctx->drbg, mbedtls_entropy_func,
                                    &ctx->entropy, pers, sizeof(pers) - 1);
    if (ret != 0) {
        sawt_tls_free(ctx);
        return NULL;
    }
    return ctx;
}

int sawt_tls_setup(void *opaque, const char *hostname, intptr_t fd)
{
    sawt_tls_ctx *ctx = (sawt_tls_ctx *)opaque;
    if (ctx == NULL || ctx->setup_done) {
        return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
    }
    int ret = mbedtls_ssl_config_defaults(&ctx->conf, MBEDTLS_SSL_IS_CLIENT,
                                          MBEDTLS_SSL_TRANSPORT_STREAM,
                                          MBEDTLS_SSL_PRESET_DEFAULT);
    if (ret != 0) {
        return ret;
    }
    mbedtls_ssl_conf_min_tls_version(&ctx->conf, MBEDTLS_SSL_VERSION_TLS1_2);
    mbedtls_ssl_conf_max_tls_version(&ctx->conf, MBEDTLS_SSL_VERSION_TLS1_3);
    mbedtls_ssl_conf_authmode(&ctx->conf, MBEDTLS_SSL_VERIFY_NONE);
    mbedtls_ssl_conf_rng(&ctx->conf, mbedtls_ctr_drbg_random, &ctx->drbg);
    ret = mbedtls_ssl_setup(&ctx->ssl, &ctx->conf);
    if (ret != 0) {
        return ret;
    }
    if (hostname != NULL && hostname[0] != '\0') {
        ret = mbedtls_ssl_set_hostname(&ctx->ssl, hostname);
        if (ret != 0) {
            return ret;
        }
    }
    mbedtls_ssl_set_bio(&ctx->ssl, (void *)(intptr_t)fd, sawt_ssl_send,
                        sawt_ssl_recv, NULL);
    ctx->setup_done = 1;
    return 0;
}

int sawt_tls_handshake(void *opaque)
{
    sawt_tls_ctx *ctx = (sawt_tls_ctx *)opaque;
    if (ctx == NULL || !ctx->setup_done) {
        return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
    }
    return mbedtls_ssl_handshake(&ctx->ssl);
}

int sawt_tls_read(void *opaque, unsigned char *buf, size_t len)
{
    sawt_tls_ctx *ctx = (sawt_tls_ctx *)opaque;
    if (ctx == NULL || !ctx->setup_done) {
        return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
    }
    return mbedtls_ssl_read(&ctx->ssl, buf, len);
}

int sawt_tls_write(void *opaque, const unsigned char *buf, size_t len)
{
    sawt_tls_ctx *ctx = (sawt_tls_ctx *)opaque;
    if (ctx == NULL || !ctx->setup_done) {
        return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
    }
    return mbedtls_ssl_write(&ctx->ssl, buf, len);
}

int sawt_tls_close_notify(void *opaque)
{
    sawt_tls_ctx *ctx = (sawt_tls_ctx *)opaque;
    if (ctx == NULL || !ctx->setup_done) {
        return 0;
    }
    return mbedtls_ssl_close_notify(&ctx->ssl);
}

int sawt_tls_peer_fingerprint_sha256(void *opaque, unsigned char out[32])
{
    sawt_tls_ctx *ctx = (sawt_tls_ctx *)opaque;
    if (ctx == NULL || !ctx->setup_done || out == NULL) {
        return -1;
    }
    const mbedtls_x509_crt *crt = mbedtls_ssl_get_peer_cert(&ctx->ssl);
    if (crt == NULL || crt->raw.p == NULL || crt->raw.len == 0) {
        return -1;
    }
    int ret = mbedtls_sha256(crt->raw.p, crt->raw.len, out, 0);
    return ret == 0 ? 0 : -2;
}

void sawt_tls_strerror(int errnum, char *buffer, size_t buflen)
{
    if (buffer == NULL || buflen == 0) {
        return;
    }
    mbedtls_strerror(errnum, buffer, buflen);
}
