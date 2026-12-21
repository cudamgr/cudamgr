# Containers

A container does not have a driver. The host does, and the NVIDIA container runtime mounts
the pieces a CUDA program needs into the container: the device nodes, the driver libraries,
and the tools, `nvidia-smi` among them. Everything below follows from that one fact.

## What CudaMgr sees inside a container

| Probe | Host | Container |
|---|---|---|
| `nvidia-smi` | present | present, mounted by the runtime |
| the output format | whatever the driver prints | the same |
| `modinfo nvidia` | works | absent, there is no kernel module namespace here |
| `/proc/driver/nvidia`, `/dev/nvidia*` | present | device nodes yes, proc entries usually not |
| `~/.cudamgr` | yours | ephemeral unless mounted |

So inside a container the only driver probe that can work is `nvidia-smi`. That is worth
stating because it is exactly how a real defect hid.

## The defect this page exists for

Measured on 2026-12-21, `ubuntu:24.04` with `--gpus all`, host driver 620.85.02:

```
$ docker run --rm --gpus all ubuntu:24.04 nvidia-smi | head -3
| NVIDIA-SMI 620.85.02              KMD Version: 620.85.02     CUDA UMD Version: 13.5     |

$ docker run --rm --gpus all -v cudamgr:/cudamgr:ro ubuntu:24.04 /cudamgr doctor --json
driver: None
errors: ['No NVIDIA driver detected']
recommendations: ['Install NVIDIA drivers before installing CUDA']
```

The GPU was found, with its driver version, and the driver was reported missing. The parser
looked for `Driver Version:`, and the 620 series renamed that field to `KMD Version:` and
`CUDA Version:` to `CUDA UMD Version:`. On a host the `modinfo` fallback covered for it;
inside a container there is no `modinfo`, so the advice was to install a driver that was
demonstrably working.

The fix reads either header, and both are fixtures in `src/system/driver.rs`. The same run
after it:

```
driver: {'version': '620.85.02', 'is_installed': True, 'max_cuda_version': '13.5'}
recommendations: ['Start here: `cudamgr install 13.5 --minimal`, then ...']
```

That container is also the cleanest first-run fixture this project has: a GPU, a working
driver, and no toolkit. It is where the opening recommendation was finally observed end to
end rather than through a unit test.

## Using it

The binary is static, so the released Linux build runs in any image without dependencies.
Mount it in and ask:

```sh
docker run --rm --gpus all -v "$(command -v cudamgr)":/cudamgr:ro ubuntu:24.04 /cudamgr doctor
```

Installing a toolkit *inside* a container is usually the wrong shape, because the download
is 700 MB and the container is thrown away. Two that work:

```sh
# Keep the toolkits on the host, use them in the container.
docker run --rm --gpus all -v "$HOME/.cudamgr":/root/.cudamgr ubuntu:24.04 \
  sh -c '/cudamgr env 12.6 --shell bash'    # then eval it inside the shell

# Or use NVIDIA's images, which already carry a toolkit and need none of this.
docker run --rm --gpus all nvidia/cuda:12.6.3-devel-ubuntu22.04 nvcc --version
```

`--gpus all` requires the NVIDIA container toolkit on the host. `--runtime=nvidia` is the
older spelling of the same thing and still works. Without either, `/dev/nvidia0` is absent
and no CUDA program inside can open the device, which is a runtime fact rather than a
CudaMgr one.

## Downloading inside a minimal image

`ubuntu:24.04` has no `/etc/ssl/certs`. Until 0.7.7 that turned every download in a
container into `error sending request`, which looks like a network outage and is not
one: TLS had no certificate to verify NVIDIA against. Measured on 2026-12-21 with a
non-root user and a bind-mounted state directory, before and after the fix:

```
before: Last error: Download failed: Fetch manifest: error sending request for url (...)
after:  Download   82.5 MB across 6 components
        ℹ️  Dry run: nothing was downloaded.
```

The client now trusts the built-in Mozilla roots in addition to the native store, so
NVIDIA's own certificate verifies without `ca-certificates`. A real
`install 12.6 --minimal` in that image, as a non-root user, then passed all five
`verify 12.6` checks including `nvcc ... release 12.6, V12.6.85`.

A proxy that re-signs TLS with an internal CA still needs that CA installed, and the
failure now names the missing bundle instead of only the URL. Details and the mount
that works on Arch hosts are in `docs/kb/network.md`.

## The one thing containers do not fix

The image's libc still has to be able to parse the toolkit's headers. `ubuntu:24.04` ships
glibc 2.39, which is fine for CUDA 12.x; a rolling distribution's glibc 2.44 is not, and no
compiler flag changes that. The advice on the host is the same as inside: build in an image
whose libc CUDA understands, or use a toolkit new enough to understand the newer libc.
`cudamgr doctor` reports the version it measured and says which case you are in.

## Where the code is

| File | Responsibility |
|---|---|
| `src/system/driver.rs` | `nvidia-smi` header parsing for both formats, the `modinfo` fallback, the CUDA table compiled in |
| `src/system/gpu.rs` | GPU name, memory, compute capability, from `nvidia-smi --query-gpu` |
| `src/system/report.rs` | The first-run recommendation, which requires a driver and no toolkit |
