#include <string.h>
#include "bridge.h"

// Rust functions that receive the replies, see src/callback.rs
extern void c_callback(int ret, const char* msg, size_t len, void* resp);
extern void c_create_callback(void* ctx, void* resp);

// Rust functions that receive the node events, see src/events.rs
extern void c_on_download_chunk(const char* cid, const uint8_t* data, size_t len, void* userData);
extern void c_on_download_done(const char* cid, const char* error, void* userData);

// libstorage owns the reply and the error message only during the callback.
// The Rust callbacks copy them before they return.

static void replyError(const char* errMsg, void* resp) {
    c_callback(RET_ERR, errMsg, errMsg != NULL ? strlen(errMsg) : 0, resp);
}

static void onCreateReply(int errCode, StorageCtx* ctx, const char* errMsg, void* resp) {
    if (errCode != RET_OK) {
        replyError(errMsg, resp);
        return;
    }

    c_create_callback(ctx, resp);
}

static void onStringReply(int errCode, const char* const* reply, const char* errMsg, void* resp) {
    if (errCode != RET_OK) {
        replyError(errMsg, resp);
        return;
    }

    const char* msg = (reply != NULL && *reply != NULL) ? *reply : "";
    c_callback(RET_OK, msg, strlen(msg), resp);
}

static void onBytesReply(int errCode, const NimFfiBytes* reply, const char* errMsg, void* resp) {
    if (errCode != RET_OK) {
        replyError(errMsg, resp);
        return;
    }

    if (reply == NULL || reply->data == NULL) {
        c_callback(RET_OK, "", 0, resp);
        return;
    }

    c_callback(RET_OK, (const char*) reply->data, reply->len, resp);
}

static void onDownloadChunkEvent(const OnDownloadChunkPayload* evt, void* userData) {
    c_on_download_chunk(evt->cid, evt->data.data, evt->data.len, userData);
}

static void onDownloadDoneEvent(const OnDownloadDonePayload* evt, void* userData) {
    c_on_download_done(evt->cid, evt->error, userData);
}

int bridge_create(const char* configJson, void* resp) {
    return storage_ctx_create(configJson, onCreateReply, resp);
}

int bridge_destroy(void* ctx) {
    return storage_ctx_destroy((StorageCtx*) ctx);
}

