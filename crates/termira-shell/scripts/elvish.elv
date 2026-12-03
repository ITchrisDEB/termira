# termira integration for elvish: OSC 133 (A, C with the command line, D;code) and OSC 7.
# Original project script (MIT). Placed in XDG_DATA_DIRS/elvish/lib: elvish has no automatic
# loading mechanism, so the line `use termira` must appear in rc.elv (PARTIAL injection).
# B (start of input) cannot be done cleanly from an elvish script.
# Verified with elvish 0.21 (`pty_multi.rs` tests, Debian 13 container).
use platform
use str

# Percent-encoding byte by byte, with the same safe set as bash (`__termira_urlenc`): A-Za-z0-9 / . _ ~ : @ -
fn urlenc {|s|
  var out = []
  for b [(str:to-utf8-bytes $s)] {
    var n = (num $b)
    if (or (and (>= $n 48) (<= $n 57)) (and (>= $n 65) (<= $n 90)) (and (>= $n 97) (<= $n 122)) (== $n 47) (== $n 46) (== $n 95) (== $n 126) (== $n 58) (== $n 64) (== $n 45)) {
      set out = [$@out (str:from-utf8-bytes $n)]
    } else {
      set out = [$@out (printf '%%%02X' $n | slurp)]
    }
  }
  var r = (str:join '' $out)
  if (> (count $r) 12000) { put $r[..12000] } else { put $r }
}
fn mark-prompt-start { printf "\e]133;A\a" }
fn mark-output-start {|line| printf "\e]133;C;cmdline_url=%s\a" (urlenc $line) }
fn mark-output-end {|info|
  var code = 0
  if (not-eq $nil $info[error]) { set code = 1 }
  printf "\e]133;D;"$code"\a"
}
fn report-pwd { printf "\e]7;file://%s%s\a" (platform:hostname) (urlenc $pwd) }
set edit:before-readline = (conj $edit:before-readline $mark-prompt-start~)
set edit:after-readline = (conj $edit:after-readline $mark-output-start~)
set edit:after-command = (conj $edit:after-command $mark-output-end~)
set after-chdir = (conj $after-chdir {|_| report-pwd })
report-pwd
