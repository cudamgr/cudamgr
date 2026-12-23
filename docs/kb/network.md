# Network, proxies and offline behaviour

Everything cudamgr downloads comes from `https://developer.download.nvidia.com`.
This page records what the client does about proxies, certificates and being
offline, and how each statement was checked. Nothing here is a guess: the proxy
section was measured against the released binary on 21 December 2026
(`0.6.10`), because the previous claim in `DEVELOPER.md` ("proxy support: not
covered yet") could not say whether proxies worked at all.

## The client

`install::downloader::build_client` is the only place an HTTP client is built, so
these settings apply to every request in the program.

| Setting | Value | Why |
| --- | --- | --- |
| TLS | `rustls-tls-native-roots` plus `rustls-tls-webpki-roots` | No OpenSSL headers needed to build. Native roots trust a corporate CA that intercepts TLS once it is installed in the OS store. Built-in Mozilla roots keep a minimal image working when it ships no certificates at all. Both are needed; see Certificates below |
| `https_only` | on | A redirect cannot silently downgrade a 4 GB download to cleartext |
| `connect_timeout` | 15 s | Fail fast when the network is simply unreachable |
| `read_timeout` | 60 s idle | A whole-request timeout used to cap downloads at 60 s; this is per read, so a slow link may take as long as it needs |
| redirects | 5 | NVIDIA redirects to a CDN, but a chain longer than that is a loop |

## Mirrors

A machine with no route to NVIDIA needs its own copy of what this tool downloads.
Two variables replace the two origins, and nothing else about the path changes:

| Variable | Default | Covers |
| --- | --- | --- |
| `CUDAMGR_MIRROR` | `https://developer.download.nvidia.com` | CUDA redistributables and cuDNN |
| `CUDAMGR_PYPI_MIRROR` | `https://pypi.nvidia.com` | TensorRT wheels |

The paths under each base are NVIDIA's own (`/compute/cuda/redist/`,
`/compute/cudnn/redist/`, `/tensorrt-cu12-libs/`), so a mirror is expected to be a copy
of the origin's tree, which is how `rsync`, Artifactory remote repositories and most
internal caches lay it out.

Two properties are deliberate:

- **https only, including mirrors.** The client refuses a cleartext URL so a redirect
  cannot downgrade a multi-gigabyte download, and a mirror is not an exception. An
  internal mirror that only speaks http needs a TLS front. The refusal names the
  variable, before any of the ten candidate patch versions is tried, because ten copies
  of the same error hide the one that matters.
- **A mirror moves trust to the mirror, and this page says so rather than the code
  assuming otherwise.** Every artifact is still checked against the digest in the
  manifest, but the manifest itself comes from the mirror, so a mirror that serves
  different manifests can serve different artifacts. That is what mirroring means; it is
  an operator decision, not a user preference.

Measured on 2026-12-21 against the released binary:

```
$ CUDAMGR_MIRROR=http://mirror.internal cudamgr install 12.6 --dry-run
error: CUDAMGR_MIRROR must start with https:// (got 'http://mirror.internal'). An internal
mirror that only speaks http needs a TLS front; the download client refuses cleartext so a
redirect cannot downgrade an install.

$ CUDAMGR_MIRROR=https://mirror.invalid cudamgr install 12.6 --dry-run
Last error: Download failed: Fetch manifest: error sending request for url
(https://mirror.invalid/compute/cuda/redist/redistrib_12.6.0.json)
```

The second line is the point of the feature: the request went to the mirror, not to
NVIDIA, and the failure says which host answered nothing.

`cudamgr update` has a third origin, GitHub, and its own variable: `CUDAMGR_BASE_URL`
points it at a release directory, and `--version` names the release so the
`/releases/latest` lookup is skipped. A machine with no route out can therefore update
itself from a mirror, and the ed25519 signature over `SHA256SUMS` is still checked
against the key compiled into the binary, so a mirror can withhold an update but cannot
forge one. The recipe is in [self-update.md](self-update.md).

## Proxies

There is no proxy code in cudamgr. `reqwest` reads the usual environment
variables itself (this is on by default, not behind a feature flag) and cudamgr
inherits the result. That is the right design, because it makes cudamgr behave
like `curl`, `pip` and `npm` on the same machine.

What was measured, using a dead proxy on `127.0.0.1:9` and observing whether
`cudamgr list --available` reached NVIDIA or fell back to the built-in registry:

| Environment | Result | Meaning |
| --- | --- | --- |
| `HTTPS_PROXY=http://127.0.0.1:9` | offline | https requests use it |
| `https_proxy` (lowercase) | offline | same, lowercase is honoured |
| `ALL_PROXY=http://127.0.0.1:9` | offline | used as the fallback |
| `HTTP_PROXY=http://127.0.0.1:9` only | live | it does **not** apply to https, so setting only this is a silent no-op |
| `HTTPS_PROXY` plus `NO_PROXY=*` | live | bypass wins |
| `HTTPS_PROXY` plus `NO_PROXY=developer.download.nvidia.com` | live | host bypass wins |

