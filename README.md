# lkgrep

**lkgrep** is a high-speed hybrid text search utility written in Rust that accelerates pattern matching across large logs and datasets using **Multi-Core CPU (`rayon`)** and **Cross-Vendor Vulkan GPU (`wgpu`)** compute shaders.

Part of the [LogKlerk](https://github.com/logklerk) ecosystem.

## Key Features

- **Hybrid Compute Engine:** Automatically routes workloads between Multi-Core CPU and Vulkan GPU based on configurable file size thresholds (`GPU_THRESHOLD_MB`), or overrides directly via CLI flags (`-gpu`, `-cpu`, `-auto`).
- **Workgroup Reduction Shader (WGSL):** Uses 256-thread workgroup shared memory to minimize global VRAM atomic contention during high-frequency pattern matches.
- **Line & Offset Resolution:** Resolves raw byte match offsets into deduplicated line numbers and full matching lines.
- **Case-Insensitive & Filtered Output:** Supports ASCII case-insensitive matching (`-i`), chronological offset sorting (`-oldest`), match count summaries (`-c`), and output line limits (`-n`).
- **Zero-Friction Config & NixOS Support:** Reads defaults from `./lkgrep.conf` or `~/.config/lkgrep/lkgrep.conf` and automatically configures temporary shader cache paths to prevent NVIDIA driver permission errors.

## Installation

### From `crates.io`
```bash
cargo install lkgrep

```

### From Source

```bash
git clone [https://github.com/logklerk/lkgrep.git](https://github.com/logklerk/lkgrep.git)
cd lkgrep
cargo build --release

```

## Usage

```bash
lkgrep "<pattern>" <target_file> [options]

```

### CLI Options

| Flag | Description |
| --- | --- |
| `-gpu`, `--gpu` | Force Vulkan GPU compute execution |
| `-cpu`, `--cpu` | Force Multi-Core CPU execution |
| `-auto`, `--auto` | Auto-select compute engine based on file size |
| `-i`, `--ignore-case` | Perform case-insensitive matching |
| `-oldest`, `--oldest` | Sort results chronologically from the earliest offset |
| `-n <num>` | Maximum matching lines to display (`50` default, `0` for unlimited) |
| `-c`, `--count` | Print match count summary only |

### Examples & Real-World Benchmarks

Both benchmarks below scan `/srv/logs/log.md` for `"vi "` with chronological sorting (`-oldest`), locating **1,884 matches across 1,873 lines** and displaying the first 50 results.

#### 1. Multi-Core CPU Mode (`-cpu`)

```bash
lkgrep "vi " /srv/logs/log.md -cpu -oldest

```

* **Hardware:** Intel Core i3 (11th Gen) on NixOS
* **Execution Time:** `0.0797s`
* **Explanation:** Splits the input buffer into 1 MB chunks and scans across all CPU threads in parallel using `rayon`, followed by parallel unstable sorting (`par_sort_unstable`) to preserve chronological line order.

#### 2. Vulkan GPU Compute Mode (`-gpu`)

```bash
lkgrep "vi " /srv/logs/log.md -gpu -oldest

```

* **Hardware:** NVIDIA GeForce MX350 (Vulkan backend via `wgpu`) on NixOS
* **Execution Time:** `0.0674s` (~18% faster than CPU mode, including host-to-device buffer upload and readback)
* **Explanation:** Dispatches a 256-thread WGSL compute shader across the file buffer, recording match offsets in VRAM before mapping results back to host memory for deduplicated line resolution.

## Configuration (`lkgrep.conf`)

Place `lkgrep.conf` in the current working directory or `~/.config/lkgrep/lkgrep.conf`:

```ini
[settings]
# Compute backend: "auto", "gpu", "cpu"
SEARCH_ENGINE="auto"

# Preferred GPU device when multiple are available: "discrete", "integrated", "auto"
GPU_PREFERENCE="discrete"

# Minimum file size (MB) to automatically switch to GPU
GPU_THRESHOLD_MB=500

# Sort matches starting from the earliest byte offset (true/false)
SORT_OLDEST=true
```
Berikut adalah isi lengkap bagian **Examples & Real-World Benchmarks** untuk `README.md` (dalam bahasa Inggris sesuai README sebelumnya) yang sudah membaca dan merangkum detail dari kedua *screenshot* (`cpu-benchmark-on-intel-i3-gen11.png` dan `gpu-benchmark-on-nvidia-mx350.png`):

---

### Examples & Real-World Benchmarks

Both benchmarks below query `/srv/logs/log.md` on **NixOS** for the substring `"vi "` with chronological sorting enabled (`-oldest`). Across both runs, `lkgrep` accurately resolves **1,884 total pattern occurrences across 1,873 unique lines** (displaying the first 50 matches by default, starting from line `1209` through line `1956`).

#### 1. Multi-Core CPU Benchmark (`-cpu`)
![CPU Benchmark](assets/cpu-benchmark-on-intel-i3-gen11.png)
```bash
lkgrep "vi " /srv/logs/log.md -cpu -oldest

```
* **Environment:** Intel Core i3 (11th Gen) on NixOS
* **Command:** `lkgrep "vi " /srv/logs/log.md -cpu -oldest`
* **Result:** `Found 1884 matches across 1873 lines (shown: 50) in 0.0797s`
* **How it works:** The file buffer is partitioned into 1 MB chunks and scanned concurrently across all available CPU cores via `rayon`, followed by a parallel unstable sort (`par_sort_unstable`) to guarantee chronological line order (`1209`, `1417`, `1419`, etc.) before deduplicating and printing the matching lines.

#### 2. Vulkan GPU Compute Benchmark (`-gpu`)
![GPU Benchmark](assets/gpu-benchmark-on-nvidia-mx350.png)
```bash
lkgrep "vi " /srv/logs/log.md -gpu -oldest

```
* **Environment:** NVIDIA GeForce MX350 (Vulkan backend via `wgpu`) on NixOS
* **Command:** `lkgrep "vi " /srv/logs/log.md -gpu -oldest`
* **Result:** `Found 1884 matches across 1873 lines (shown: 50) in 0.0674s`
* **How it works:** Dispatches a 256-thread WGSL compute shader across the target buffer in VRAM, accumulating match offsets via workgroup shared-memory reduction before mapping the buffer back to host memory for parallel newline indexing and line resolution—completing ~15.4% faster than CPU mode (`0.0674s` vs `0.0797s`), inclusive of PCIe buffer upload and readback overhead.

## License

MIT

