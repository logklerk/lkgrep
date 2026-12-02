use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use wgpu::util::DeviceExt;

#[derive(Debug, Clone, Copy, PartialEq)]
enum ComputeMode {
    Auto,
    Cpu,
    Gpu,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum GpuPreference {
    Auto,
    Discrete,
    Integrated,
}

#[derive(Debug, Clone)]
struct AppConfig {
    engine: ComputeMode,
    gpu_pref: GpuPreference,
    gpu_threshold_mb: u64,
    oldest: bool,
    ignore_case: bool,
    max_display: usize,
    stats_only: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            engine: ComputeMode::Auto,
            gpu_pref: GpuPreference::Discrete,
            gpu_threshold_mb: 500,
            oldest: true,
            ignore_case: false,
            max_display: 50,
            stats_only: false,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct ShaderParams {
    data_bytes: u32,
    pat_bytes: u32,
    record_offsets: u32,
    max_offsets: u32,
    ignore_case: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

fn clean_val(s: &str) -> String {
    s.trim().trim_matches('"').trim_matches('\'').trim().to_string()
}

fn load_config(config: &mut AppConfig) {
    let mut candidates = vec![PathBuf::from("lkgrep.conf")];
    if let Ok(home) = env::var("HOME") {
        candidates.push(PathBuf::from(home).join(".config/lkgrep/lkgrep.conf"));
    }

    for path in candidates {
        if let Ok(content) = fs::read_to_string(&path) {
            let mut in_settings = false;
            for raw_line in content.lines() {
                let line = raw_line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if line == "[settings]" {
                    in_settings = true;
                    continue;
                } else if line.starts_with('[') {
                    in_settings = false;
                }

                if in_settings {
                    if let Some((k, v)) = line.split_once('=') {
                        let key = clean_val(k);
                        let val = clean_val(v).to_lowercase();
                        match key.as_str() {
                            "SEARCH_ENGINE" => {
                                config.engine = match val.as_str() {
                                    "gpu" => ComputeMode::Gpu,
                                    "cpu" => ComputeMode::Cpu,
                                    _ => ComputeMode::Auto,
                                };
                            }
                            "GPU_PREFERENCE" => {
                                config.gpu_pref = match val.as_str() {
                                    "discrete" => GpuPreference::Discrete,
                                    "integrated" => GpuPreference::Integrated,
                                    _ => GpuPreference::Auto,
                                };
                            }
                            "GPU_THRESHOLD_MB" => {
                                if let Ok(mb) = val.parse::<u64>() {
                                    config.gpu_threshold_mb = mb;
                                }
                            }
                            "SORT_OLDEST" => {
                                config.oldest = val == "true" || val == "1";
                            }
                            _ => {}
                        }
                    }
                }
            }
            break;
        }
    }
}

fn print_usage() {
    eprintln!("Usage:");
    eprintln!("  lkgrep \"<pattern>\" <file> [options]");
    eprintln!("Options:");
    eprintln!("  -gpu, --gpu         Force Vulkan GPU search");
    eprintln!("  -cpu, --cpu         Force Multi-Core CPU search");
    eprintln!("  -auto, --auto       Auto-select engine based on file size");
    eprintln!("  -i, --ignore-case   Case-insensitive matching");
    eprintln!("  -oldest, --oldest   Sort matches chronologically by offset");
    eprintln!("  -n <num>            Max lines to print (default: 50, 0 = all)");
    eprintln!("  -c, --count         Print match summary only");
}

#[inline(always)]
fn ascii_lower(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b + 32 } else { b }
}

fn search_cpu(data: &[u8], pattern: &[u8], ignore_case: bool, sort_oldest: bool) -> Vec<usize> {
    if pattern.is_empty() || data.len() < pattern.len() {
        return Vec::new();
    }

    let pat_norm: Vec<u8> = if ignore_case {
        pattern.iter().map(|&b| ascii_lower(b)).collect()
    } else {
        pattern.to_vec()
    };

    let first_byte = pat_norm[0];
    let pat_len = pat_norm.len();
    let limit = data.len() - pat_len;

    let chunk_size = 1024 * 1024;
    let num_chunks = (limit / chunk_size) + 1;

    let mut matches: Vec<usize> = (0..num_chunks)
        .into_par_iter()
        .flat_map(|chunk_idx| {
            let start = chunk_idx * chunk_size;
            let end = (start + chunk_size).min(limit + 1);
            let mut local_hits = Vec::new();

            if ignore_case {
                for pos in start..end {
                    if ascii_lower(data[pos]) == first_byte {
                        let mut ok = true;
                        for j in 1..pat_len {
                            if ascii_lower(data[pos + j]) != pat_norm[j] {
                                ok = false;
                                break;
                            }
                        }
                        if ok {
                            local_hits.push(pos);
                        }
                    }
                }
            } else {
                for pos in start..end {
                    if data[pos] == first_byte && &data[pos..pos + pat_len] == pat_norm.as_slice() {
                        local_hits.push(pos);
                    }
                }
            }
            local_hits
        })
        .collect();

    if sort_oldest {
        matches.par_sort_unstable();
    }
    matches
}

fn search_gpu(
    raw_data: &[u8],
    pattern: &[u8],
    pref: GpuPreference,
    ignore_case: bool,
    sort_oldest: bool,
) -> Result<Vec<usize>, String> {
    if pattern.is_empty() || raw_data.len() < pattern.len() {
        return Ok(Vec::new());
    }

    if env::var("__GL_SHADER_DISK_CACHE_PATH").is_err() {
        let cache_dir = env::temp_dir().join("lkgrep_shader_cache");
        let _ = fs::create_dir_all(&cache_dir);
        env::set_var("__GL_SHADER_DISK_CACHE_PATH", &cache_dir);
    }

    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..Default::default()
    });

