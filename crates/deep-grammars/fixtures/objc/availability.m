/* the platform check is an expression in a condition */
@interface VersionedView : NSObject
- (void)refresh;
@end

@implementation VersionedView
- (void)refresh
{
    if (@available(iOS 13.0, tvOS 13, macOS 10.15, *)) {
        [self refreshModern];
    } else {
        [self refreshLegacy];
    }
}
@end
