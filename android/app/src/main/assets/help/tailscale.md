# Tailscale

*Reaching a server at home from anywhere, and what Ferry says when it cannot.*

Tailscale joins your devices into a private network of their own. With it, the phone reaches a server at home from any network, by the server's Tailscale name or address. Ferry works with Tailscale and does not contain it. Install the Tailscale app and sign in there.

## A connection with two addresses

An SMB connection can have a second address, **Away address (optional)**.

| Address | When it is used |
|---|---|
| The address | First, always. Usually the one on your home network |
| The away address | When the first does not answer. Usually the server's Tailscale name, such as `nas.tail1234.ts.net`, or its address that starts with `100.` |

At home Ferry uses the fast local address. Away it uses Tailscale by itself. A WebDAV connection has one address: give it the one that works wherever you are.

## Tailscale is off

When a server can only be reached through Tailscale and Tailscale is not connected, Ferry says **Tailscale is off**, and a sync says **Waiting for Tailscale**. **Open Tailscale** leads to the app. Connect it there, and the sync runs.

## Only with Tailscale

A sync can wait until Tailscale is connected. Open the sync, then **How It Syncs**. Switch on **This Sync Has Its Own Conditions**, then **With Tailscale connected**.

## What Ferry can see

Ferry looks whether the phone's VPN has an address in Tailscale's range. Another VPN that uses that range looks the same to Ferry.

## While Ferry is closed

Android can keep Tailscale connected all the time: switch on the always-on VPN for it in Android's network settings. If it disconnects at night, the sync waits and says why.
