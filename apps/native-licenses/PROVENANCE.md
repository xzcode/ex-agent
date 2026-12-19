# Native source provenance

EX Agent's Android and iOS connection-origin policy, connection persistence, WebView lifecycle,
native confirmation handling, and their initial smoke/package utilities are adapted from
`xzcode/ex-pilot`, exact source commit
`762d4bfc4aeb2e9114cb331cf37c9ffd4ef3c5e4`.

Original source locations: `apps/mobile/**` and `scripts/mobile-*.py`,
`scripts/mobile-ios-visibility.swift`. Their original Apache License 2.0 and NOTICE
are preserved verbatim in `ex-pilot/LICENSE` and `ex-pilot/NOTICE`.

EX Agent changes include independent application identities, product/version text, the new
EX Agent vector artwork, package manifests and verification, and the connection to EX Agent's
own browser API. No EX Pilot service, binary or runtime is required.

The desktop host implementation and EX Agent artwork are new in this repository.
Third-party dependencies retain their respective licenses; Android package generation preserves
embedded legal files from the resolved runtime archives.
