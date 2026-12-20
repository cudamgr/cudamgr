#!/usr/bin/env bash
# Compile and run a CUDA kernel with a CudaMgr-installed toolkit, on a real GPU.
#
# `cargo test` proves the installer downloads and unpacks the right archives, and
# the arm64 workflow proves the ARM plan resolves. Neither proves that the nvcc we
# put on disk can compile a kernel and that the kernel runs on silicon. This does.
#
# It builds inside a container on purpose. A CUDA 12.x install cannot compile on a
# bleeding-edge host: glibc 2.41+ and glibc's `bits/mathcalls.h` collide with
# CUDA's `crt/math_functions.h` over `noexcept`, for every host compiler and with
# no working flag (see src/system/glibc.rs). The installer is still the one under
# test - the container only lends its libc and its GPU.
#
# Usage:
#   scripts/gpu-smoke.sh                 # uses the selected version from `cudamgr list`
#   scripts/gpu-smoke.sh 12.6.3          # or name one
#   IMAGE=nvidia/cuda:12.6.3-base-ubuntu24.04 scripts/gpu-smoke.sh
#
# Requires: docker, an NVIDIA GPU with a working driver, and one of:
#   - nvidia-container-toolkit installed and `nvidia-ctk cdi generate` run
#     (Docker 25+ accepts `--device nvidia.com/gpu=all`), or
#   - the `nvidia` runtime registered with the Docker daemon (`--gpus all`).
# Exit: 0 only if the kernel's result matches the CPU-computed answer.
set -euo pipefail

IMAGE="${IMAGE:-nvidia/cuda:12.6.3-base-ubuntu24.04}"
VERSION="${1:-}"

die() { printf 'gpu-smoke: %s\n' "$*" >&2; exit 1; }

command -v docker >/dev/null || die "docker not found"
docker info >/dev/null 2>&1 || die "cannot talk to the docker daemon (is it running? are you in the docker group?)"
command -v nvidia-smi >/dev/null || die "nvidia-smi not found - no NVIDIA driver on this host"

# Which prefix to test. `list --json` is the source of truth, so the script
# checks the same tree the CLI would report as selected rather than guessing.
if [ -z "$VERSION" ]; then
    VERSION="$(cudamgr list --json | python3 -c '
import json, sys
data = json.load(sys.stdin)["data"]
print(data.get("active") or data.get("selected") or "")
')"
    [ -n "$VERSION" ] || die "no selected version; pass one, e.g. scripts/gpu-smoke.sh 12.6.3"
fi

PREFIX="${CUDA_PREFIX:-$HOME/.cudamgr/versions/$VERSION}"
[ -x "$PREFIX/bin/nvcc" ] || die "no nvcc at $PREFIX/bin/nvcc (is $VERSION installed?)"

# Compile for the architecture actually present. nvcc's default is a low
# baseline whose PTX would have to JIT at every run; naming the real one is what
# a user following `doctor`'s compute-capability line would do.
ARCH="$(nvidia-smi --query-gpu=compute_cap --format=csv,noheader | head -1 | tr -d '.')"
[ -n "$ARCH" ] || die "could not read compute capability from nvidia-smi"

echo "prefix : $PREFIX"
echo "nvcc   : $("$PREFIX/bin/nvcc" --version | tail -1)"
echo "gpu    : $(nvidia-smi --query-gpu=name,driver_version,compute_cap --format=csv,noheader | head -1)"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# The device name and the expected sum are computed here, on the host, so the
# kernel is checked against an independent answer instead of printing a number
# that only looks plausible.
cat > "$WORK/add.cu" <<'KERNEL'
#include <cstdio>
#include <cuda_runtime.h>

__global__ void add(const int* a, const int* b, int* c, int n) {
    int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < n) c[i] = a[i] + b[i];
}

