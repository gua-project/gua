#import <UIKit/UIKit.h>
#include <arpa/inet.h>
#import <QuartzCore/CADisplayLink.h>
#include <gua/runtime.h>

@interface LANView : UIViewController
- (void)stop;
@end

@implementation LANView {
    gua_runtime_t *_runtime;
    UISegmentedControl *_mode;
    UITextField *_address;
    UITextField *_key;
    UIButton *_toggle;
    UIButton *_play;
    UILabel *_status;
    CADisplayLink *_frames;
    NSUInteger _score;
    BOOL _initialLaunch;
}

- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = UIColor.systemBackgroundColor;
    _mode = [[UISegmentedControl alloc] initWithItems:@[@"Loopback", @"Network"]];
    _mode.selectedSegmentIndex = 0;
    [_mode addTarget:self action:@selector(updateFields) forControlEvents:UIControlEventValueChanged];
    _address = [[UITextField alloc] init];
    _address.placeholder = @"This device’s Wi-Fi IPv4 address";
    _address.keyboardType = UIKeyboardTypeNumbersAndPunctuation;
    _key = [[UITextField alloc] init];
    _key.placeholder = @"64-character development key";
    _key.secureTextEntry = YES;
    _key.autocapitalizationType = UITextAutocapitalizationTypeNone;
    _key.autocorrectionType = UITextAutocorrectionTypeNo;
    _status = [[UILabel alloc] init];
    _status.numberOfLines = 0;
    _toggle = [UIButton buttonWithType:UIButtonTypeSystem];
    [_toggle addTarget:self action:@selector(toggle) forControlEvents:UIControlEventTouchUpInside];
    _play = [UIButton buttonWithType:UIButtonTypeSystem];
    [_play addTarget:self action:@selector(play) forControlEvents:UIControlEventTouchUpInside];
    [_play setTitle:@"Play (0)" forState:UIControlStateNormal];
    UIStackView *stack = [[UIStackView alloc] initWithArrangedSubviews:@[_mode, _address, _key, _toggle, _status, _play]];
    stack.axis = UILayoutConstraintAxisVertical;
    stack.spacing = 12;
    stack.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:stack];
    UILayoutGuide *safe = self.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [stack.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor constant:20],
        [stack.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor constant:-20],
        [stack.topAnchor constraintEqualToAnchor:safe.topAnchor constant:20]
    ]];
    [self updateFields];
}

- (void)viewDidAppear:(BOOL)animated {
    [super viewDidAppear:animated];
    if (!_initialLaunch) {
        _initialLaunch = YES;
        [self toggle]; // First launch uses Loopback.
    }
}

- (void)updateFields {
    BOOL network = _mode.selectedSegmentIndex == 1;
    _address.hidden = _key.hidden = !network;
    _mode.enabled = _address.enabled = _key.enabled = !_runtime;
    [_toggle setTitle:_runtime ? @"Stop" : @"Start" forState:UIControlStateNormal];
    _status.text = network ? @"Plain WS exposes the key and data to interception and tampering. Use only a trusted, isolated development LAN." : @"Local connections only.";
}

- (void)play {
    _score++;
    [_play setTitle:[NSString stringWithFormat:@"Play (%lu)", (unsigned long)_score] forState:UIControlStateNormal];
}

- (void)tick:(CADisplayLink *)sender { [self frame]; }

- (void)frame {
    gua_action_request_t request{};
    request.struct_size = sizeof(request);
    if (gua_runtime_consume_action_request(_runtime, GUA_ACTION_FOCUS, "play", &request)) {
        // This touch-only sample does not move keyboard or accessibility focus.
        gua_action_result_t result{};
        result.struct_size = sizeof(result);
        result.request_id = request.request_id;
        result.action = GUA_ACTION_FOCUS;
        result.status = GUA_ACTION_STATUS_FAILED;
        result.error_code = GUA_ACTION_ERROR_UNSUPPORTED;
        result.node_id = "play";
        gua_runtime_emit_action_result(_runtime, &result);
    }
    bool clicked = gua_runtime_consume_action_request(_runtime, GUA_ACTION_CLICK, "play", &request);
    if (clicked) [self play];
    CGRect rect = [_play convertRect:_play.bounds toView:self.view];
    gua_bounds_t bounds{(float)rect.origin.x, (float)rect.origin.y, (float)rect.size.width, (float)rect.size.height};
    gua_runtime_begin_frame(_runtime, "ios-lan");
    gua_runtime_register_node(_runtime, "play", "button", _play.currentTitle.UTF8String, bounds, 1, 1);
    gua_runtime_end_frame(_runtime);
    if (clicked) {
        gua_action_result_t result{};
        result.struct_size = sizeof(result);
        result.request_id = request.request_id;
        result.action = GUA_ACTION_CLICK;
        result.status = GUA_ACTION_STATUS_SUCCEEDED;
        result.node_id = "play";
        gua_runtime_emit_action_result(_runtime, &result);
    }
}

- (void)toggle {
    if (_runtime) { [self stop]; return; }
    [self.view endEditing:YES];
    gua_runtime_bridge_options_t options{};
    options.size = sizeof(options);
    options.port = 8765;
    options.access_mode = GUA_BRIDGE_LOOPBACK;
    NSString *address = @"127.0.0.1";
    NSString *key = _key.text;
    if (_mode.selectedSegmentIndex == 1) {
        options.access_mode = GUA_BRIDGE_NETWORK;
        address = _address.text;
        if (inet_pton(AF_INET, address.UTF8String, options.bind_ipv4) != 1 ||
            key.length != 64 || [key rangeOfCharacterFromSet:
                [[NSCharacterSet characterSetWithCharactersInString:@"0123456789abcdef"] invertedSet]].location != NSNotFound) {
            _status.text = @"Enter this device’s IPv4 address and a 64-character lowercase hexadecimal key.";
            return;
        }
        options.network_key = key.UTF8String;
    }
    _runtime = gua_runtime_create();
    if (!_runtime || !gua_runtime_start_inspector_bridge_with_options(_runtime, &options)) {
        [self stop];
        _status.text = @"Could not start. Check the local address, port and network permission.";
        return;
    }
    _key.text = @"";
    [self updateFields];
    _status.text = [NSString stringWithFormat:@"ws://%@:8765", address];
    [self frame];
    _frames = [CADisplayLink displayLinkWithTarget:self selector:@selector(tick:)];
    _frames.preferredFramesPerSecond = 15;
    [_frames addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
}

- (void)stop {
    [_frames invalidate];
    _frames = nil;
    if (_runtime) gua_runtime_destroy(_runtime);
    _runtime = nullptr;
    _key.text = @"";
    [self updateFields];
}
@end

@interface LANApp : UIResponder <UIApplicationDelegate>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation LANApp
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)options {
    self.window = [[UIWindow alloc] initWithFrame:UIScreen.mainScreen.bounds];
    self.window.rootViewController = [[LANView alloc] init];
    [self.window makeKeyAndVisible];
    return YES;
}
- (void)applicationDidEnterBackground:(UIApplication *)application {
    [(LANView *)self.window.rootViewController stop];
}
@end

int main(int argc, char **argv) {
    @autoreleasepool { return UIApplicationMain(argc, argv, nil, NSStringFromClass(LANApp.class)); }
}
