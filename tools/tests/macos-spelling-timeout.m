// Native diagnostic only: the controller temporarily pauses this disposable
// runner user's AppleSpell service, then resumes it before the recovery check.
#import <AppKit/AppKit.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
typedef struct { size_t start, length; } RSRange;
extern void *rocket_spell_create(const uint8_t *, size_t, char *, size_t);
extern int rocket_spell_check(void *, const uint8_t *, size_t, RSRange *, size_t);
extern void rocket_spell_destroy(void *);
static int check(void *handle, const char *phase, const char *text) {
    RSRange ranges[128] = {0};
    int result = rocket_spell_check(handle, (const uint8_t *)text, strlen(text), ranges, 128);
    printf("{\"phase\":\"%s\",\"result\":%d}\n", phase, result); fflush(stdout);
    return result;
}
int main(void) {
    if (!getenv("GITHUB_ACTIONS") || strcmp(getenv("GITHUB_ACTIONS"), "true") || getuid() == 0) return 2;
    @autoreleasepool {
        char language[128] = {0}, command[32] = {0};
        void *handle = rocket_spell_create((const uint8_t *)"en-US", 5, language, sizeof language);
        if (!handle) return 3;
        if (check(handle, "warm", "Ths sentnce has misspelled wrds") != 3) return 4;
        if (!fgets(command, sizeof command, stdin) || strcmp(command, "paused\n")) return 5;
        check(handle, "paused", "Frobnciated sentnse wth wierdd wrdds");
        if (!fgets(command, sizeof command, stdin) || strcmp(command, "resumed\n")) return 6;
        int recovered = check(handle, "resumed", "Frobnciated sentnse wth wierdd wrdds");
        rocket_spell_destroy(handle);
        return recovered > 0 ? 0 : 7;
    }
}