int bridge_start(void* ctx, void* resp) {
    return storage_ctx_start((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_stop(void* ctx, void* resp) {
    return storage_ctx_stop((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_repo(void* ctx, void* resp) {
    return storage_ctx_repo((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_spr(void* ctx, void* resp) {
    return storage_ctx_spr((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_peer_id(void* ctx, void* resp) {
    return storage_ctx_peer_id((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_get_metrics(void* ctx, void* resp) {
    return storage_ctx_get_metrics((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_debug(void* ctx, void* resp) {
    return storage_ctx_debug((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_peer_debug(void* ctx, const char* peerId, void* resp) {
    return storage_ctx_peer_debug((StorageCtx*) ctx, peerId, onStringReply, resp);
}

int bridge_log_level(void* ctx, const char* logLevel, void* resp) {
    return storage_ctx_log_level((StorageCtx*) ctx, logLevel, onStringReply, resp);
}

int bridge_connect(void* ctx, const char* peerId, const char** peerAddresses, size_t peerAddressesLen, void* resp) {
    StorageSeq_Str addresses = { peerAddresses, peerAddressesLen };
    return storage_ctx_connect((StorageCtx*) ctx, peerId, &addresses, onStringReply, resp);
}

int bridge_upload_init(void* ctx, const char* filepath, uint64_t chunkSize, bool advertise, void* resp) {
    return storage_ctx_upload_init((StorageCtx*) ctx, filepath, chunkSize, advertise, onStringReply, resp);
}

int bridge_upload_chunk(void* ctx, const char* sessionId, const uint8_t* chunk, size_t len, void* resp) {
    // The request only reads the chunk while it encodes it
    NimFfiBytes data = { (uint8_t*) chunk, len };
    return storage_ctx_upload_chunk((StorageCtx*) ctx, sessionId, &data, onStringReply, resp);
}

int bridge_upload_finalize(void* ctx, const char* sessionId, void* resp) {
    return storage_ctx_upload_finalize((StorageCtx*) ctx, sessionId, onStringReply, resp);
}

int bridge_upload_cancel(void* ctx, const char* sessionId, void* resp) {
    return storage_ctx_upload_cancel((StorageCtx*) ctx, sessionId, onStringReply, resp);
}

int bridge_upload_file(void* ctx, const char* sessionId, void* resp) {
    return storage_ctx_upload_file((StorageCtx*) ctx, sessionId, onStringReply, resp);
}

int bridge_download_init(void* ctx, const char* cid, uint64_t chunkSize, bool local, bool isPrivate, bool advertise, void* resp) {
    return storage_ctx_download_init((StorageCtx*) ctx, cid, chunkSize, local, isPrivate, advertise, onStringReply, resp);
}

int bridge_download_chunk(void* ctx, const char* cid, void* resp) {
    return storage_ctx_download_chunk((StorageCtx*) ctx, cid, onBytesReply, resp);
}

int bridge_download_stream(void* ctx, const char* cid, uint64_t chunkSize, const char* filepath, void* resp) {
    return storage_ctx_download_stream((StorageCtx*) ctx, cid, chunkSize, filepath, onStringReply, resp);
}

int bridge_download_cancel(void* ctx, const char* cid, void* resp) {
    return storage_ctx_download_cancel((StorageCtx*) ctx, cid, onStringReply, resp);
}

int bridge_download_manifest(void* ctx, const char* cid, bool isPrivate, bool advertise, void* resp) {
    return storage_ctx_download_manifest((StorageCtx*) ctx, cid, isPrivate, advertise, onStringReply, resp);
}

int bridge_list(void* ctx, void* resp) {
    return storage_ctx_list((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_space(void* ctx, void* resp) {
    return storage_ctx_space((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_delete(void* ctx, const char* cid, void* resp) {
    return storage_ctx_delete((StorageCtx*) ctx, cid, onStringReply, resp);
}

int bridge_fetch(void* ctx, const char* cid, bool isPrivate, bool advertise, void* resp) {
    return storage_ctx_fetch((StorageCtx*) ctx, cid, isPrivate, advertise, onStringReply, resp);
}

int bridge_exists(void* ctx, const char* cid, void* resp) {
    return storage_ctx_exists((StorageCtx*) ctx, cid, onStringReply, resp);
}

int bridge_get_advertise(void* ctx, const char* cid, void* resp) {
    return storage_ctx_get_advertise((StorageCtx*) ctx, cid, onStringReply, resp);
}

int bridge_set_advertise(void* ctx, const char* cid, bool advertise, void* resp) {
    return storage_ctx_set_advertise((StorageCtx*) ctx, cid, advertise, onStringReply, resp);
}

int bridge_name_publish(void* ctx, const char* label, const char* cid, uint64_t seqnum, void* resp) {
    return storage_ctx_name_publish((StorageCtx*) ctx, label, cid, seqnum, onStringReply, resp);
}

int bridge_name_stop_publishing(void* ctx, const char* label, void* resp) {
    return storage_ctx_name_stop_publishing((StorageCtx*) ctx, label, onStringReply, resp);
}

int bridge_name_list(void* ctx, void* resp) {
    return storage_ctx_name_list((StorageCtx*) ctx, onStringReply, resp);
}

int bridge_name_refresh(void* ctx, const char* nameKey, const char* record, void* resp) {
    return storage_ctx_name_refresh((StorageCtx*) ctx, nameKey, record, onStringReply, resp);
}

int bridge_name_resolve(void* ctx, const char* nameKey, void* resp) {
    return storage_ctx_name_resolve((StorageCtx*) ctx, nameKey, onStringReply, resp);
}

int bridge_name_is_key(void* ctx, const char* nameKey, void* resp) {
    return storage_ctx_name_is_key((StorageCtx*) ctx, nameKey, onStringReply, resp);
}

int bridge_name_resolve_key(void* ctx, const char* peerId, const char* label, void* resp) {
    return storage_ctx_name_resolve_key((StorageCtx*) ctx, peerId, label, onStringReply, resp);
}

uint64_t bridge_add_download_chunk_listener(void* ctx, void* userData) {
    return storage_ctx_add_on_download_chunk_listener((StorageCtx*) ctx, onDownloadChunkEvent, userData);
}

uint64_t bridge_add_download_done_listener(void* ctx, void* userData) {
    return storage_ctx_add_on_download_done_listener((StorageCtx*) ctx, onDownloadDoneEvent, userData);
}
