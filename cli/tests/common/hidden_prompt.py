# Verify the hidden console prompt with a Unix pseudo-terminal (Python pty and POSIX termios).
import errno
import os
import pty
import secrets
import select
import signal
import sys
import termios
import time

binary, home, api = sys.argv[1:]
values = ["FAKE_" + secrets.token_hex(24), "FAKE_" + secrets.token_hex(24)]
labels = [b"Client ID:", b"client secret:"]
pid, master = pty.fork()
if pid == 0:
    env = {"HOME": home, "USERPROFILE": home, "COOR_HOME": home, "COOR_CF_API_URL": api}
    os.execve(binary, [binary, "admin", "login", "setup", "--name", "custom-broker"], env)

output = bytearray()
sent = 0
done = False
try:
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        ready, _, _ = select.select([master], [], [], 0.1)
        if ready:
            try:
                chunk = os.read(master, 4096)
            except OSError as error:
                if error.errno == errno.EIO:
                    break
                raise
            if not chunk:
                break
            output.extend(chunk)
            if sent < 2 and labels[sent] in output:
                # rpassword can display the label before it disables echo.
                hide_deadline = time.monotonic() + 2
                while termios.tcgetattr(master)[3] & termios.ECHO:
                    assert time.monotonic() < hide_deadline, "prompt left terminal echo on"
                    time.sleep(0.01)
                os.write(master, values[sent].encode() + b"\n")
                sent += 1
    while time.monotonic() < deadline:
        exited, status = os.waitpid(pid, os.WNOHANG)
        done = exited == pid
        if done:
            break
        time.sleep(0.01)
    assert done, "prompt process did not exit"
    assert sent == 2, "both hidden prompts were not shown"
    assert os.waitstatus_to_exitcode(status) == 0, "setup command failed"
    assert all(value.encode() not in output for value in values), "hidden prompt exposed input"
    assert termios.tcgetattr(master)[3] & termios.ECHO != 0, "terminal echo was not restored"
finally:
    if not done:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
    os.close(master)
