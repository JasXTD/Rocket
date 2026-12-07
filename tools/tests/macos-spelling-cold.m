// First-party diagnostic: fixed synthetic text, no learned words or user files.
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
int main(int argc, const char **argv) {
    if (argc != 2 || !getenv("GITHUB_ACTIONS") || strcmp(getenv("GITHUB_ACTIONS"),"true") || getuid()==0) return 2;
    @autoreleasepool {
        const char *requested = strcmp(argv[1],"explicit") ? "" : "en-US";
        char language[128]={0};
        void *handle=rocket_spell_create((const uint8_t *)requested,strlen(requested),language,sizeof language);
        if (!handle) return 3;
        RSRange ranges[128];
        if (!strcmp(argv[1],"empty-first")) rocket_spell_check(handle,(const uint8_t *)"",0,ranges,128);
        NSMutableArray *rows=[NSMutableArray array];
        BOOL passed=YES;
        NSArray *texts=@[@"Ths sentnce has misspelled wrds",@"hello world",@"資料 🚀 café mispellling"];
        for (NSUInteger i=0;i<texts.count;i++) {
            NSString *text=texts[i];NSData *bytes=[text dataUsingEncoding:NSUTF8StringEncoding];
            int result=rocket_spell_check(handle,bytes.bytes,bytes.length,ranges,128);
            BOOL correct=i==1 ? result==0 : result>0;
            passed=passed&&correct;
            [rows addObject:@{@"case":@(i),@"units":@(text.length),@"result":@(result),@"passed":@(correct)}];
        }
        NSSpellChecker *checker=[NSSpellChecker sharedSpellChecker];
        NSDictionary *record=@{@"passed":@(passed),@"mode":[NSString stringWithUTF8String:argv[1]],
            @"selected_language":[NSString stringWithUTF8String:language],@"automatic":@(checker.automaticallyIdentifiesLanguages),
            @"preferred":checker.userPreferredLanguages ?: @[],@"rows":rows};
        NSData *json=[NSJSONSerialization dataWithJSONObject:record options:NSJSONWritingPrettyPrinted error:nil];
        rocket_spell_destroy(handle);
        if(!json)return 4;
        fwrite(json.bytes,1,json.length,stdout);puts("");return passed?0:1;
    }
}
