#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>

NS_ASSUME_NONNULL_BEGIN

typedef NS_ENUM(NSInteger, ReadingState) {
    ReadingStatePending,
    ReadingStateAccepted,
    ReadingStateRejected
};

@interface Reading : NSObject <NSCopying>
@property(nonatomic, copy, readonly) NSString *identifier;
@property(nonatomic, strong, readonly) NSDate *recordedAt;
@property(nonatomic, assign) double temperature;
@property(nonatomic, assign) ReadingState state;
- (instancetype)initWithIdentifier:(NSString *)identifier
                        temperature:(double)temperature;
@end

@implementation Reading

- (instancetype)initWithIdentifier:(NSString *)identifier
                        temperature:(double)temperature {
    self = [super init];
    if (self) {
        _identifier = [identifier copy];
        _temperature = temperature;
        _recordedAt = [NSDate date];
        _state = ReadingStatePending;
    }
    return self;
}

- (id)copyWithZone:(NSZone *)zone {
    Reading *other = [[[self class] allocWithZone:zone] initWithIdentifier:self.identifier
                                                              temperature:self.temperature];
    other->_recordedAt = self.recordedAt;
    other.state = self.state;
    return other;
}

- (NSString *)description {
    return [NSString stringWithFormat:@"<Reading %@ %.2f °C>", self.identifier, self.temperature];
}

@end

@protocol ReadingCacheDelegate <NSObject>
- (void)cacheDidStoreReading:(Reading *)reading;
@optional
- (void)cacheDidRemoveIdentifier:(NSString *)identifier;
@end

typedef void (^ReadingCompletion)(NSArray<Reading *> *readings);

@interface ReadingCache : NSObject
@property(nonatomic, weak, nullable) id<ReadingCacheDelegate> delegate;
- (void)addReading:(Reading *)reading;
- (void)findMatching:(NSPredicate *)predicate completion:(ReadingCompletion)completion;
- (void)removeIdentifier:(NSString *)identifier;
@end

@implementation ReadingCache {
    NSMutableDictionary<NSString *, Reading *> *_records;
    dispatch_queue_t _queue;
}

- (instancetype)init {
    if ((self = [super init])) {
        _records = [NSMutableDictionary dictionary];
        _queue = dispatch_queue_create("fixture.readings.cache", DISPATCH_QUEUE_SERIAL);
    }
    return self;
}

- (void)addReading:(Reading *)reading {
    Reading *copy = [reading copy];
    dispatch_async(_queue, ^{
        self->_records[copy.identifier] = copy;
        id<ReadingCacheDelegate> delegate = self.delegate;
        dispatch_async(dispatch_get_main_queue(), ^{
            [delegate cacheDidStoreReading:copy];
        });
    });
}

- (void)findMatching:(NSPredicate *)predicate completion:(ReadingCompletion)completion {
    dispatch_async(_queue, ^{
        NSArray<Reading *> *values = [self->_records.allValues filteredArrayUsingPredicate:predicate];
        NSArray<Reading *> *sorted = [values sortedArrayUsingComparator:
            ^NSComparisonResult(Reading *a, Reading *b) {
                return [a.recordedAt compare:b.recordedAt];
            }];
        dispatch_async(dispatch_get_main_queue(), ^{
            completion(sorted);
        });
    });
}

- (void)removeIdentifier:(NSString *)identifier {
    dispatch_async(_queue, ^{
        [self->_records removeObjectForKey:identifier];
        id<ReadingCacheDelegate> delegate = self.delegate;
        if ([delegate respondsToSelector:@selector(cacheDidRemoveIdentifier:)]) {
            dispatch_async(dispatch_get_main_queue(), ^{
                [delegate cacheDidRemoveIdentifier:identifier];
            });
        }
    });
}

@end

static void StoreFixtureReadings(ReadingCache *cache) {
    NSArray<NSDictionary *> *samples = @[
        @{ @"id": @"Nord", @"value": @17.8 },
        @{ @"id": @"南", @"value": @19.2 }
    ];
    for (NSDictionary *sample in samples) {
        Reading *reading = [[Reading alloc] initWithIdentifier:sample[@"id"]
                                                   temperature:[sample[@"value"] doubleValue]];
        reading.state = ReadingStateAccepted;
        [cache addReading:reading];
    }
    NSPredicate *predicate = [NSPredicate predicateWithFormat:@"temperature >= %f", 18.0];
    [cache findMatching:predicate completion:^(NSArray<Reading *> *results) {
        NSLog(@"Matched: %@", results);
    }];
}

NS_ASSUME_NONNULL_END
