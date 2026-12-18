#import <Foundation/Foundation.h>

typedef NS_ENUM(NSUInteger, RouteFormat) {
    RouteFormatCompact,
    RouteFormatPretty
};

@protocol RouteRepresentable <NSObject>
@property(nonatomic, readonly) NSString *method;
@property(nonatomic, readonly) NSString *path;
- (NSDictionary<NSString *, id> *)dictionaryRepresentation;
@end

@interface Route : NSObject <RouteRepresentable>
@property(nonatomic, copy, readonly) NSString *method;
@property(nonatomic, copy, readonly) NSString *path;
@property(nonatomic, copy, readonly) NSArray<NSString *> *roles;
- (instancetype)initWithMethod:(NSString *)method path:(NSString *)path roles:(NSArray<NSString *> *)roles;
@end

@implementation Route
- (instancetype)initWithMethod:(NSString *)method path:(NSString *)path roles:(NSArray<NSString *> *)roles {
    if ((self = [super init])) {
        _method = [method.uppercaseString copy];
        _path = [path copy];
        _roles = [roles copy];
    }
    return self;
}

- (NSDictionary<NSString *, id> *)dictionaryRepresentation {
    return @{@"method": self.method, @"path": self.path, @"roles": self.roles};
}
@end

@interface NSString (FixtureValidation)
- (BOOL)fixtureIsRoutePath;
@end

@implementation NSString (FixtureValidation)
- (BOOL)fixtureIsRoutePath {
    return [self hasPrefix:@"/"] && [self rangeOfString:@" "].location == NSNotFound;
}
@end

@interface RouteFormatter : NSObject
+ (NSData *)encodeRoutes:(NSArray<id<RouteRepresentable>> *)routes
                   format:(RouteFormat)format
                    error:(NSError **)error;
@end

@implementation RouteFormatter
+ (NSData *)encodeRoutes:(NSArray<id<RouteRepresentable>> *)routes
                   format:(RouteFormat)format error:(NSError **)error {
    NSMutableArray *records = [NSMutableArray array];
    NSSet *supported = [NSSet setWithArray:@[@"GET", @"POST", @"PATCH", @"DELETE"]];
    for (id<RouteRepresentable> route in routes) {
        if (![route.path fixtureIsRoutePath] || ![supported containsObject:route.method]) {
            if (error) {
                *error = [NSError errorWithDomain:@"fixture.routes"
                                             code:42
                                         userInfo:@{NSLocalizedDescriptionKey: @"Invalid route"}];
            }
            return nil;
        }
        [records addObject:route.dictionaryRepresentation];
    }
    NSJSONWritingOptions options = format == RouteFormatPretty ? NSJSONWritingPrettyPrinted : 0;
    return [NSJSONSerialization dataWithJSONObject:records options:options error:error];
}
@end

static void FormatExample(void) {
    Route *status = [[Route alloc] initWithMethod:@"GET" path:@"/status" roles:@[]];
    Route *edit = [[Route alloc] initWithMethod:@"PATCH" path:@"/records" roles:@[@"编辑器"]];
    NSError *error = nil;
    NSData *data = [RouteFormatter encodeRoutes:@[status, edit] format:RouteFormatPretty error:&error];
    if (data) {
        NSLog(@"%@", [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding]);
    } else {
        NSLog(@"Failed: %@", error.localizedDescription);
    }
}
