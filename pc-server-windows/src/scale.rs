//! Platformdan bağımsız küçültme (alan ortalaması / kutu süzgeci).
//! Metin gibi ince çizgiler için en yakın komşuya göre çok daha okunaklı sonuç verir.

/// Kaynak aralığı: hedef sütun/satır `i` için `[başlangıç, bitiş)` ve 16.16 ters sayaç.
fn spans(src: usize, dst: usize) -> Vec<(usize, usize, u32)> {
    (0..dst)
        .map(|i| {
            let a = i * src / dst;
            let b = (((i + 1) * src).div_ceil(dst)).clamp(a + 1, src);
            let n = (b - a) as u32;
            (a, b, 65536u32.div_ceil(n))
        })
        .collect()
}

/// `src`: BGRA (satır = `sw * 4` bayt). Sonuç `dst`: BGR (`dw * dh * 3` bayt).
/// `tmp` ve `dst` tekrar kullanılabilsin diye dışarıdan verilir.
pub fn downscale_bgra_to_bgr(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    tmp: &mut Vec<u8>,
    dst: &mut Vec<u8>,
) {
    assert!(src.len() >= sw * sh * 4 && dw >= 1 && dh >= 1 && dw <= sw && dh <= sh);
    let xs = spans(sw, dw);
    let ys = spans(sh, dh);

    // 1) Yatay: sh satır x dw sütun x 3 kanal.
    tmp.clear();
    tmp.resize(sh * dw * 3, 0);
    for y in 0..sh {
        let row = &src[y * sw * 4..(y + 1) * sw * 4];
        let out = &mut tmp[y * dw * 3..(y + 1) * dw * 3];
        for (i, &(a, b, inv)) in xs.iter().enumerate() {
            let (mut sb, mut sg, mut sr) = (0u32, 0u32, 0u32);
            for px in row[a * 4..b * 4].chunks_exact(4) {
                sb += px[0] as u32;
                sg += px[1] as u32;
                sr += px[2] as u32;
            }
            out[i * 3] = ((sb * inv) >> 16) as u8;
            out[i * 3 + 1] = ((sg * inv) >> 16) as u8;
            out[i * 3 + 2] = ((sr * inv) >> 16) as u8;
        }
    }

    // 2) Dikey: satır aralıklarını topla.
    dst.clear();
    dst.resize(dw * dh * 3, 0);
    let mut acc = vec![0u32; dw * 3];
    for (j, &(a, b, inv)) in ys.iter().enumerate() {
        acc.iter_mut().for_each(|v| *v = 0);
        for y in a..b {
            let row = &tmp[y * dw * 3..(y + 1) * dw * 3];
            for (s, &v) in acc.iter_mut().zip(row) {
                *s += v as u32;
            }
        }
        let out = &mut dst[j * dw * 3..(j + 1) * dw * 3];
        for (o, &s) in out.iter_mut().zip(&acc) {
            *o = ((s * inv) >> 16) as u8;
        }
    }
}

/// `w x h` kaynağı `bw x bh` kutusuna oranı koruyarak sığdırır; büyütme yapmaz.
pub fn fit(w: u32, h: u32, bw: u32, bh: u32) -> (u32, u32) {
    let s = (bw as f64 / w as f64).min(bh as f64 / h as f64).min(1.0);
    let dw = ((w as f64 * s).round() as u32).clamp(2, w.max(2));
    let dh = ((h as f64 * s).round() as u32).clamp(2, h.max(2));
    (dw & !1, dh & !1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duz_renk_korunur() {
        let (sw, sh, dw, dh) = (1920, 1080, 1024, 576);
        let src: Vec<u8> = (0..sw * sh).flat_map(|_| [10u8, 120, 250, 0]).collect();
        let (mut t, mut d) = (Vec::new(), Vec::new());
        downscale_bgra_to_bgr(&src, sw, sh, dw, dh, &mut t, &mut d);
        assert_eq!(d.len(), dw * dh * 3);
        for px in d.chunks_exact(3) {
            assert_eq!(px, [10, 120, 250]);
        }
    }

    #[test]
    fn dortlu_ortalama() {
        // 2x2 -> 1x1: (0 + 100 + 200 + 100) / 4 = 100
        let src = [
            0, 0, 0, 0, 100, 100, 100, 0, //
            200, 200, 200, 0, 100, 100, 100, 0,
        ];
        let (mut t, mut d) = (Vec::new(), Vec::new());
        downscale_bgra_to_bgr(&src, 2, 2, 1, 1, &mut t, &mut d);
        assert_eq!(d, vec![100, 100, 100]);
    }

    #[test]
    fn sigdirma() {
        assert_eq!(fit(1920, 1080, 1024, 480), (852, 480));
        assert_eq!(fit(800, 600, 1024, 768), (800, 600)); // büyütme yok
        assert_eq!(fit(1024, 600, 1024, 600), (1024, 600));
    }
}
