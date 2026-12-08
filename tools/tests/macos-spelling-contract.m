// Exercise the real bridge against explicit native response contracts. No words
// are learned, no accounts are opened, and no production API is replaced on disk.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <stdint.h>
#include <stdio.h>

typedef struct { size_t start, length; } RSRange;
extern void *rocket_spell_create(const uint8_t *, size_t, char *, size_t);
extern int rocket_spell_check(void *, const uint8_t *, size_t, RSRange *, size_t);
extern void rocket_spell_destroy(void *);
static int mode;
static NSRange reply(id self, SEL selector, NSString *text, NSInteger start,
                     NSString *language, BOOL wrap, NSInteger tag, NSInteger *words) {
    (void)self; (void)selector; (void)text; (void)language; (void)wrap; (void)tag;
    if (words) *words = mode == 0 ? 5 : -1;
    if (mode == 5 && start == 0) return NSMakeRange(0, 3);
    return NSMakeRange(NSNotFound, 0);
}
static NSArray *confirmation(id self, SEL selector, NSString *text, NSRange range,
                             NSTextCheckingTypes types, NSDictionary *options, NSInteger tag,
                             NSOrthography *__autoreleasing *orthography, NSInteger *words) {
    (void)self; (void)selector; (void)text; (void)range; (void)types; (void)tag;
    if (orthography) *orthography = mode == 2 || mode == 3 ? nil : options[NSTextCheckingOrthographyKey];
    if (words) *words = mode == 6 || mode == 7 ? 5 : mode == 4 || mode == 5 ? 0 : -1;
    if (mode == 2) return nil;
    if (mode == 6) return @[[NSTextCheckingResult spellCheckingResultWithRange:NSMakeRange(0, 3)],
                            [NSTextCheckingResult spellCheckingResultWithRange:NSMakeRange(4, 7)],
                            [NSTextCheckingResult spellCheckingResultWithRange:NSMakeRange(27, 4)]];
    return @[];
}
int main(void) {
    @autoreleasepool {
        char selected[128] = {0};
        void *handle = rocket_spell_create((const uint8_t *)"en-US", 5, selected, sizeof selected);
        if (!handle) return 2;
        Method legacy = class_getInstanceMethod([NSSpellChecker class],
            @selector(checkSpellingOfString:startingAt:language:wrap:inSpellDocumentWithTag:wordCount:));
        Method full = class_getInstanceMethod([NSSpellChecker class],
            @selector(checkString:range:types:options:inSpellDocumentWithTag:orthography:wordCount:));
        if (!legacy || !full) return 3;
        IMP oldLegacy = method_setImplementation(legacy, (IMP)reply);
        IMP oldFull = method_setImplementation(full, (IMP)confirmation);
        NSArray *names = @[@"legacy-counted-clean", @"uncounted-empty-is-ambiguous", @"nil-reply", @"no-evidence",
                           @"zero-words-echoed-orthography", @"partial-timeout", @"actual-ranges",
                           @"timeout-with-positive-count-and-orthography"];
        const int expected[] = {0, -1, -1, -1, -1, -1, 3, -1};
        NSData *text = [@"Ths sentnce has misspelled wrds" dataUsingEncoding:NSUTF8StringEncoding];
        NSMutableArray *rows = [NSMutableArray array];
        BOOL passed = YES;
        for (mode = 0; mode < 8; mode++) {
            RSRange ranges[32] = {0};
            int result = rocket_spell_check(handle, text.bytes, text.length, ranges, 32);
            BOOL valid = result == expected[mode];
            if (mode == 6) valid = valid && ranges[0].start == 0 && ranges[0].length == 3 &&
                ranges[1].start == 4 && ranges[1].length == 7 && ranges[2].start == 27 && ranges[2].length == 4;
            [rows addObject:@{@"case":names[mode], @"expected":@(expected[mode]), @"actual":@(result), @"passed":@(valid)}];
            passed = passed && valid;
        }
        RSRange ranges[1] = {0};
        int empty = rocket_spell_check(handle, (const uint8_t *)"", 0, ranges, 1);
        [rows addObject:@{@"case":@"empty-text", @"expected":@0, @"actual":@(empty), @"passed":@(empty == 0)}];
        passed = passed && empty == 0;
        method_setImplementation(legacy, oldLegacy);
        method_setImplementation(full, oldFull);
        rocket_spell_destroy(handle);
        NSData *json = [NSJSONSerialization dataWithJSONObject:@{@"passed":@(passed), @"cases":rows} options:NSJSONWritingPrettyPrinted error:nil];
        if (!json) return 4;
        fwrite(json.bytes, 1, json.length, stdout); puts("");
        return passed ? 0 : 1;
    }
}
