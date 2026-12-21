# Time and disk

A first install is the moment a person decides whether this tool is fast. This page
records what was actually measured, on what, and which numbers are **not** measured so
nobody quotes them by accident.

## The rule this page follows

Wall clock is not a property of this program. The download is NVIDIA's bytes over the
user's link; the tool controls how many connections it opens (three artifacts at a time),
whether the transfer resumes, and how long extraction takes. So the numbers below are
split into the two things that do belong to the tool, and one that does not:

| Quantity | Whose it is | Measured here |
| --- | --- | --- |
| Bytes downloaded, per profile | NVIDIA's manifest | yes |
| Disk used after extraction | the profile and xz | yes for `--minimal` |
| Verification time | this tool | yes, under a second |
| Wall clock | the link | only with its throughput stated |

## Method

The release binary, not a debug build, inside the image a user gets with
`--gpus all`, as a non-root user, with the state directory bind mounted:

```sh
docker run --rm --gpus all --user "$(id -u):$(id -g)" -e HOME=/tmp/home \
  -v /var/tmp/perf:/tmp/home/.cudamgr \
  -v "$(command -v cudamgr)":/cudamgr:ro ubuntu:24.04 sh -c '
    s=$(date +%s); /cudamgr install 12.6 --minimal --yes >/tmp/i.log 2>&1; m=$(date +%s)
    /cudamgr verify 12.6 >/tmp/v.log 2>&1; e=$(date +%s)
    echo "install=$((m-s))s verify=$((e-m))s"; du -sh /tmp/home/.cudamgr/versions/12.6.3'
```

Elapsed time covers download, extraction and the marker write. `verify` is a separate
number because a user waits for both.

## Measured on 2026-12-21, cudamgr 0.10.0

| Profile | Download | Components | Install | Verify | Disk after |
| --- | --- | --- | --- | --- | --- |
| `--minimal` | 82.5 MB | 6 | 45 s | under 1 s | 549 MB |

The link during that run delivered about 1.8 MB/s, which is the number that makes the 45
seconds mean something: 82.5 MB divided by 45 s is 1.83 MB/s, so the transfer accounts for
essentially all of it. Extraction of six `tar.xz` archives hid inside the same 45 seconds
and is not separately measured.

| Profile | Download | Components | Wall clock |
| --- | --- | --- | --- |
| default (toolkit) | 1.7 GB | 17 | **not measured** |
| `--full` | 1.8 GB | 24 | **not measured** |

Both were attempted in the same container and abandoned, because the link collapsed to
36 KB/s partway through the default profile: a stopwatch there would have recorded the
network, not the tool, and the number would have been quoted as if it meant something.
The sizes come from `install --dry-run`, which is manifest data and is not affected by
the link.

You can finish the table on any machine with one command, and the result is comparable
because the byte counts are fixed:

```sh
/usr/bin/time -f '%e seconds and %M KB peak' cudamgr install 12.6 --yes
```

## What the sizes mean

- **549 MB on disk for an 82.5 MB download.** `tar.xz` is a compression ratio, not a
  size: the extracted tree is what `nvcc`, the headers and the runtime occupy. Disk
  planning uses the second number.
- **The full profile is not much larger than the default by download**, 1.8 GB against
  1.7 GB, because the maths libraries dominate both and the extra components are small.
  The difference is what they unlock, not what they weigh.
- **cuDNN adds 710 MB** and **TensorRT adds 4.39 GB**, measured separately in
  [cudnn-plan.md](cudnn-plan.md) and [tensorrt.md](tensorrt.md). TensorRT took roughly ten
  minutes on a link delivering about 7 MB/s, of which extraction was about two; that
  figure is approximate because it was read from a log rather than stopped with `date`,
  and it is labelled that way on purpose.

## Peak disk during an install

`install` downloads into the cache and extracts into a staging directory under it, then
moves the finished tree into `versions/`. The peak is therefore close to **three times the
download size** at the end of the largest artifact, and the steady state afterwards is the
extracted size. `cudnn` and `tensorrt` follow the same shape and say so before they start:
both check free space against three times the archive, and refuse rather than fill the
disk.

## Checking this page again

```bash
# Byte counts, per profile, from the manifests. These are the stable numbers.
cudamgr install 12.6 --dry-run --json
cudamgr install 12.6 --minimal --dry-run --json
cudamgr install 12.6 --full --dry-run --json
```

If a byte count moves, the profile changed and the table above is stale. If only the wall
clock moves, that is the link, and this page already says so.
