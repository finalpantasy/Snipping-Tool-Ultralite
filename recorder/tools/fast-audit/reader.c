/* Optional test adapter. The installed FFmpeg libraries decode the stream.
 * Only the decoded BGR0 rows are borrowed by the Rust test fixture. */
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/error.h>
#include <stdio.h>

typedef int (*visitor)(void *, const uint8_t *, int, int, int);

static int drain(AVCodecContext *codec, AVFrame *f, visitor check, void *user) {
    for (;;) {
        int error = avcodec_receive_frame(codec, f);
        if (error == AVERROR(EAGAIN) || error == AVERROR_EOF) return 0;
        if (error < 0) return error;
        if (f->format != AV_PIX_FMT_BGR0 || f->decode_error_flags ||
            (f->flags & AV_FRAME_FLAG_CORRUPT)) return AVERROR_INVALIDDATA;
        int valid = check(user, f->data[0], f->linesize[0], f->width, f->height);
        av_frame_unref(f);
        if (!valid) return AVERROR_INVALIDDATA;
    }
}

int read_video(const char *path, visitor check, void *user) {
    AVFormatContext *file = NULL;
    AVCodecContext *decoder = NULL;
    AVFrame *frame = NULL;
    AVPacket *pkt = NULL;
    const AVCodec *codec = NULL;
    int error = avformat_open_input(&file, path, NULL, NULL);
    if (error < 0) goto done;
    error = avformat_find_stream_info(file, NULL);
    if (error < 0) goto done;
    int video = av_find_best_stream(file, AVMEDIA_TYPE_VIDEO, -1, -1, &codec, 0);
    if (video < 0 || !codec || codec->id != AV_CODEC_ID_ZMBV || file->nb_streams != 1) {
        error = AVERROR_INVALIDDATA;
        goto done;
    }
    decoder = avcodec_alloc_context3(codec);
    frame = av_frame_alloc();
    pkt = av_packet_alloc();
    if (!decoder || !frame || !pkt) {
        error = AVERROR(ENOMEM);
        goto done;
    }
    error = avcodec_parameters_to_context(decoder, file->streams[video]->codecpar);
    if (error < 0) goto done;
    decoder->thread_count = 1;
    decoder->err_recognition = AV_EF_EXPLODE;
    error = avcodec_open2(decoder, codec, NULL);
    if (error < 0) goto done;

    while ((error = av_read_frame(file, pkt)) >= 0) {
        error = avcodec_send_packet(decoder, pkt);
        av_packet_unref(pkt);
        if (error < 0) goto done;
        error = drain(decoder, frame, check, user);
        if (error < 0) goto done;
    }
    if (error == AVERROR_EOF) {
        error = avcodec_send_packet(decoder, NULL);
        if (error >= 0) error = drain(decoder, frame, check, user);
    }

done:
    av_packet_free(&pkt);
    av_frame_free(&frame);
    avcodec_free_context(&decoder);
    avformat_close_input(&file);
    if (error < 0) fprintf(stderr, "Decoder: %s\n", av_err2str(error));
    return error;
}
