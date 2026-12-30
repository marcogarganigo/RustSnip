---
type: decision
status: accepted
area: release
decided: 2026-12-30
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0013: Code-sign the exe with a local self-signed certificate

## Context

The released `rustsnip.exe` had no Authenticode signature, so Windows showed the "unknown publisher" warning when the exe started. No code-signing certificate existed on the build machine and a CA-issued certificate costs money.

## Decision

- Create a self-signed code-signing certificate in the current user's certificate store: subject `CN=Marco Garganigo`, friendly name "RustSnip Code Signing", EKU code signing, RSA 2048, SHA-256, valid 3 years. The private key stays in the user's store.
- Sign the release exe with `signtool sign /fd SHA256 /sha1 <thumbprint> /d RustSnip target\release\rustsnip.exe`.
- Trust the public certificate on this PC in `LocalMachine\Root` and `LocalMachine\TrustedPublisher`, so Windows reports the signature as valid here.
- Re-sign the exe after every release build; the build itself does not sign.

## Why

- On this PC, `Get-AuthenticodeSignature` reports `Valid` and the publisher is shown as Marco Garganigo.
- No recurring cost and no new crate; signing is one `signtool` call with the Windows SDK already installed.
- The signature also detects later changes to the exe.

## Consequences

- The signature is valid on this PC (certificate trusted). On other PCs Windows still shows an unknown publisher until the certificate is trusted there or the exe is signed with a CA-issued code-signing certificate. SmartScreen reputation is not gained.
- Microsoft Defender SmartScreen still shows "Windows protected your PC" ("PC protetto da Windows") for the downloaded zip or exe, on this PC too, because a self-signed certificate has no reputation. The publisher line shows Marco Garganigo, which proves the signature is present. On this PC the user chooses "Run anyway" once, or removes the Mark-of-the-Web (`Unblock-File` on the zip or exe); only a CA-issued OV/EV code-signing certificate removes the prompt on every PC.
- The signed exe is 3,702,176 bytes, 1,440 bytes more than the unsigned build ([[BENCHMARK]]).
- If the certificate expires or is lost, create a new one, replace the trusted certificate and re-sign following the steps in this ADR.
- Signature checks pass only while the exe is not modified after signing (the zip stores it as-is).

## Alternatives considered

- **CA-issued OV/EV certificate:** the only option that shows a trusted publisher on every PC, but costs money and needs identity validation; not chosen now.
- **No signature:** rejected; the user asked to remove the "not safe" warning.

## Links

- [[Platform-and-Shell]], [[Known-Limitations]], [[ADR-0009-portable-zip-distribution]], [[v0.1.1]]
