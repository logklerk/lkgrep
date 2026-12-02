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
git clone https://github.com/logklerk/lkgrep.git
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

## Examples & Real-World Benchmarks

### A. Activity Log Search (`/srv/logs/log.md`)

Both benchmarks below query `/srv/logs/log.md` on **NixOS** for the substring `"vi "` with chronological sorting enabled (`-oldest`). Across both runs, `lkgrep` accurately resolves **1,884 total pattern occurrences across 1,873 unique lines** (displaying the first 50 matches by default, starting from line `1209` through line `1956`).

#### 1. Multi-Core CPU Benchmark (`-cpu`)
![CPU Benchmark](assets/cpu-benchmark-on-intel-i3-gen11.png)
```bash
lkgrep "vi " /srv/logs/log.md -cpu -oldest
```
- **Environment:** Intel Core i3 (11th Gen) on NixOS
- **Command:** `lkgrep "vi " /srv/logs/log.md -cpu -oldest`
- **Result:** `Found 1884 matches across 1873 lines (shown: 50) in 0.0797s`
- **How it works:** The file buffer is partitioned into 1 MB chunks and scanned concurrently across all available CPU cores via `rayon`, followed by a parallel unstable sort (`par_sort_unstable`) to guarantee chronological line order (`1209`, `1417`, `1419`, etc.) before deduplicating and printing the matching lines.

#### 2. Vulkan GPU Compute Benchmark (`-gpu`)
![GPU Benchmark](assets/gpu-benchmark-on-nvidia-mx350.png)
```bash
lkgrep "vi " /srv/logs/log.md -gpu -oldest
```
- **Environment:** NVIDIA GeForce MX350 (Vulkan backend via `wgpu`) on NixOS
- **Command:** `lkgrep "vi " /srv/logs/log.md -gpu -oldest`
- **Result:** `Found 1884 matches across 1873 lines (shown: 50) in 0.0674s`
- **How it works:** Dispatches a 256-thread WGSL compute shader across the target buffer in VRAM, accumulating match offsets via workgroup shared-memory reduction before mapping the buffer back to host memory for parallel newline indexing and line resolution—completing ~15.4% faster than CPU mode (`0.0674s` vs `0.0797s`), inclusive of PCIe buffer upload and readback overhead.

---

### B. 100 MB DNA Genome Sequence Benchmark (`tests/genome.txt`)

Queries a ~100 MB synthetic DNA dataset (`A`/`C`/`G`/`T`, 80 bases per line) for the 10-mer motif `"ATGCTAGCTA"`, resolving **65 exact matches across 65 lines** (from line `511057` through line `886744`).

#### 1. Multi-Core CPU Line Resolution (`-cpu`)
![100 MB Genome CPU Benchmark on Intel i3 Gen 11](assets/genome-intel-i3-gen11-benchmark.png)
```bash
lkgrep "ATGCTAGCTA" tests/genome.txt -cpu
```
- **Environment:** Intel Core i3 (11th Gen, 4 threads) on NixOS
- **Result:** `Found 65 matches across 65 lines (shown: 50) in 0.6663s`
- **How it works:** Scans the full 100 MB sequence across 4 CPU threads, builds a parallel newline index, and outputs formatted `line:sequence` matches.

#### 2. Vulkan GPU Line Resolution (`-gpu`)
![100 MB Genome GPU Benchmark on NVIDIA MX350](assets/genome-nvidia-mx350-gpu-benchmark.png)
```bash
lkgrep "ATGCTAGCTA" tests/genome.txt -gpu
```
- **Environment:** NVIDIA GeForce MX350 (Vulkan backend via `wgpu`) on NixOS
- **Result:** `Found 65 matches across 65 lines (shown: 50) in 0.7431s`
- **How it works:** Uploads the 100 MB buffer over PCIe to the NVIDIA GeForce MX350, executes the WGSL compute shader, and maps matching byte offsets back to host memory for line resolution.

#### 3. Count-Only Throughput & NixOS Vulkan Setup (`-c`)
![100 MB Genome CPU vs GPU Count Comparison](assets/genome-benchmark-comparison.png)
```bash
lkgrep "ATGCTAGCTA" tests/genome.txt -cpu -c
lkgrep "ATGCTAGCTA" tests/genome.txt -gpu -c
```

| Mode | Backend | Output Mode | Execution Time | Matches |
| :--- | :--- | :--- | :--- | :--- |
| `-cpu -c` | Intel Core i3 (11th Gen, 4 threads) | Count only | `0.4697s` – `0.5725s` | `65` |
| `-gpu -c` | NVIDIA GeForce MX350 (Vulkan) | Count only | `0.6079s` | `65` |
| `-cpu` | Intel Core i3 (11th Gen, 4 threads) | Full line resolution (50 shown) | `0.6663s` | `65` |
| `-gpu` | NVIDIA GeForce MX350 (Vulkan) | Full line resolution (50 shown) | `0.7431s` | `65` |

- **Takeaway (Crossover Threshold):** On an entry-level discrete GPU (NVIDIA MX350 over PCIe 3.0 x4), one-time Vulkan pipeline initialization and 100 MB host-to-device buffer transfers account for the ~0.04–0.13s difference compared to 4-core CPU execution—demonstrating why `lkgrep.conf` defaults to `GPU_THRESHOLD_MB=500` in `auto` mode so GPU compute is reserved for larger workloads where parallel shader throughput amortizes PCIe transfer latency.

## NixOS Vulkan Setup

If running outside a pre-configured desktop environment on NixOS, expose the Vulkan loader and NVIDIA ICD path before invoking `-gpu`:

```bash
nix-shell -p vulkan-loader vulkan-tools --run '
  export VK_ICD_FILENAMES=/run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json
  export LD_LIBRARY_PATH=$(nix-build "<nixpkgs>" -A vulkan-loader --no-out-link)/lib:/run/opengl-driver/lib:$LD_LIBRARY_PATH
  lkgrep "ATGCTAGCTA" tests/genome.txt -gpu -c
'
```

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

## License

MIT

