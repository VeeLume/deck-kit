# Macro Deck protocol specs

Copies of the host's machine-readable protocol contracts, read by the drift tests in
`src/md_protocol/wire/drift_tests.rs`:

- `asyncapi.yaml`: the WebSocket envelope, message types and payloads
- `openapi.yaml`: the HTTP bootstrap (sessions)

Source: [Macro-Deck-App/Macro-Deck](https://github.com/Macro-Deck-App/Macro-Deck),
`docs/public/specs/`, commit `2e815bd3ec7d7df6d3ebe2d9e9532b493097becf`.
Copyright (c) 2026 Macro Deck Contributors, licensed under the Apache License 2.0.

To follow a protocol change, replace both files with the host's current ones and run
`cargo test -p macrodeck-lib`: a failing drift test names what the wire types must follow.
Update the commit above with them.
