# crypt4gh (SynapticFour fork)

Vendored from [crypt4gh 0.4.1](https://crates.io/crates/crypt4gh) (EGA-archive/crypt4gh-rust).
Apache-2.0. Upstream statements found in this tree, and the unchanged license text, are in [NOTICE](NOTICE).

Upstream author recorded in `Cargo.toml`: `Roberto <roberto.ariosa@crg.eu>`.
Upstream docs authors recorded in `docs/book.toml`: `EGA-CRG System Developers`.
No separate copyright line was present in the Rust sources.

## Why forked

Upstream `crypt4gh` 0.4.1 depends on `rust-crypto`, which is unmaintained and flagged
critical ([RUSTSEC-2022-0011](https://rustsec.org/advisories/RUSTSEC-2022-0011.html)).
`rust-crypto` is only used for OpenSSH private-key decryption (AES-CTR/CBC + scrypt/bcrypt KDF);
Crypt4GH payload encryption already uses libsodium ChaCha20-Poly1305.

This fork replaces `rust-crypto` with RustCrypto `aes`, `ctr`, `cbc`, `scrypt`, and `bcrypt-pbkdf`.
Crypt4GH payloads stay on libsodium ChaCha20-Poly1305. Each data segment already draws its own
nonce (`encrypt` in `src/lib.rs`). OpenSSH ed25519 keys are converted with
`crypto_sign_ed25519_pk_to_curve25519` (`src/keys.rs`). Passphrase-protected Crypt4GH keys are
decrypted with `open`, so a wrong passphrase fails the Poly1305 tag. Debug logs do not print
secret, shared, or derived key bytes.

Ferrum's current vendor is a later EGA tree that dropped libsodium and replaced `crypto_kx` with
`curve25519-dalek` 5.1. That replacement is not this fork: X25519 here stays in libsodium.

Wired via `[patch.crates-io]` in this workspace's `Cargo.toml`, and in Helix's `Cargo.toml`,
because a patch in this repo does not apply when Helix is the workspace root.

## Command-line tool behind a feature (2026-11-20)

`clap`, `pretty_env_logger` and `rpassword` are optional and the `crypt4gh` binary needs
`--features bin`. HelixTest only uses the library, so these crates (and `atty`, unsound and
unmaintained, which clap 3 pulls in) are no longer in HelixTest's dependency tree.
