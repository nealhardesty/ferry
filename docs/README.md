# Ferry documentation

The four documents at the top of the repository are the specification:

| Document | Answers |
|---|---|
| [README.md](../README.md) | What Ferry is, how to get it, how to build it |
| [SPEC.md](../SPEC.md) | What Ferry does, and the exact rule for each case |
| [ARCHITECTURE.md](../ARCHITECTURE.md) | How it is built and why |
| [ROADMAP.md](../ROADMAP.md) | What is planned, what is unknown, what is parked |

This folder holds what sits beside them.

## Setup guides

| Guide | For | State |
|---|---|---|
| [Your own Google client ID](guides/google-client-id.md) | Signing in to Google Drive (SPEC §8.5) | Drafted from documentation; not yet walked through with Ferry (V-03) |
| Nightly sync with a Shortcuts automation | Dependable scheduled sync on iPhone (SPEC §21.1) | Phase 3 |
| Installing Ferry's certificate authority | Web shares without a browser warning (SPEC §12.6) | Phase 6 |

## The handbook

Ferry carries its own handbook: short pages bundled with the app and published here, from one source (SPEC §22.5). It starts in phase 2. The pages will live in `docs/handbook/`.

## Design

[`design/`](design/README.md) holds the app icon's master artwork and its colours. `make icon` renders it.

## Handoffs

[`handoff/`](handoff/) holds a short note from whoever last worked on each area: what exists, how to run and test it, what is unfinished, what surprised them. AGENTS.md describes the form.

| Note | Covers |
|---|---|
| [scaffolding.md](handoff/scaffolding.md) | The build, the workspace skeleton and the documents |
