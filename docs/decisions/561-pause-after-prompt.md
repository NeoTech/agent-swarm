# 561: the last pause check comes after the prompt read

Issue: #561. The agent took each choice below alone. The maintainer can
overrule each entry.

## 561.1 Prepare first, then check, then move the inbox

- **Status**: proposed.
- **Chosen**: a round of `coor agent run` reads the prompt file of the clone
  first. Then it takes the lines that wait in the monitor, checks the pause
  files and the holds, and only then moves the inbox and starts the tool.
- **Why**: the read of the prompt file is the step that can block (a slow
  disk, a FIFO). The check comes before the inbox moves, so a stopped start
  has nothing to put back.
- **Not covered**: a pause that comes after the last check. The steps that
  stay after it are the rename of the inbox file, the text of the prompt,
  the tool plan (for codex, the real paths of four folders) and the process
  start. The issue accepts this short time.
- **Dropped**: a second check after the tool plan. The prompt holds the path
  of the moved inbox file, so the inbox moves before the plan. A pause at
  that point would have to put the lines back into a file that can already
  hold newer lines.

## 561.2 Wait 250 ms for the next monitor line

- **Status**: proposed.
- **Chosen**: before the last check, the loop takes monitor lines until
  250 ms pass with no line, or for 5 s in total (`Loop::settle`).
  The loop takes no line after the 5 s, also when each line needs a slow
  lease lookup. A lookup that runs at the limit still comes to its end.
- **Why**: the monitor gives one line at a time and writes its cursor to the
  disk before the next one. `Loop::pump` stops after 5 ms with no line, so it
  can miss a hold that waits behind a different message. The cost is 250 ms
  for each session start.
- **Not covered**: a disk write of the cursor that takes more than 250 ms, or
  a stream of lines that needs more than 5 s. The session then starts, and
  the hold pauses the loop after it, as before.
- **Dropped**: an "all lines are read" signal of the monitor. It needs a new
  event between the monitor and each of its users.
