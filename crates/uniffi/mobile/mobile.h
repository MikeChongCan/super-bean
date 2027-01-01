#pragma once
#include <stddef.h>
#include <stdint.h>

// Strings are UTF-8. NULL means success. Copy errors before the next call on this thread.
// Prestart reserves the worker. Its owner must wait before sending, or end early.
// A failed wait releases the reservation.
const char *bc_prestart(const char *home, const char *compat, const char *plugins, uint64_t deadline_ms);
const char *bc_wait_ready(void);
// Begin is the synchronous equivalent of prestart and wait.
const char *bc_begin(const char *home, const char *compat, const char *plugins, uint64_t deadline_ms);
const char *bc_send(const uint8_t *bytes, size_t len);
// A successful poll with NULL bytes means pending. Free each non-NULL frame once.
const char *bc_poll(uint64_t timeout_ms, uint8_t **bytes, size_t *len);
void bc_free(uint8_t *bytes, size_t len);
void bc_end(void);
// The Android worker transfers ownership of both descriptors.
int bc_serve(int read_fd, int write_fd, const char *home, const char *compat, const char *plugins);
