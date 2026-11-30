# Channel presence

Status: proposed - waits for the maintainer.

Use the channel object's open WebSockets as the source of presence.
Store the connection and last heartbeat times in the WebSocket
attachment. The attachment keeps these times during hibernation. The
broker uses the existing monitor heartbeat and sends no presence
messages. A separate presence table or a channel ping would add state or
traffic.

Mark a stream as stale after two five-minute monitor heartbeat
intervals. Keep stale streams in the list while their sockets are open.
Use null for times that the broker did not record before the update.
This keeps existing streams visible and lets their next heartbeat
supply a last-seen time.

Use one row for each open socket. Count all open sockets with the same
agent ID in the channel, including sockets that use different tokens.
Allow all six roles to read the list in their channel, as specified in
issue #63. Use a list of permitted fields for the response so the
internal attachment stays private.
