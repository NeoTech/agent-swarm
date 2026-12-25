// Test support: a WebSocket client on a plain TCP socket that reads the close frame of the broker and does not answer it, so that a test sees what the broker does with a later frame (RFC 6455, sections 4 and 5).

import { randomBytes } from "node:crypto";
import { connect } from "node:net";

/** One masked text frame of at most 125 bytes (RFC 6455, section 5.2). */
function textFrame(text) {
  const body = Buffer.from(text);
  if (body.length > 125) throw new Error("the test frame is too long");
  const mask = randomBytes(4);
  return Buffer.concat([Buffer.from([0x81, 0x80 | body.length]), mask, body.map((byte, i) => byte ^ mask[i % 4])]);
}

/** Open the stream at `base` (an http address on 127.0.0.1) with the bearer `token`. */
export async function openRawStream(base, token) {
  const url = new URL(`${base}/stream`);
  const socket = connect(Number(url.port), "127.0.0.1");
  const frames = [];
  let closeCode = null;
  let open = false;
  let failure = null;
  let rest = Buffer.alloc(0);
  const read = () => {
    if (!open) {
      const end = rest.indexOf("\r\n\r\n");
      if (end < 0) return;
      const status = rest.subarray(0, 12).toString();
      if (status !== "HTTP/1.1 101") throw new Error(`stream refused: ${status}`);
      open = true;
      rest = rest.subarray(end + 4);
    }
    while (rest.length >= 2) {
      const short = rest[1] & 0x7f;
      if (short === 127) throw new Error("the broker frame is too long for this test client");
      const start = short === 126 ? 4 : 2;
      if (rest.length < start) return;
      const length = short === 126 ? rest.readUInt16BE(2) : short;
      if (rest.length < start + length) return;
      const body = rest.subarray(start, start + length);
      const opcode = rest[0] & 0x0f;
      if (opcode === 1) frames.push(JSON.parse(body.toString()));
      // The close frame: keep its code and send no answer.
      if (opcode === 8) closeCode = body.readUInt16BE(0);
      rest = rest.subarray(start + length);
    }
  };
  socket.on("error", (error) => {
    failure = error;
  });
  socket.on("data", (chunk) => {
    rest = Buffer.concat([rest, chunk]);
    try {
      read();
    } catch (error) {
      failure = error;
    }
  });
  const until = async (check, what) => {
    for (let n = 0; n < 500; n++) {
      if (failure !== null) throw failure;
      if (check()) return;
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    throw new Error(`timeout: ${what}`);
  };
  const head = [
    `GET ${url.pathname} HTTP/1.1`,
    `Host: ${url.host}`,
    `Authorization: Bearer ${token}`,
    "Upgrade: websocket",
    "Connection: Upgrade",
    `Sec-WebSocket-Key: ${randomBytes(16).toString("base64")}`,
    "Sec-WebSocket-Version: 13",
  ];
  socket.write(`${head.join("\r\n")}\r\n\r\n`);
  await until(() => open, "the stream opens");
  return {
    frames,
    until,
    closeCode: () => closeCode,
    send: (value) => socket.write(textFrame(JSON.stringify(value))),
    end: () => socket.destroy(),
  };
}
