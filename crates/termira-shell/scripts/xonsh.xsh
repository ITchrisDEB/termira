# termira integration for xonsh: OSC 133 (A, C with the command line, D;code), OSC 7, title.
# Original project script (MIT). Loaded by "xonsh --rc <generated file>", which first sources the user's
# rc files. Verified with xonsh 0.19 (`pty_multi.rs` tests, Debian 13 container).
# Marks go through xonsh events, which write directly to the terminal: the prompt text itself is
# handled by prompt_toolkit, which strips `ESC ]` sequences. B (start of input) is therefore not emitted.
import os as __termira_os
import socket as __termira_socket
from urllib.parse import quote as __termira_quote

__termira_features = __termira_os.environ.get('TERMIRA_FEATURES', '').split(',')

def __termira_w(s):
    import sys
    sys.stdout.write(s); sys.stdout.flush()

# Same safe character set as bash (`__termira_urlenc`): A-Za-z0-9 / . _ ~ : @ -
def __termira_urlenc(s):
    return __termira_quote(s, safe='/:@-._~')[:12000]

@events.on_pre_prompt
def __termira_preprompt(**kw):
    out = "\x1b]133;A\x07"
    if 'cwd' in __termira_features:
        out += "\x1b]7;file://%s%s\x07" % (__termira_socket.gethostname(), __termira_urlenc(__termira_os.getcwd()))
    __termira_w(out)

@events.on_precommand
def __termira_precmd(cmd, **kw):
    __termira_w("\x1b]133;C;cmdline_url=%s\x07" % __termira_urlenc(cmd.rstrip("\r\n")))
    if 'title' in __termira_features:
        __termira_w("\x1b]2;" + cmd.strip().replace("\x1b", "") + "\x07")

@events.on_postcommand
def __termira_postcmd(cmd, rtn, out, ts, **kw):
    __termira_w("\x1b]133;D;%d\x07" % (int(rtn) if rtn is not None else 0))
