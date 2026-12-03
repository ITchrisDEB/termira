# Screenshots without a real screen

`cargo run -p xtask -- shot PREFIX [--config FILE] [--bin PATH] [--size WxH] [--env K=V] [-- ARGS] -- STEPS…`

Runs the application in a **virtual KWin**, in an **isolated D-Bus session**: the capture depends neither on the real screen, nor on it going
to sleep, nor on the session lock, and nothing is sent to the real session. Steps:

* `wait:SECONDS`
* `msg:ARG|ARG|…`: `termira msg` command (arguments separated by `|`), for example `msg:action|preferences` or
  `msg:send-text|--enter|echo hello`
* `shot:NAME`: writes `PREFIX-NAME.png`

```
cargo run -p xtask -- shot /tmp/trial --config mine.toml -- wait:1 "msg:send-text|--enter|echo error: x" shot:text msg:action\|preferences shot:prefs
```

Limits: KDE only (`kwin_wayland`, `spectacle`, `dbus-run-session` must be installed); no simulated keystrokes in the
overlays (open them with `msg action …`, do not type into them); the off-screen render test (`TERMIRA_TEST_PPM=file.ppm cargo test …`)
remains the way to check pixels with no compositor at all.