    let adapters: Vec<wgpu::Adapter> = instance.enumerate_adapters(wgpu::Backends::VULKAN);
    if adapters.is_empty() {
        return Err("No Vulkan devices detected.".into());
    }

    let adapter = adapters
        .into_iter()
        .max_by_key(|a| {
            let info = a.get_info();
            match (pref, info.device_type) {
                (GpuPreference::Discrete, wgpu::DeviceType::DiscreteGpu) => 100,
                (GpuPreference::Discrete, wgpu::DeviceType::IntegratedGpu) => 50,
                (GpuPreference::Integrated, wgpu::DeviceType::IntegratedGpu) => 100,
                (GpuPreference::Integrated, wgpu::DeviceType::DiscreteGpu) => 50,
                (GpuPreference::Auto, wgpu::DeviceType::DiscreteGpu) => 90,
                (GpuPreference::Auto, wgpu::DeviceType::IntegratedGpu) => 70,
                (_, wgpu::DeviceType::Cpu) => 10,
                _ => 20,
            }
        })
        .ok_or_else(|| "Failed to select a Vulkan GPU adapter.".to_string())?;

    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu {
        return Err("Only CPU emulator (llvmpipe) found; falling back to native CPU.".into());
    }

    eprintln!("[Vulkan GPU] Using: {}", info.name);

    let max_binding = adapter.limits().max_storage_buffer_binding_size as usize;
    let mut padded_data = raw_data.to_vec();
    let data_len = padded_data.len() as u32;
    while padded_data.len() % 4 != 0 {
        padded_data.push(0);
    }

    if padded_data.len() > max_binding {
        return Err(format!(
            "File size ({} MB) exceeds single GPU buffer limit ({} MB).",
            padded_data.len() / (1024 * 1024),
            max_binding / (1024 * 1024)
        ));
    }

