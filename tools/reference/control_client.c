// Smoke test linking the pinned, unmodified C Archive client.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#include "aeronc.h"
#include "client/aeron_archive.h"

static void check(int result)
{
    if (result < 0)
    {
        fprintf(stderr, "%s\n", aeron_errmsg());
        exit(EXIT_FAILURE);
    }
}

static void descriptor(aeron_archive_recording_descriptor_t *entry, void *opaque)
{
    int *valid = opaque;
    *valid = entry->recording_id == 0 && entry->start_position == 0 && entry->stop_position == 64;
}

int main(int argc, char **argv)
{
    if (argc != 2)
    {
        return EXIT_FAILURE;
    }
    aeron_archive_context_t *context;
    aeron_archive_t *archive = NULL;
    check(aeron_archive_context_init(&context));
    check(aeron_archive_context_set_aeron_directory_name(context, argv[1]));
    check(aeron_archive_context_set_control_request_channel(context, "aeron:ipc"));
    check(aeron_archive_context_set_control_request_stream_id(context, 10));
    check(aeron_archive_context_set_control_response_channel(context, "aeron:ipc"));
    check(aeron_archive_context_set_control_response_stream_id(context, 41));
    check(aeron_archive_connect(&archive, context));

    int valid = 0;
    int32_t count = 0;
    int64_t position = -1;
    check(aeron_archive_list_recording(&count, archive, 0, descriptor, &valid));
    check(aeron_archive_get_stop_position(&position, archive, 0));
    int result = count == 1 && valid && position == 64 ? EXIT_SUCCESS : EXIT_FAILURE;
    aeron_archive_close(archive);
    aeron_archive_context_close(context);
    return result;
}
