# Release signing key

`cudamgr-release.pem` is the public half of the ed25519 key that signs `SHA256SUMS` on every
release. It is public on purpose: verification needs it, and nothing here is a secret.

The private half is a GitHub Actions secret named `CUDAMGR_RELEASE_KEY`. It is not in this
repository, not in a release asset, and not in a backup with a friendly name. If it is lost,
a release has to be cut that trusts the old key and the new one, because a binary can only
verify releases signed by a key it already carries.

Three copies of the public key exist and two tests keep them equal:

| Copy | Where |
|---|---|
| The binary | `PINNED_KEY_HEX` in `src/update/signature.rs` |
| The installers | `RELEASE_PUBKEY` in `install.sh`, `$ReleasePublicKey` in `install.ps1` |
| This directory | `cudamgr-release.pem` |

`tests/install-sh/run.sh` compares `install.sh` with this PEM, and
`the_pinned_key_is_the_published_one` in `src/update/signature.rs` decodes this PEM and
compares it with the constant. A mismatch is a release nobody can install, discovered in CI
rather than by a user.

To verify a release by hand:

```sh
gh release download v0.7.0 -p SHA256SUMS -p SHA256SUMS.sig
openssl pkeyutl -verify -pubin -inkey cudamgr-release.pem \
  -rawin -in SHA256SUMS -sigfile SHA256SUMS.sig
```