The positive case was checked too, because "must be broken" is as wrong as
"must work": a minimal local `CONNECT` proxy on port 18888 was used as
`HTTPS_PROXY`, and it logged

```
CONNECT developer.download.nvidia.com:443 HTTP/1.1
```

while the command printed `Version list: NVIDIA release index`. The traffic
went through the proxy and the download completed.

Two things follow that are worth knowing before debugging a corporate network:

- Setting only `HTTP_PROXY` does nothing here. The URL is https, so
  `HTTPS_PROXY` or `ALL_PROXY` is the variable that matters.
- `NO_PROXY` accepts `*`, a bare host, and a host with a port. Which pattern
  matched is not reported, because reimplementing that matcher to explain it
  would risk explaining it wrongly.

### Credentials in a proxy URL

`http://user:password@proxy:3128` works, and the password never reaches the
terminal. When a message names the proxy it prints scheme and host only, plus
`(credentials hidden)`, because those messages end up in issues, chat threads
and screenshots. `redact_proxy_url` splits on the **last** `@` in the authority,
since a password may contain one. Unit tests cover both cases.

## Certificates

Measured on 2026-12-21, `ubuntu:24.04` with `--gpus all`, a non-root user and a
bind-mounted state directory, which is the ordinary shape of a container job:

```
$ docker run --rm --gpus all --user "$(id -u):$(id -g)" -e HOME=/tmp/home \
    -v /var/tmp/ctr:/tmp/home/.cudamgr -v ./cudamgr:/cudamgr:ro ubuntu:24.04 \
    /cudamgr install 12.6 --minimal --dry-run
error: Download failed: No redist manifest found for CUDA 12.6 (...)
Last error: Download failed: Fetch manifest: error sending request for url (...)
```

There was no network problem. `ubuntu:24.04` ships **no** `/etc/ssl/certs` at all:
`apt-get install ca-certificates` is the first thing a Dockerfile usually does. TLS
had nothing to verify NVIDIA's certificate against, and reqwest reports that as
"error sending request", which reads like an outage.

Two things changed because of it:

| Change | Effect |
| --- | --- |
| `build_client` also loads the built-in webpki (Mozilla) roots | The same command in the same image now prints the plan and downloads. No `ca-certificates` needed for NVIDIA's own certificate |
| `ca_bundle_hint_line` runs on a transport failure | If no readable bundle exists anywhere (`/etc/ssl/certs/ca-certificates.crt` and the other five distribution paths, or `SSL_CERT_FILE`), the failure adds a line saying so, which is what catches a proxy that re-signs TLS with an internal CA |

The native store is still consulted first, so a machine with an internal CA behaves
exactly as before. The hint is deliberately silent whenever a bundle exists: a wrong
"install ca-certificates" sends the user after the wrong problem.

Checked after the change, same image, still no `/etc/ssl/certs`:

```
📋 Install plan
  Version    12.6.3
  Profile    minimal (compiler, runtime, headers)
  Download   82.5 MB across 6 components
```

and a real `install 12.6 --minimal` followed by `verify 12.6` passed all five checks,
including `nvcc Cuda compilation tools, release 12.6, V12.6.85`.

Handing a container a bundle by hand also works, and is still the answer for a proxy
CA. Mount the **target** of the symlink too, not just the directory:

```sh
# /etc/ssl/certs/ca-certificates.crt is a symlink into /etc/ca-certificates on
# Arch and CachyOS hosts. Mounting only /etc/ssl/certs leaves it dangling, and
# TLS fails in exactly the way this section describes.
docker run --rm --gpus all \
  -v /etc/ssl/certs:/etc/ssl/certs:ro \
  -v /etc/ca-certificates:/etc/ca-certificates:ro \
  ubuntu:24.04 /cudamgr install 12.6 --minimal --dry-run
```

## When the network is not there

`list` and `list --available` do not fail without a network: they fall back to
the version list compiled into the binary and say so. Until `0.6.11` they said
`built-in registry (offline)` and nothing else, which is a dead end for someone
whose network is fine and whose proxy is not. Now the output adds the cause and,
if one is configured, the proxy:

```
  Version list: built-in registry (offline)
  Cause: Download failed: Fetch version index: error sending request for url (...)
  Proxy: http://127.0.0.1:9 from HTTPS_PROXY. If that proxy cannot reach NVIDIA, unset it or add developer.download.nvidia.com to NO_PROXY.
```

