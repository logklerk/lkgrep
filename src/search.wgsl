@group(0) @binding(0) var<storage, read> data: array<u32>;
@group(0) @binding(1) var<storage, read> pattern: array<u32>;
@group(0) @binding(2) var<storage, read_write> global_count: atomic<u32>;
@group(0) @binding(3) var<storage, read_write> match_offsets: array<u32>;

struct Params {
    data_bytes: u32,
    pat_bytes: u32,
    record_offsets: u32,
    max_offsets: u32,
    ignore_case: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};
@group(0) @binding(4) var<uniform> params: Params;

var<workgroup> wg_count: atomic<u32>;

fn get_data_byte(idx: u32) -> u32 {
    let word = data[idx >> 2u];
    let shift = (idx & 3u) * 8u;
    let b = (word >> shift) & 0xFFu;
    if (params.ignore_case == 1u && b >= 65u && b <= 90u) {
        return b + 32u;
    }
    return b;
}

fn get_pat_byte(idx: u32) -> u32 {
    let word = pattern[idx >> 2u];
    let shift = (idx & 3u) * 8u;
    return (word >> shift) & 0xFFu;
}

@compute @workgroup_size(256)
fn main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) lid: u32
) {
    if (lid == 0u) {
        atomicStore(&wg_count, 0u);
    }
    workgroupBarrier();

    let linear_tid = gid.y * (65535u * 256u) + gid.x;
    let base_idx = linear_tid * 4u;
    let limit = params.data_bytes - params.pat_bytes;

    for (var offset = 0u; offset < 4u; offset++) {
        let pos = base_idx + offset;
        if (pos > limit) { break; }

        if (get_data_byte(pos) == get_pat_byte(0u)) {
            var matched = true;
            for (var j = 1u; j < params.pat_bytes; j++) {
                if (get_data_byte(pos + j) != get_pat_byte(j)) {
                    matched = false;
                    break;
                }
            }
            if (matched) {
                atomicAdd(&wg_count, 1u);
                if (params.record_offsets == 1u) {
                    let slot = atomicAdd(&global_count, 1u);
                    if (slot < params.max_offsets) {
                        match_offsets[slot] = pos;
                    }
                }
            }
        }
    }

    workgroupBarrier();

    if (params.record_offsets == 0u && lid == 0u) {
        let local_total = atomicLoad(&wg_count);
        if (local_total > 0u) {
            atomicAdd(&global_count, local_total);
        }
    }
}
