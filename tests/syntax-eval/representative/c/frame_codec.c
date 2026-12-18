/* Length-prefixed binary protocol with CRC validation and streaming decoding. */
#include <assert.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#define FRAME_MAGIC UINT8_C(0xA7)
#define FRAME_MAX 512u
#define FRAME_HEADER 3u
#define CRC_POLY UINT32_C(0xEDB88320)

typedef enum { WAIT_MAGIC, WAIT_LENGTH, WAIT_BODY, WAIT_CRC } DecodeState;
typedef struct {
    DecodeState state;
    uint8_t bytes[FRAME_MAX];
    size_t count;
    size_t length;
    uint32_t expected_crc;
    unsigned crc_shift;
} Decoder;

typedef void (*FrameHandler)(const uint8_t *bytes, size_t length, void *context);

static uint32_t crc32(const uint8_t *bytes, size_t length) {
    uint32_t crc = UINT32_MAX;
    for (size_t index = 0; index < length; ++index) {
        crc ^= bytes[index];
        for (unsigned bit = 0; bit < 8; ++bit) {
            const uint32_t mask = -(crc & 1u);
            crc = (crc >> 1u) ^ (CRC_POLY & mask);
        }
    }
    return ~crc;
}

static void reset_decoder(Decoder *decoder) {
    *decoder = (Decoder){ .state = WAIT_MAGIC };
}

static bool encode_frame(const uint8_t *payload, size_t length, uint8_t *out,
                         size_t capacity, size_t *written) {
    if (length == 0 || length > FRAME_MAX || capacity < FRAME_HEADER + length + 4) {
        return false;
    }
    out[0] = FRAME_MAGIC;
    out[1] = (uint8_t)(length >> 8u);
    out[2] = (uint8_t)length;
    memcpy(out + FRAME_HEADER, payload, length);
    const uint32_t crc = crc32(payload, length);
    for (unsigned index = 0; index < 4; ++index) {
        out[FRAME_HEADER + length + index] = (uint8_t)(crc >> (8u * index));
    }
    *written = FRAME_HEADER + length + 4;
    return true;
}

static void push_byte(Decoder *decoder, uint8_t byte, FrameHandler handler, void *context) {
    switch (decoder->state) {
    case WAIT_MAGIC:
        if (byte == FRAME_MAGIC) decoder->state = WAIT_LENGTH;
        break;
    case WAIT_LENGTH:
        decoder->length = (decoder->length << 8u) | byte;
        if (++decoder->count == 2) {
            decoder->count = 0;
            if (decoder->length == 0 || decoder->length > FRAME_MAX) reset_decoder(decoder);
            else decoder->state = WAIT_BODY;
        }
        break;
    case WAIT_BODY:
        decoder->bytes[decoder->count++] = byte;
        if (decoder->count == decoder->length) decoder->state = WAIT_CRC;
        break;
    case WAIT_CRC:
        decoder->expected_crc |= ((uint32_t)byte << decoder->crc_shift);
        decoder->crc_shift += 8;
        if (decoder->crc_shift == 32) {
            if (decoder->expected_crc == crc32(decoder->bytes, decoder->length)) {
                handler(decoder->bytes, decoder->length, context);
            }
            reset_decoder(decoder);
        }
        break;
    }
}

static void print_frame(const uint8_t *bytes, size_t length, void *context) {
    unsigned *received = context;
    ++*received;
    printf("frame %u (%zu bytes): %.*s\n", *received, length, (int)length, (const char *)bytes);
}

int main(void) {
    static const uint8_t message[] = "sensor=北区; status=ready";
    uint8_t wire[FRAME_HEADER + FRAME_MAX + 4];
    size_t length = 0;
    Decoder decoder = {0};
    unsigned received = 0;
    assert(encode_frame(message, sizeof(message) - 1, wire, sizeof(wire), &length));
    for (size_t index = 0; index < length; ++index) push_byte(&decoder, wire[index], print_frame, &received);
    assert(received == 1);
    wire[5] ^= UINT8_C(0x11); /* Validate corrupted payload handling. */
    for (size_t index = 0; index < length; ++index) push_byte(&decoder, wire[index], print_frame, &received);
    assert(received == 1);
    return 0;
}