    let mut padded_pat: Vec<u8> = if ignore_case {
        pattern.iter().map(|&b| ascii_lower(b)).collect()
    } else {
        pattern.to_vec()
    };
    let pat_len = padded_pat.len() as u32;
    while padded_pat.len() % 4 != 0 {
        padded_pat.push(0);
    }

    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_storage_buffer_binding_size: padded_data.len() as u32 + 1024,
                max_buffer_size: padded_data.len() as u64 + 1024,
                ..Default::default()
            },
            ..Default::default()
        },
        None,
    ))
    .map_err(|e| format!("Failed to initialize Vulkan device: {e}"))?;

    let max_offsets: u32 = 1_000_000;
    let data_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("DataBuffer"),
        contents: &padded_data,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let pat_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("PatternBuffer"),
        contents: &padded_pat,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let count_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("CountBuffer"),
        contents: bytemuck::cast_slice(&[0u32]),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    let offsets_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("OffsetsBuffer"),
        size: (max_offsets as u64) * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("ParamsBuffer"),
        contents: bytemuck::bytes_of(&ShaderParams {
            data_bytes: data_len,
            pat_bytes: pat_len,
            record_offsets: 1,
            max_offsets,
            ignore_case: u32::from(ignore_case),
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        }),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let read_count_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let read_offsets_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (max_offsets as u64) * 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let shader = device.create_shader_module(wgpu::include_wgsl!("search.wgsl"));
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: data_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: pat_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: count_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: offsets_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: params_buf.as_entire_binding() },
        ],
    });

    let total_wg = (data_len + 1023) / 1024;
    let wg_x = total_wg.min(65535);
    let wg_y = (total_wg + 65534) / 65535;

    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut cpass = encoder.begin_compute_pass(&Default::default());
        cpass.set_pipeline(&pipeline);
        cpass.set_bind_group(0, &bind_group, &[]);
        cpass.dispatch_workgroups(wg_x, wg_y, 1);
    }
    encoder.copy_buffer_to_buffer(&count_buf, 0, &read_count_buf, 0, 4);
    encoder.copy_buffer_to_buffer(&offsets_buf, 0, &read_offsets_buf, 0, (max_offsets as u64) * 4);
    queue.submit(Some(encoder.finish()));

    let count_slice = read_count_buf.slice(..);
    let offsets_slice = read_offsets_buf.slice(..);
    count_slice.map_async(wgpu::MapMode::Read, |_| {});
    offsets_slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::Maintain::Wait);

    let count_view = count_slice.get_mapped_range();
    let total_hits: u32 = *bytemuck::from_bytes(&count_view);
    drop(count_view);
    read_count_buf.unmap();

    let stored_hits = total_hits.min(max_offsets) as usize;
    let offsets_view = offsets_slice.get_mapped_range();
    let raw_offsets: &[u32] = bytemuck::cast_slice(&offsets_view);

    let mut results: Vec<usize> = raw_offsets[..stored_hits]
        .iter()
        .map(|&x| x as usize)
        .collect();

    drop(offsets_view);
    read_offsets_buf.unmap();

    if sort_oldest {
        results.par_sort_unstable();
    }

    Ok(results)
}