`install` and `download` cannot fall back, so they fail, and the error printer
adds the same proxy line for transport failures, followed by the certificate line
when the machine has no readable bundle. A 4 GB download that dies part way
through is the case that matters: the retry logic resumes a `.part` file three
times before giving up, and without these lines the last thing the user sees is
`error sending request`.

`--json` is unchanged by this. The document already carries the source of the
version list, and adding a field would be a schema change that existing CI
guards would not expect.

## Checking this page again

```bash
# Should go offline: the proxy cannot connect.
env HTTPS_PROXY=http://127.0.0.1:9 cudamgr list --available

# Should go live regardless of the proxy: NO_PROXY bypasses it.
env HTTPS_PROXY=http://127.0.0.1:9 NO_PROXY='*' cudamgr list --available
```

If a future change makes the first command print `NVIDIA release index`, then
proxy variables stopped being honoured, and something in the client builder
changed.

## The one file that has to be cached to install offline

`redistrib_<full version>.json` names every artifact, its URL and its digest. Every
successful fetch is written to `<root>/cache/manifests/` (`manifest_cache_path` in
`src/install/redist.rs`), and a failed fetch falls back to the cached copy with one line on
stderr. A stale manifest is safe because the digests still decide; an absent one is the
failure that used to make an air-gapped install impossible even with every archive on disk.
The full recipe, and the measured run, are in
[install-pipeline.md](install-pipeline.md#offline-and-what-it-still-needs).

cuDNN has the same cache since `0.80.0`, under a `cudnn_` prefix because CUDA and cuDNN
numbers look alike (`9.17.1` is a cuDNN release) and a shared file name would let one release
answer for the other: `<root>/cache/manifests/cudnn_redistrib_<version>.json`
(`manifest_cache_path` in `src/install/cudnn.rs`). Before it existed, a 700 MB add-on could
fail on a flaky network minutes after the same manifest had been read successfully, and
`cudnn install --dry-run` could not be run offline at all.

TensorRT has the third cache since `0.82.0`: one page per CUDA major at
`<root>/cache/tensorrt_cu<major>_libs.index.html` (`index_cache_path` in
`src/install/tensorrt.rs`). A 404 is not cached and does not consult the cache, because "this
major publishes no packages" is a real answer about today, not a network failure.

Beside it sits `<root>/cache/tensorrt_cu<major>_libs.sizes.json`, one number per wheel, learned
from the `HEAD` request the index cannot supply (it publishes a digest but no size) and read
back when there is no server. That is what lets `tensorrt install --dry-run` answer "does it
fit" offline; without it the plan carried `null` and the space check never ran.

Note that `CUDAMGR_MIRROR` must be `https` before the client will talk to it, which is also
how this path is tested: `https://127.0.0.1:1` is a closed port, so a fetch fails at the
socket in a millisecond and the fallback is the only way the install can proceed.

## The other file that makes an offline question answerable

`list --available` asks a different question: which versions exist. There used to be
only two answers, and both were wrong in the same way. Online, the live index named
what NVIDIA publishes today. Offline, the answer came from the registry table compiled
into the binary, which stops at the day the binary was built.

Measured on this host, the difference is not academic:

| Source | Versions named |
|---|---|
| Live index (`nvidia-index`) | 24 |
| Built-in table (`builtin-registry`) | 33, including releases with no redist manifest at all |
| Cached page (`nvidia-index-cache`) | 24, the same list as the live index |

So the fallback was not a smaller version of the truth, it was a different set. Since
0.25.0, every successful fetch writes the page to `<root>/cache/version-index.json`
(`version_index_cache_path`), a failed fetch reads it, and the line under the list says
which copy you are looking at:

```console
$ cudamgr list --available
...
  Version list: cached NVIDIA release index (under a minute old, network unreachable)
```

`--json` carries the same fact as `available_source`, with three values and no
ambiguity between them:

| `available_source` | Means |
|---|---|
| `nvidia-index` | Fetched during this run |
| `nvidia-index-cache` | Read from `<root>/cache/version-index.json`; may be missing a release published since |
| `builtin-registry` | No network and no cache; the table in this binary is the last resort |

The cache is written best effort and read best effort: a read-only cache directory must
not fail a list that already has its answer, and a corrupt cached page is ignored rather
than printed, because a partial page parses to a shorter list and a shorter list is
indistinguishable from "these are all the releases". It falls back to the built-in table
in that case, and the `Cause:` line still names the network error.

Two integration tests in `tests/offline_test.rs` hold it, both against
`CUDAMGR_MIRROR=https://127.0.0.1:1`: one seeds a page naming 13.5.1 and 12.6.3 and
requires the list to show them and say "cached", the other starts with no cache and
requires `builtin-registry (offline)` plus the cause. They are separate cases because the
failure mode worth catching is a fallback that fires when it should not.
