# lkgrep

High-speed hybrid text search utility built in Rust, combining **Multi-Core CPU (`rayon`)** and **Cross-Vendor Vulkan GPU (`wgpu`)** acceleration.

## Features

- **Hybrid Execution:** Automatically switches between multi-core CPU and Vulkan GPU compute shaders based on file size (`GPU_THRESHOLD_MB`) or explicit CLI flags.
- **Line & Offset Resolution:** Resolves byte offsets into deduplicated line numbers and matching lines.
- **Workgroup Reduction:** Uses WGSL workgroup shared memory (`256` threads) to minimize atomic contention on global VRAM.
- **Flexible Configuration:** Supports `./lkgrep.conf` or `~/.config/lkgrep/lkgrep.conf` with CLI flag overrides.

## Installation & Build

```bash
cargo build --release
```

## Usage

```bash
lkgrep "<pattern>" <file> [options]

```

### Options

| Flag | Description |
| --- | --- |
| `-gpu`, `--gpu` | Force Vulkan GPU search |
| `-cpu`, `--cpu` | Force Multi-Core CPU search |
| `-auto`, `--auto` | Auto-select engine based on file size |
| `-i`, `--ignore-case` | Case-insensitive matching |
| `-oldest`, `--oldest` | Sort matches chronologically by offset |
| `-n <num>` | Max lines to print (default: `50`, `0` = all) |
| `-c`, `--count` | Print match summary only |

### Examples

```bash
# Search and display up to 50 matching lines
lkgrep "linux" /srv/lk/merged.csv

# Case-insensitive search, output all matching lines
lkgrep "linux" /srv/lk/merged.csv -i -n 0

# Force GPU execution and print match count only
lkgrep "ERROR_500" server.log -gpu -c

```

## Configuration (`lkgrep.conf`)

```ini
[settings]
SEARCH_ENGINE="auto"
GPU_PREFERENCE="discrete"
GPU_THRESHOLD_MB=500
SORT_OLDEST=true

```
