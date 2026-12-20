#!/usr/bin/env python3
"""PTY smoke test for melba-tui (stdlib only).

Spawns the binary in a pseudo-terminal, waits for the alt-screen enter
sequence and a rendered frame, resizes the pty, sends `q` (the default Quit
key), and checks the process exits cleanly and the terminal is restored
(alt-screen leave + ECHO/ICANON back to pre-spawn values).

Usage: pty_smoke.py <path-to-melba-tui-binary>
"""
import fcntl
import os
import pty
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time

ALT_SCREEN_ON = b"\x1b[?1049h"
ALT_SCREEN_OFF = b"\x1b[?1049l"
CURSOR_POS_QUERY = b"\x1b[6n"
CURSOR_POS_REPLY = b"\x1b[1;1R"


def set_winsize(fd, cols, rows):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))


def get_winsize(fd):
    rows, cols, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0" * 8))
    return cols, rows


def read_until(master_fd, needles, timeout, buf, state):
    """Read until all needles appear in buf or timeout. Returns (ok, buf).

    Replies to CPR queries (ESC[6n) so terminal capability probing in
    `Terminal::setup` can complete.
    """
    deadline = time.monotonic() + timeout
    last_cpr_reply = 0.0
    while time.monotonic() < deadline:
        n_cpr = buf.count(CURSOR_POS_QUERY) - state.get("cpr_answered", 0)
        for _ in range(n_cpr):
            os.write(master_fd, CURSOR_POS_REPLY)
            state["cpr_answered"] = state.get("cpr_answered", 0) + 1
            last_cpr_reply = time.monotonic()
        # The first reply can be lost racing the termios switch; re-answer
        # while the app is still blocked on the query.
        if (
            state.get("cpr_answered", 0) > 0
            and buf.endswith(CURSOR_POS_QUERY) is False
            and b"\x1b[6n" in buf
            and time.monotonic() - last_cpr_reply > 0.25
            and not all(n in buf for n in needles)
        ):
            os.write(master_fd, CURSOR_POS_REPLY)
            last_cpr_reply = time.monotonic()
        if all(n in buf for n in needles):
            return True, buf
        r, _, _ = select.select([master_fd], [], [], 0.1)
        if r:
            try:
                chunk = os.read(master_fd, 65536)
            except OSError:
                return False, buf
            if not chunk:
                return False, buf
            buf += chunk
    return all(n in buf for n in needles), buf


