#include <stddef.h>
#include <stdint.h>
#include <string.h>

#include "mbedtls/ctr_drbg.h"
#include "mbedtls/entropy.h"
#include "mbedtls/pk.h"
#include "mbedtls/platform_util.h"
#include "mbedtls/sha256.h"
#include "mbedtls/x509_crt.h"

int esp32os_hati_generate_identity(
    const uint8_t ip[4],
    unsigned char *certificate,
    size_t certificate_capacity,
    size_t *certificate_len,
    unsigned char *private_key,
    size_t private_key_capacity,
    size_t *private_key_len,
    unsigned char fingerprint[32])
{
    if (ip == NULL || certificate == NULL || private_key == NULL ||
        certificate_len == NULL || private_key_len == NULL || fingerprint == NULL) {
        return -1;
    }

    mbedtls_pk_context key;
    mbedtls_entropy_context entropy;
    mbedtls_ctr_drbg_context drbg;
    mbedtls_x509write_cert writer;
    mbedtls_x509_crt parsed;
    mbedtls_x509_san_list san = {0};
    unsigned char serial[16];
    static const unsigned char personalization[] = "ESP32-OS HATi HTTPS";
    int result = -1;

    mbedtls_pk_init(&key);
    mbedtls_entropy_init(&entropy);
    mbedtls_ctr_drbg_init(&drbg);
    mbedtls_x509write_crt_init(&writer);
    mbedtls_x509_crt_init(&parsed);

    int rc = mbedtls_ctr_drbg_seed(
        &drbg,
        mbedtls_entropy_func,
        &entropy,
        personalization,
        sizeof(personalization) - 1);
    if (rc != 0) {
        result = rc;
        goto cleanup;
    }

    rc = mbedtls_pk_setup(&key, mbedtls_pk_info_from_type(MBEDTLS_PK_ECKEY));
    if (rc == 0) {
        rc = mbedtls_ecp_gen_key(
            MBEDTLS_ECP_DP_SECP256R1,
            mbedtls_pk_ec(key),
            mbedtls_ctr_drbg_random,
            &drbg);
    }
    if (rc != 0) {
        result = rc;
        goto cleanup;
    }

    mbedtls_x509write_crt_set_version(&writer, MBEDTLS_X509_CRT_VERSION_3);
    mbedtls_x509write_crt_set_md_alg(&writer, MBEDTLS_MD_SHA256);
    mbedtls_x509write_crt_set_subject_key(&writer, &key);
    mbedtls_x509write_crt_set_issuer_key(&writer, &key);
    rc = mbedtls_x509write_crt_set_subject_name(&writer, "CN=ESP32-OS HATi Admin");
    if (rc == 0) {
        rc = mbedtls_x509write_crt_set_issuer_name(&writer, "CN=ESP32-OS HATi Admin");
    }
    if (rc != 0) {
        result = rc;
        goto cleanup;
    }

    rc = mbedtls_ctr_drbg_random(&drbg, serial, sizeof(serial));
    if (rc != 0) {
        result = rc;
        goto cleanup;
    }
    serial[0] &= 0x7f;
    serial[sizeof(serial) - 1] |= 1;
    rc = mbedtls_x509write_crt_set_serial_raw(&writer, serial, sizeof(serial));
    if (rc != 0) {
        result = rc;
        goto cleanup;
    }

    rc = mbedtls_x509write_crt_set_validity(&writer, "20200101000000", "20491231235959");
    if (rc == 0) {
        rc = mbedtls_x509write_crt_set_basic_constraints(&writer, 0, -1);
    }
    if (rc == 0) {
        rc = mbedtls_x509write_crt_set_key_usage(&writer, MBEDTLS_X509_KU_DIGITAL_SIGNATURE);
    }
    if (rc != 0) {
        result = rc;
        goto cleanup;
    }

    san.node.type = MBEDTLS_X509_SAN_IP_ADDRESS;
    san.node.san.unstructured_name.p = (unsigned char *)ip;
    san.node.san.unstructured_name.len = 4;
    rc = mbedtls_x509write_crt_set_subject_alternative_name(&writer, &san);
    if (rc != 0) {
        result = rc;
        goto cleanup;
    }

    rc = mbedtls_pk_write_key_pem(&key, private_key, private_key_capacity);
    if (rc == 0) {
        rc = mbedtls_x509write_crt_pem(
            &writer,
            certificate,
            certificate_capacity,
            mbedtls_ctr_drbg_random,
            &drbg);
    }
    if (rc != 0) {
        result = rc;
        goto cleanup;
    }

    *private_key_len = strnlen((const char *)private_key, private_key_capacity);
    *certificate_len = strnlen((const char *)certificate, certificate_capacity);
    if (*private_key_len == private_key_capacity || *certificate_len == certificate_capacity) {
        result = -2;
        goto cleanup;
    }

    rc = mbedtls_x509_crt_parse(&parsed, certificate, *certificate_len + 1);
    if (rc == 0) {
        rc = mbedtls_sha256(parsed.raw.p, parsed.raw.len, fingerprint, 0);
    }
    result = rc;

cleanup:
    mbedtls_x509_crt_free(&parsed);
    mbedtls_x509write_crt_free(&writer);
    mbedtls_ctr_drbg_free(&drbg);
    mbedtls_entropy_free(&entropy);
    mbedtls_pk_free(&key);
    mbedtls_platform_zeroize(serial, sizeof(serial));
    if (result != 0) {
        mbedtls_platform_zeroize(private_key, private_key_capacity);
        mbedtls_platform_zeroize(certificate, certificate_capacity);
    }
    return result;
}
