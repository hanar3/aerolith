#include <stdio.h>
#include <stdlib.h>

#include "authConnectRequest.h"
#include "controlResponse.h"

static void print_vector(int template_id, const char *fields, const char *bytes, size_t length)
{
    printf("101\t%d\t%s\t", template_id, fields);
    for (size_t i = 0; i < length; ++i)
    {
        printf("%02x", (unsigned char)bytes[i]);
    }
    puts("");
}

int main(void)
{
    char request_bytes[256] = { 0 };
    struct io_aeron_archive_codecs_authConnectRequest request;
    struct io_aeron_archive_codecs_messageHeader header;
    io_aeron_archive_codecs_authConnectRequest_wrap_and_apply_header(
        &request, request_bytes, 0, sizeof(request_bytes), &header);
    io_aeron_archive_codecs_authConnectRequest_set_correlationId(&request, 17);
    io_aeron_archive_codecs_authConnectRequest_set_responseStreamId(&request, 18);
    io_aeron_archive_codecs_authConnectRequest_set_version(&request, 19);
    if (!io_aeron_archive_codecs_authConnectRequest_put_responseChannel(&request, "a!~", 3) ||
        !io_aeron_archive_codecs_authConnectRequest_put_encodedCredentials(&request, "b!~", 3) ||
        !io_aeron_archive_codecs_authConnectRequest_put_clientInfo(&request, "c!~", 3))
    {
        return EXIT_FAILURE;
    }
    print_vector(io_aeron_archive_codecs_authConnectRequest_sbe_template_id(), "17,18,19",
        request_bytes, io_aeron_archive_codecs_authConnectRequest_encoded_length(&request) + 8);

    char response_bytes[256] = { 0 };
    struct io_aeron_archive_codecs_controlResponse response;
    io_aeron_archive_codecs_controlResponse_wrap_and_apply_header(
        &response, response_bytes, 0, sizeof(response_bytes), &header);
    io_aeron_archive_codecs_controlResponse_set_controlSessionId(&response, 17);
    io_aeron_archive_codecs_controlResponse_set_correlationId(&response, 18);
    io_aeron_archive_codecs_controlResponse_set_relevantId(&response, 19);
    io_aeron_archive_codecs_controlResponse_set_code(&response, io_aeron_archive_codecs_controlResponseCode_OK);
    io_aeron_archive_codecs_controlResponse_set_version(&response, 21);
    if (!io_aeron_archive_codecs_controlResponse_put_errorMessage(&response, "a!~", 3))
    {
        return EXIT_FAILURE;
    }
    print_vector(io_aeron_archive_codecs_controlResponse_sbe_template_id(), "17,18,19,0,21",
        response_bytes, io_aeron_archive_codecs_controlResponse_encoded_length(&response) + 8);
    return EXIT_SUCCESS;
}