def run_pass(binary, label, extra_argv_prefix=None, extra_env=None, quit_bytes=b"q"):
    print(f"--- {label} ---")
    # The fixture backend is explicit: the default backend is melbad, which
    # needs a running daemon the smoke does not provide.
    argv = (extra_argv_prefix or []) + [binary, "--backend", "fixture"]

    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ)
        env["TERM"] = "xterm-256color"
        env["HOME"] = tmp
        env["XDG_CONFIG_HOME"] = tmp
        env.pop("XDG_CONFIG_DIRS", None)
        if extra_env:
            env.update(extra_env)

        pid, master_fd = pty.fork()
        if pid == 0:
            # Child: fresh session leader on the pty slave.
            try:
                os.execvpe(argv[0], argv, env)
            except Exception as exc:  # noqa: BLE001
                os.write(2, f"exec failed: {exc}\n".encode())
                os._exit(127)

        set_winsize(master_fd, 100, 30)
        slave_attrs = termios.tcgetattr(master_fd)
        want_echo_icanon = (slave_attrs[3] & termios.ECHO, slave_attrs[3] & termios.ICANON)

        buf = b""
        state = {}
        ok, buf = read_until(master_fd, [ALT_SCREEN_ON], 10.0, buf, state)
        if not ok:
            os.close(master_fd)
            os.waitpid(pid, 0)
            print(f"FAIL {label}: never saw alt-screen enter within 10s")
            return False

        # Wait for the first rendered frame (the input thread starts after
        # terminal setup and drains any early buffered input, so `q` sent
        # before this point would be swallowed). The CPR reply can also be
        # lost racing the raw-mode switch, so keep re-answering while the
        # app stalls on the query.
        frame_deadline = time.monotonic() + 10.0
        last_cpr_reply = 0.0
        while len(buf) < 2000 and time.monotonic() < frame_deadline:
            r, _, _ = select.select([master_fd], [], [], 0.1)
            if r:
                try:
                    buf += os.read(master_fd, 65536)
                except OSError:
                    break
            n_cpr = buf.count(CURSOR_POS_QUERY) - state.get("cpr_answered", 0)
            for _ in range(n_cpr):
                os.write(master_fd, CURSOR_POS_REPLY)
                state["cpr_answered"] = state.get("cpr_answered", 0) + 1
                last_cpr_reply = time.monotonic()
            if (
                state.get("cpr_answered", 0) > 0
                and CURSOR_POS_QUERY in buf[-200:]
                and time.monotonic() - last_cpr_reply > 0.25
            ):
                os.write(master_fd, CURSOR_POS_REPLY)
                last_cpr_reply = time.monotonic()
        if len(buf) <= len(ALT_SCREEN_ON):
            print(f"WARN {label}: alt-screen seen but no frame bytes")
        time.sleep(0.5)

        # Resize small, SIGWINCH, wait, resize back.
        set_winsize(master_fd, 20, 5)
        os.kill(pid, signal.SIGWINCH)
        time.sleep(0.5)
        set_winsize(master_fd, 100, 30)
        os.kill(pid, signal.SIGWINCH)

        # Send quit sequence (default `q` or Ctrl+C `\x03`).
        os.write(master_fd, quit_bytes)

        deadline = time.monotonic() + 5.0
        exited = False
        status = None
        while time.monotonic() < deadline:
            try:
                r, _, _ = select.select([master_fd], [], [], 0.1)
                if r:
                    chunk = os.read(master_fd, 65536)
                    buf += chunk
                    if CURSOR_POS_QUERY in chunk:
                        os.write(master_fd, CURSOR_POS_REPLY)
            except OSError:
                pass
            done, status = os.waitpid(pid, os.WNOHANG)
            if done:
                exited = True
                break
        if not exited:
            os.kill(pid, signal.SIGKILL)
            os.waitpid(pid, 0)
            os.close(master_fd)
            print(f"FAIL {label}: did not exit within 5s of 'q'")
            return False

        # Drain remaining output.
        try:
            while True:
                r, _, _ = select.select([master_fd], [], [], 0.1)
                if not r:
                    break
                chunk = os.read(master_fd, 65536)
                if not chunk:
                    break
                buf += chunk
        except OSError:
            pass

        exit_code = os.waitstatus_to_exitcode(status)
        got_attrs = termios.tcgetattr(master_fd)
        got_echo_icanon = (got_attrs[3] & termios.ECHO, got_attrs[3] & termios.ICANON)
        os.close(master_fd)

        results = []
        results.append(("exit status 0", exit_code == 0))
        results.append(("alt-screen leave emitted", ALT_SCREEN_OFF in buf))
        results.append(("ECHO/ICANON restored", got_echo_icanon == want_echo_icanon))

        all_ok = True
        for name, ok in results:
            print(f"{'PASS' if ok else 'FAIL'} {label}: {name}")
            all_ok = all_ok and ok
        return all_ok


def main():
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    binary = os.path.abspath(sys.argv[1])
    if not os.path.exists(binary):
        print(f"FAIL: binary {binary} does not exist")
        return 1

    ok = run_pass(binary, "pty")
    ok = run_pass(binary, "pty (ctrl-c)", quit_bytes=b"\x03") and ok

    # Optional network-isolated pass (fixture backend opens no sockets today,
    # but if one ever leaks in, this keeps it from reaching out).
    try:
        can_unshare = subprocess.run(
            ["unshare", "-rn", "true"], capture_output=True, timeout=5
        ).returncode == 0
    except (FileNotFoundError, subprocess.TimeoutExpired):
        can_unshare = False

    if can_unshare:
        ok = run_pass(binary, "pty (unshare -rn)", extra_argv_prefix=["unshare", "-rn"]) and ok
    else:
        print("SKIPPED pty (unshare -rn): unshare -rn not available on this host")

    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
