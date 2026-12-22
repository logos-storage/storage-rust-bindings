#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "libstorage.h"

// The storage_ctx_* functions of libstorage are static inline, so Rust cannot
// call them. bridge.c wraps each one into a function that Rust can call.
//
// `ctx` is the StorageCtx* that bridge_create gives to c_create_callback.
// `resp` is the id of a CallbackFuture, see src/callback.rs: the reply reaches
// c_callback with it. A non-zero return means the call failed and c_callback
// has already received the error.

int bridge_create(const char* configJson, void* resp);
// Synchronous: once it returns 0, no callback and no event fires again.
int bridge_destroy(void* ctx);

int bridge_start(void* ctx, void* resp);
int bridge_stop(void* ctx, void* resp);
int bridge_repo(void* ctx, void* resp);
int bridge_spr(void* ctx, void* resp);
int bridge_peer_id(void* ctx, void* resp);
int bridge_get_metrics(void* ctx, void* resp);

int bridge_debug(void* ctx, void* resp);
int bridge_peer_debug(void* ctx, const char* peerId, void* resp);
int bridge_log_level(void* ctx, const char* logLevel, void* resp);

int bridge_connect(void* ctx, const char* peerId, const char** peerAddresses, size_t peerAddressesLen, void* resp);

int bridge_upload_init(void* ctx, const char* filepath, uint64_t chunkSize, bool advertise, void* resp);
int bridge_upload_chunk(void* ctx, const char* sessionId, const uint8_t* chunk, size_t len, void* resp);
int bridge_upload_finalize(void* ctx, const char* sessionId, void* resp);
int bridge_upload_cancel(void* ctx, const char* sessionId, void* resp);
int bridge_upload_file(void* ctx, const char* sessionId, void* resp);

int bridge_download_init(void* ctx, const char* cid, uint64_t chunkSize, bool local, bool isPrivate, bool advertise, void* resp);
// The reply is the chunk as bytes, empty at the end of the content.
int bridge_download_chunk(void* ctx, const char* cid, void* resp);
int bridge_download_stream(void* ctx, const char* cid, uint64_t chunkSize, const char* filepath, void* resp);
int bridge_download_cancel(void* ctx, const char* cid, void* resp);
int bridge_download_manifest(void* ctx, const char* cid, bool isPrivate, bool advertise, void* resp);

int bridge_list(void* ctx, void* resp);
int bridge_space(void* ctx, void* resp);
int bridge_delete(void* ctx, const char* cid, void* resp);
int bridge_fetch(void* ctx, const char* cid, bool isPrivate, bool advertise, void* resp);
int bridge_exists(void* ctx, const char* cid, void* resp);
int bridge_get_advertise(void* ctx, const char* cid, void* resp);
int bridge_set_advertise(void* ctx, const char* cid, bool advertise, void* resp);

int bridge_name_publish(void* ctx, const char* label, const char* cid, uint64_t seqnum, void* resp);
int bridge_name_stop_publishing(void* ctx, const char* label, void* resp);
int bridge_name_list(void* ctx, void* resp);
int bridge_name_refresh(void* ctx, const char* nameKey, const char* record, void* resp);
int bridge_name_resolve(void* ctx, const char* nameKey, void* resp);
int bridge_name_is_key(void* ctx, const char* nameKey, void* resp);
int bridge_name_resolve_key(void* ctx, const char* peerId, const char* label, void* resp);

// The download events reach c_on_download_chunk and c_on_download_done,
// see src/events.rs, with `userData`. They return 0 on failure.
uint64_t bridge_add_download_chunk_listener(void* ctx, void* userData);
uint64_t bridge_add_download_done_listener(void* ctx, void* userData);