int main() {
    const int n = 1 << 20;
    const size_t bytes = n * sizeof(int);
    int *a = new int[n], *b = new int[n], *c = new int[n];
    long long expect = 0;
    for (int i = 0; i < n; i++) { a[i] = i; b[i] = 2 * i; expect += 3LL * i; }

    int *da, *db, *dc;
    if (cudaMalloc(&da, bytes) != cudaSuccess) { printf("MALLOC FAILED: %s\n", cudaGetErrorString(cudaGetLastError())); return 1; }
    cudaMalloc(&db, bytes);
    cudaMalloc(&dc, bytes);
    cudaMemcpy(da, a, bytes, cudaMemcpyHostToDevice);
    cudaMemcpy(db, b, bytes, cudaMemcpyHostToDevice);

    add<<<(n + 255) / 256, 256>>>(da, db, dc, n);
    cudaError_t err = cudaGetLastError();
    if (err != cudaSuccess) { printf("KERNEL FAILED: %s\n", cudaGetErrorString(err)); return 1; }
    cudaMemcpy(c, dc, bytes, cudaMemcpyDeviceToHost);

    long long got = 0;
    for (int i = 0; i < n; i++) got += c[i];

    cudaDeviceProp p;
    cudaGetDeviceProperties(&p, 0);
    int major = 0, minor = 0;
    cudaDeviceGetAttribute(&major, cudaDevAttrComputeCapabilityMajor, 0);
    cudaDeviceGetAttribute(&minor, cudaDevAttrComputeCapabilityMinor, 0);

    printf("device   : %s\n", p.name);
    printf("compute  : %d.%d (%d SMs)\n", major, minor, p.multiProcessorCount);
    printf("runtime  : CUDA %d.%d\n", CUDART_VERSION / 1000, CUDART_VERSION % 1000 / 10);
    printf("sum      : %lld\n", got);
    printf("expected : %lld\n", expect);
    printf("verdict  : %s\n", got == expect ? "CORRECT" : "WRONG");

    cudaFree(da); cudaFree(db); cudaFree(dc);
    return got == expect ? 0 : 2;
}
KERNEL

# Prefer CDI, which needs no daemon-wide runtime registration; fall back to
# `--gpus all` for hosts that registered the nvidia runtime instead.
if docker run --rm --device nvidia.com/gpu=all "$IMAGE" true >/dev/null 2>&1; then
    GPU_FLAGS=(--device nvidia.com/gpu=all)
elif docker run --rm --gpus all "$IMAGE" true >/dev/null 2>&1; then
    GPU_FLAGS=(--gpus all)
else
    die "no GPU passthrough: run 'sudo nvidia-ctk cdi generate --output=/etc/cdi/nvidia.yaml' or register the nvidia runtime"
fi

# g++ is installed in the throwaway container because $PREFIX ships the CUDA
# toolchain, not a host compiler.
docker run --rm \
    "${GPU_FLAGS[@]}" \
    -v "$PREFIX:/opt/cuda:ro" \
    -v "$WORK:/work" -w /work \
    -e LD_LIBRARY_PATH=/opt/cuda/lib64 \
    -e ARCH="sm_$ARCH" \
    -e MAJOR="${VERSION%%.*}" \
    "$IMAGE" bash -c '
        set -e
        apt-get update -qq >/dev/null 2>&1

        # nvcc refuses a host compiler newer than the release supports, and the
        # limits differ per CUDA line: 11.x stops at gcc 11, 12.x at gcc 13,
        # 13.x at 14. Installing the container default (gcc 13) is what made the
        # selected-version run fail with "#error -- unsupported GNU version".
        # So take the newest compiler this toolchain line actually accepts.
        case "$MAJOR" in
            11) MAX=11 ;;
            12) MAX=13 ;;
            13) MAX=14 ;;
            *)  MAX=13 ;;
        esac
        CXX=""
        for n in $(seq "$MAX" -1 9); do
            if apt-get install -y -qq "g++-$n" >/dev/null 2>&1; then CXX="g++-$n"; break; fi
        done
        [ -n "$CXX" ] || { echo "gpu-smoke: no acceptable g++ (<=$MAX) available for CUDA $MAJOR.x" >&2; exit 1; }
        echo "hostcxx  : $CXX ($("$CXX" -dumpversion))"

        /opt/cuda/bin/nvcc -arch="$ARCH" -ccbin "$CXX" -o add add.cu
        ./add
    ' | tee "$WORK/out.txt"

grep -q '^verdict  : CORRECT$' "$WORK/out.txt" \
    || die "kernel output did not match the CPU-computed sum"

echo "gpu-smoke: ok"
