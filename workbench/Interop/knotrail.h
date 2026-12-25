#ifndef KNOTRAIL_BRIDGE_H
#define KNOTRAIL_BRIDGE_H
typedef struct KtSession KtSession;
// One owner per session. Calls must be serialized by the caller.
KtSession *kt_new(void);
void kt_drop(KtSession *session);
// UTF-8 JSON request, owned UTF-8 JSON response. Release once using kt_free.
char *kt_request(KtSession *session, const char *request);
void kt_free(char *response);
#endif
