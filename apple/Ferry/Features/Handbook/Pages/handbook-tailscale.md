# Tailscale

*Reaching a server at home from anywhere, and what Ferry says when it cannot.*

Tailscale joins your devices into a private network of their own. With it, the phone reaches a server at home from any network, by the server's Tailscale name or address. Ferry works with Tailscale; it does not contain it. Install the Tailscale app and sign in there.

## A connection with two addresses

An SMB or WebDAV connection can have a second address, under Away Address in its settings.

| Address | Used |
|---|---|
| The address | First, always. Usually the one on your home network |
| Away address | When the first does not answer. Usually the server's Tailscale name, such as `nas.tail1234.ts.net`, or its `100.` address |

At home Ferry uses the fast local address; away it falls back to Tailscale by itself. A connection whose address is a Tailscale one is marked in Browse.

## Tailscale is off

When a server can only be reached through Tailscale and Tailscale is not connected, Ferry says so in those words, not "server unreachable". A sync shows Tailscale is off, with a button that opens the Tailscale app. Connect, and the sync runs.

## Only with Tailscale

A sync's conditions include Only With Tailscale Connected. Use it for a sync that should never try the server over anything else.

## What Ferry can see

Ferry looks at the phone's VPN interface for an address in Tailscale's range. It never reads the mobile network's addresses, which can fall in the same range. Another VPN that uses that range looks the same to Ferry.

## In the background

iOS keeps Tailscale connected with Ferry closed if Tailscale is set to stay on. If it disconnects overnight, the sync waits and says why.
