import AppKit

// A write to a closed pipe (the settings process and the main process talk over pipes; either
// can quit first) must fail with EPIPE, not kill the process with SIGPIPE.
signal(SIGPIPE, SIG_IGN)

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