/// Resolves byte offsets into deduplicated (line_number, line_start, line_end) tuples
fn resolve_lines(data: &[u8], offsets: &[usize]) -> Vec<(usize, usize, usize)> {
    if offsets.is_empty() {
        return Vec::new();
    }

    // Build newline index in parallel
    let newline_positions: Vec<usize> = data
        .par_iter()
        .enumerate()
        .filter_map(|(i, &b)| if b == b'\n' { Some(i) } else { None })
        .collect();

    let mut lines = Vec::with_capacity(offsets.len());
    let mut last_line_start = usize::MAX;

    for &off in offsets {
        // Binary search the newline immediately before `off`
        let line_idx = match newline_positions.binary_search(&off) {
            Ok(idx) => idx,
            Err(idx) => idx,
        };
        let line_num = line_idx + 1;
        let line_start = if line_idx == 0 {
            0
        } else {
            newline_positions[line_idx - 1] + 1
        };

        // Deduplicate multiple matches occurring on the same line
        if line_start == last_line_start {
            continue;
        }
        last_line_start = line_start;

        let mut line_end = if line_idx < newline_positions.len() {
            newline_positions[line_idx]
        } else {
            data.len()
        };
        if line_end > line_start && data[line_end - 1] == b'\r' {
            line_end -= 1;
        }

        lines.push((line_num, line_start, line_end));
    }

    lines
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        print_usage();
        std::process::exit(1);
    }

    let pattern = args[1].as_bytes();
    let filepath = &args[2];

    let mut config = AppConfig::default();
    load_config(&mut config);

    let mut idx = 3;
    while idx < args.len() {
        match args[idx].as_str() {
            "-gpu" | "--gpu" => config.engine = ComputeMode::Gpu,
            "-cpu" | "--cpu" => config.engine = ComputeMode::Cpu,
            "-auto" | "--auto" => config.engine = ComputeMode::Auto,
            "-oldest" | "--oldest" => config.oldest = true,
            "-i" | "--ignore-case" => config.ignore_case = true,
            "-c" | "--count" => config.stats_only = true,
            "-n" => {
                idx += 1;
                if idx >= args.len() {
                    eprintln!("Missing value for -n");
                    std::process::exit(1);
                }
                config.max_display = args[idx].parse().unwrap_or(50);
            }
            other => {
                eprintln!("Unknown flag: {other}");
                print_usage();
                std::process::exit(1);
            }
        }
        idx += 1;
    }

    let path = Path::new(filepath);
    let metadata = fs::metadata(path).unwrap_or_else(|e| {
        eprintln!("Failed to access file '{filepath}': {e}");
        std::process::exit(1);
    });
    let file_size_mb = metadata.len() / (1024 * 1024);

    let chosen_mode = match config.engine {
        ComputeMode::Auto => {
            if file_size_mb >= config.gpu_threshold_mb {
                ComputeMode::Gpu
            } else {
                ComputeMode::Cpu
            }
        }
        explicit => explicit,
    };

    let t_start = Instant::now();
    let file_bytes = fs::read(path).unwrap_or_else(|e| {
        eprintln!("Failed to read file '{filepath}': {e}");
        std::process::exit(1);
    });

    let matches = match chosen_mode {
        ComputeMode::Gpu => {
            match search_gpu(&file_bytes, pattern, config.gpu_pref, config.ignore_case, config.oldest) {
                Ok(hits) => hits,
                Err(err) => {
                    eprintln!("[CPU Fallback] {err}");
                    search_cpu(&file_bytes, pattern, config.ignore_case, config.oldest)
                }
            }
        }
        ComputeMode::Cpu | ComputeMode::Auto => {
            eprintln!("[Multi-Core CPU] Scanning with {} threads...", rayon::current_num_threads());
            search_cpu(&file_bytes, pattern, config.ignore_case, config.oldest)
        }
    };

    if config.stats_only {
        let elapsed = t_start.elapsed().as_secs_f64();
        println!("Matches: {} (completed in {:.4}s)", matches.len(), elapsed);
        return;
    }

    let matched_lines = resolve_lines(&file_bytes, &matches);
    let elapsed = t_start.elapsed().as_secs_f64();

    let limit = if config.max_display == 0 {
        matched_lines.len()
    } else {
        config.max_display.min(matched_lines.len())
    };

    for &(line_num, start, end) in &matched_lines[..limit] {
        let line_str = String::from_utf8_lossy(&file_bytes[start..end]);
        println!("{line_num}:{line_str}");
    }

    eprintln!(
        "--- Found {} matches across {} lines (shown: {}) in {:.4}s ---",
        matches.len(),
        matched_lines.len(),
        limit,
        elapsed
    );
}
