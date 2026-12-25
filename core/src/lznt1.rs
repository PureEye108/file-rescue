//! LZNT1 decompression (NTFS compressed files).
pub fn decompress(src: &[u8], max_out: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(max_out);
    let mut i = 0usize;
    while i + 2 <= src.len() && out.len() < max_out {
        let h = u16::from_le_bytes([src[i], src[i + 1]]);
        if h == 0 { break; }
        let clen = (h & 0x0FFF) as usize + 1;
        let compressed = h & 0x8000 != 0;
        i += 2;
        let end = (i + clen).min(src.len());
        let chunk_start = out.len();
        if !compressed {
            out.extend_from_slice(&src[i..end]);
        } else {
            let mut p = i;
            'chunk: while p < end {
                let flags = src[p]; p += 1;
                for bit in 0..8 {
                    if p >= end { break 'chunk; }
                    if flags & (1 << bit) == 0 {
                        out.push(src[p]); p += 1;
                    } else {
                        if p + 2 > end { break 'chunk; }
                        let tok = u16::from_le_bytes([src[p], src[p + 1]]) as usize; p += 2;
                        let pos = out.len() - chunk_start;
                        if pos == 0 { break 'chunk; }
                        let mut l_mask = 0xFFFusize; let mut o_shift = 12u32;
                        let mut k = pos - 1;
                        while k >= 0x10 { l_mask >>= 1; o_shift -= 1; k >>= 1; }
                        let len = (tok & l_mask) + 3;
                        let off = (tok >> o_shift) + 1;
                        if off > pos { break 'chunk; }
                        for _ in 0..len {
                            let b = out[out.len() - off];
                            out.push(b);
                            if out.len() - chunk_start >= 4096 { break; }
                        }
                    }
                    if out.len() - chunk_start >= 4096 { break 'chunk; }
                }
            }
        }
        i = end;
        // every chunk stands for 4096 bytes, except possibly the last one
        if i + 2 <= src.len() && out.len() - chunk_start < 4096 {
            out.resize(chunk_start + 4096, 0);
        }
    }
    out.truncate(max_out);
    out
}
