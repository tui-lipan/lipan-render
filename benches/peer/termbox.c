// Consume runs exported by grid.rs. Only paint and tb_present are timed.
#define _GNU_SOURCE
#define _DARWIN_C_SOURCE
#include <assert.h>
#include <limits.h>
#include <locale.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <util.h>
#else
#include <pty.h>
#endif

#define TB_OPT_ATTR_W 32
#define TB_IMPL
#include "termbox2.h"

struct span {
    int x, y, columns, blue;
    char *text;
};

static struct span *read_spans(int count) {
    struct span *spans = calloc(count, sizeof(*spans));
    assert(spans);
    for (int i = 0; i < count; i++) {
        struct span *s = spans + i;
        char text[601]; // up to 200 wide glyphs per row
        assert(scanf("%d%d%d%d%600s", &s->x, &s->y, &s->columns, &s->blue, text) == 5);
        assert(s->columns > 0 && (size_t)s->columns <= strlen(text));
        s->text = strdup(text);
        assert(s->text);
    }
    return spans;
}

static void present(const struct span *spans, int count, int wide) {
    for (int i = 0; i < count; i++) {
        const struct span *s = &spans[i];
        uintattr_t fg = TB_DEFAULT, bg = TB_DEFAULT;
        if (s->blue >= 0) {
            fg = (90 << 16) | (150 << 8) | s->blue;
            bg = (12 << 16) | (24 << 8) | 36;
        }
        if (wide) {
            assert(tb_print(s->x, s->y, fg, bg, s->text) == TB_OK);
        } else {
            for (int k = 0; k < s->columns; ++k)
                assert(tb_set_cell(s->x + k, s->y, s->text[k], fg, bg) == TB_OK);
        }
    }
    assert(tb_present() == TB_OK);
}

static long long nanos(void) {
    struct timespec time;
    assert(clock_gettime(CLOCK_MONOTONIC, &time) == 0);
    return 1000000000LL * time.tv_sec + time.tv_nsec;
}

int main(int argc, char **argv) {
    assert(argc == 2 && setlocale(LC_CTYPE, ""));
    int samples = atoi(argv[1]);
    int w, h, count, wide;
    assert(scanf("%d%d%d%d", &w, &h, &count, &wide) == 4);
    struct span *frames[2];
    frames[0] = read_spans(count);
    frames[1] = read_spans(count);

    // Input supplies only terminal geometry. Use the same temporary
    // filesystem as the Rust benchmark for the buffered output.
    struct winsize size = {.ws_col = w, .ws_row = h};
    int master, slave;
    assert(openpty(&master, &slave, NULL, NULL, &size) == 0);
    const char *tmp = getenv("TMPDIR");
    char path[PATH_MAX];
    assert(snprintf(path, sizeof(path), "%s/peer.XXXXXX", tmp ? tmp : "/tmp") < PATH_MAX);
    int fd = mkstemp(path);
    assert(fd >= 0 && unlink(path) == 0);
    assert(tb_init_rwfd(slave, fd) == TB_OK);
    assert(tb_set_output_mode(TB_OUTPUT_TRUECOLOR) == TB_OK);
    assert(tb_width() == w && tb_height() == h);

    // Sample count zero requests replay traces. Omit initialization
    // and shutdown commands since the comparison starts on a blank grid.
    struct sample { long long ns, bytes; };
    struct sample *results = calloc(samples, sizeof(*results));
    assert(!samples || results);
    for (int i = 0; i < (samples ? samples + 33 : 3); i++) {
        assert(lseek(fd, 0, SEEK_SET) == 0);
        long long start = nanos();
        present(frames[i % 2], count, wide);
        long long elapsed = nanos() - start;
        off_t len = lseek(fd, 0, SEEK_CUR);
        assert(len >= 0);
        if (!samples) {
            char name[] = "0.ans";
            name[0] += i;
            FILE *out = fopen(name, "wb");
            assert(out);
            if (len) {
                char *bytes = malloc(len);
                assert(bytes && pread(fd, bytes, len, 0) == len);
                assert(fwrite(bytes, 1, len, out) == (size_t)len);
                free(bytes);
            }
            assert(fclose(out) == 0);
        } else if (i > 32) {
            results[i - 33] = (struct sample){elapsed, len};
        }
    }
    assert(tb_shutdown() == TB_OK);
    for (int i = 0; i < samples; i++)
        printf("%lld %lld\n", results[i].ns, results[i].bytes);
    free(results);
    for (int j = 0; j < 2; j++) {
        for (int i = 0; i < count; i++) free(frames[j][i].text);
        free(frames[j]);
    }
    close(master);
    close(slave);
    close(fd);
}
