# Run coor on a Unix pseudo-terminal and type an answer after each question (Python pty, POSIX select); for the --interactive tests of NeoTech/agent-swarm#497.
# Usage: answer_prompts.py <binary> '<json [[question, answer], ...]>' <args...>
# The output of the terminal goes to stdout; the exit code is the exit code of coor (124: timeout).
import errno
import json
import os
import pty
import select
import signal
import sys
import time

binary, answers = sys.argv[1], json.loads(sys.argv[2])
pid, master = pty.fork()
if pid == 0:
    os.execv(binary, [binary] + sys.argv[3:])

output = bytearray()
step = 0
seen = 0
status = None
deadline = time.monotonic() + 30
try:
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
        if step < len(answers):
            question = answers[step][0].encode()
            at = output.find(question, seen)
            if at >= 0:
                seen = at + len(question)
                os.write(master, answers[step][1].encode() + b"\n")
                step += 1
    while time.monotonic() < deadline:
        exited, code = os.waitpid(pid, os.WNOHANG)
        if exited == pid:
            status = os.waitstatus_to_exitcode(code)
            break
        time.sleep(0.01)
finally:
    if status is None:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
    os.close(master)
sys.stdout.write(output.decode("utf-8", "replace"))
sys.exit(124 if status is None else status)
