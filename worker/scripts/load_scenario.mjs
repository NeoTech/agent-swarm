// Measures the coor message, lease and replay routes from docs/protocol.md using the Node.js monotonic clock.

import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import { listLeases, send, take } from "../test/support/broker.mjs";
import { monitorHome, startMonitor, waitForCursor } from "./load_monitor.mjs";

export const fullLoad = {
  hotAgents: 50,
  channels: 10,
  messages: 100,
  intervalMs: 600,
  leases: 200,
  contenders: 10,
  missed: 1000,
};

export const targets = { deliveryP95Ms: 100, leaseRaceMs: 1000, replayMs: 5000 };
const range = (count) => Array.from({ length: count }, (_, index) => index);
const work = (number) => ({ key: `issue:${number}`, kind: "work" });

function verifyLines(lines, expected, channel) {
  assert.equal(lines.length, expected.length, "message count");
  lines.forEach(({ message }, index) => {
    assert.equal(message.channel, channel, "message channel");
    assert.equal(message.seq, expected[index].seq, "message sequence");
    assert.equal(message.body === expected[index].body, true, "message body");
  });
}

async function post(http, channel, body) {
  const at = performance.now();
  const res = await send(http, { body }, { base: channel.base, token: channel.sender });
  assert.equal(res.status, 201, "message send status");
  const { seq } = await res.json();
  return { seq, body, at };
}

async function holdLeases(http, channel, count) {
  // Use up to four leases per agent in the full run, below the default worker limit of eight.
  for (const index of range(count)) {
    const { agent, token } = channel.agents[index % channel.agents.length];
    const answer = await take(http, agent, work(index + 1), { base: channel.base, token });
    assert.equal(answer.status, 201, "lease setup status");
  }
}

async function race(http, channel, count, number) {
  const start = performance.now();
  const calls = channel.agents
    .slice(0, count)
    .map(({ agent, token }) => take(http, agent, work(number), { base: channel.base, token }));
  const answers = await Promise.all(calls);
  const elapsed = performance.now() - start;
  assert.deepEqual(answers.map(({ status }) => status).sort(), [201, ...Array(count - 1).fill(409)]);
  for (const { status, body } of answers) {
    if (status === 409) assert.equal(body.error.code, "lease_held");
  }
  const { body: winner } = answers.find(({ status }) => status === 201);
  const list = await listLeases(http, channel.agents[0].agent, { base: channel.base, token: channel.agents[0].token });
  assert.equal(list.status, 200);
  assert.equal(list.body.leases.length, number);
  const held = list.body.leases.filter(({ key }) => key === work(number).key);
  assert.deepEqual(
    held.map(({ holder }) => holder),
    [winner.holder],
    "broker records one winner",
  );
  return elapsed;
}

async function deliver(http, channels, config) {
  const start = performance.now();
  for (const index of range(config.messages)) {
    const wait = start + index * config.intervalMs - performance.now();
    if (wait > 0) await sleep(wait);
    // One message on each secondary channel. Send the rest to the channel with the most agents.
    const channel = channels[index] ?? channels[0];
    channel.expected.push(await post(http, channel, `live-${index}`));
  }
  const sendSpanMs = performance.now() - start;
  const latencies = [];
  const p95ByChannel = {};
  let worstMonitorP95Ms = 0;
  for (const channel of channels) {
    const channelLatencies = [];
    for (const monitor of channel.monitors) {
      await monitor.waitFor(channel.expected.length);
      verifyLines(monitor.lines, channel.expected, channel.name);
      const samples = monitor.lines.slice(1).map(({ at }, index) => at - channel.expected[index + 1].at);
      worstMonitorP95Ms = Math.max(worstMonitorP95Ms, p95(samples));
      channelLatencies.push(...samples);
    }
    latencies.push(...channelLatencies);
    p95ByChannel[channel.name] = p95(channelLatencies);
  }
  return { deliveryP95Ms: p95(latencies), p95ByChannel, worstMonitorP95Ms, sendSpanMs, deliveries: latencies.length };
}

function p95(samples) {
  samples.sort((a, b) => a - b);
  return samples[Math.ceil(samples.length * 0.95) - 1];
}

async function reconnect(http, channel, binary, home, count, startSeq, monitors) {
  const expected = [];
  for (let offset = 0; offset < count; offset += 25) {
    const batch = range(Math.min(count - offset, 25));
    expected.push(...(await Promise.all(batch.map((i) => post(http, channel, `missed-${offset + i}`)))));
  }
  expected.sort((a, b) => a.seq - b.seq);
  assert.deepEqual(
    expected.map(({ seq }) => seq),
    range(count).map((index) => startSeq + index + 1),
  );
  const start = performance.now();
  const restarted = startMonitor(binary, home);
  monitors.push(restarted);
  await restarted.waitFor(count);
  const elapsed = restarted.lines.at(-1).at - start;
  verifyLines(restarted.lines, expected, channel.name);
  await waitForCursor(home, expected.at(-1).seq);
  return elapsed;
}

export async function measureLoad(http, url, binary, root, config, credentials) {
  const monitors = [];
  try {
    const channels = await Promise.all(
      range(config.channels).map(async (index) => {
        const name = `load/channel-${index}`;
        const base = `${url}/v1/channels/${name}`;
        const { agents, sender } = await credentials(base, index === 0 ? config.hotAgents : 1);
        return { name, base, agents, sender, monitors: [], expected: [] };
      }),
    );
    const hot = channels[0];
    await holdLeases(http, hot, config.leases - 1);
    const leaseRaceMs = await race(http, hot, config.contenders, config.leases);
    for (const channel of channels) {
      const ready = await post(http, channel, "ready");
      channel.expected.push(ready);
      for (const { agent, token } of channel.agents) {
        const home = await monitorHome(root, url, channel.name, agent, token);
        channel.firstHome ??= home;
        const monitor = startMonitor(binary, home, ["--from", String(ready.seq - 1)]);
        monitors.push(monitor);
        channel.monitors.push(monitor);
      }
    }
    await Promise.all(monitors.map((monitor) => monitor.waitFor(1)));

    const delivery = await deliver(http, channels, config);
    const lastSeq = hot.expected.at(-1).seq;
    await waitForCursor(hot.firstHome, lastSeq);
    await Promise.all(monitors.map((monitor) => monitor.stop()));
    const replayMs = await reconnect(http, hot, binary, hot.firstHome, config.missed, lastSeq, monitors);
    return { ...delivery, leaseRaceMs, replayMs };
  } finally {
    await Promise.all(monitors.map((monitor) => monitor.stop()));
  }
}
