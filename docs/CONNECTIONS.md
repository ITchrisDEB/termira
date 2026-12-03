# Connections (crate `termira-conn`)

## What is done

* **Serial port** (`SerialPort`, termios via `libc`): baud rate (`B…` constants and `termios2`/`BOTHER` for the other rates,
  from 50 to 4,000,000), 5-8 bits, parity (including "stick" with `CMSPAR`), 1-2 stop bits, flow control, DTR/RTS lines,
  break send, exclusive access, raw mode, timed read. Port detection (`/dev/ttyUSB*`, `ttyACM*`, `ttyS*`,
  `/dev/serial/by-id`).
* **Transport for a pane**: `transport::serial_session` shows a port in a `termira-term` `Session` like the output
  of a shell; keystrokes are written to the port (`Session::from_stream`, added to `termira-term`).
* **SSH hosts**: reading of `~/.ssh/config` (`Host`, `HostName`, `User`, `Port`, `IdentityFile`, `ProxyJump`, `Include` with
  globs) by `SshConfig`.
* **Safe `ssh`/`sftp` command line** (`sshcmd`): never a shell, arguments passed as an array, validation of host
  names, user names, paths and options (refusal of `-oProxyCommand=…` and of values starting with `-`).
* **Saved connections** (`model`): SSH, serial or command; groups, tags, last use.

## What is tested (`cargo test -p termira-conn`, 15 tests)

* A pair of pseudo-terminals playing the device: reread of `termios` settings (baud rate, stop bits), hot
  reconfiguration, refusal of invalid settings and of nonexistent paths, data in both directions, display in a
  terminal session and keystrokes sent back to the device.
* Parsing of `ssh_config`, anti-injection validation of the `ssh` line, connection model, port detection.

## Limits

* **A pty forces 8 bits with no parity**: data/parity settings are reread only with a real serial port; **no
  serial hardware was available**, so they have not been tried on a real device.
* **SSH and SFTP: the user's decision, the system's native programs are used** (`ssh`, `sftp`); the protocol is not reimplemented. Keys, agent, `ProxyJump`, `ControlMaster`, FIDO and the rest of `~/.ssh/config`
  therefore work as they are. `sftp_command` launches the system's `sftp`.

## In the application

* **File** `~/.config/termira/connections.toml` (next to the configuration): one table per connection, validated
  (unknown key, host starting with `-`, device outside `/dev/`, baud rate out of range… refused with the connection name).

```toml
[connections.prod]
type = "ssh"                 # ssh | serial | command
name = "Production"
host = "prod.example.com"
user = "deploy"
port = 22
identity_file = "~/.ssh/id_ed25519"
jump = "bastion"
group = "work"
tags = ["web"]

[connections.router]
type = "serial"
device = "/dev/ttyUSB0"
baud = 115200                # data_bits 5-8, parity, stop_bits 1|2, flow none|hardware|software, dtr, rts, exclusive

[connections.tools]
type = "command"
argv = ["htop"]
```

* **Action `connections`**: connection palette (group / name, type), plus "(sftp)" for SSH connections and the serial ports
  detected on the machine (115200 8N1). A choice opens a new tab.
* **`termira msg connect ID [--sftp]`**: the same thing from a script.
* **Real trial**: a pseudo-terminal plays the serial device; the connection opens in a tab, the received text is shown and `msg send-text`
  reaches the device. SSH connections are verified only by building the command line (tests), for lack of a server.
