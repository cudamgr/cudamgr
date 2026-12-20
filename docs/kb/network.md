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
| TLS | `rustls-tls-native-roots` | No OpenSSL headers needed to build; trusts the operating system store, so a corporate CA that intercepts TLS is trusted once it is installed there |
| `https_only` | on | A redirect cannot silently downgrade a 4 GB download to cleartext |
| `connect_timeout` | 15 s | Fail fast when the network is simply unreachable |
| `read_timeout` | 60 s idle | A whole-request timeout used to cap downloads at 60 s; this is per read, so a slow link may take as long as it needs |
| redirects | 5 | NVIDIA redirects to a CDN, but a chain longer than that is a loop |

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
adds the same proxy line for transport failures. A 4 GB download that dies part
way through is the case that matters: the retry logic resumes a `.part` file
three times before giving up, and without this line the last thing the user sees
is `error sending request`.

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
