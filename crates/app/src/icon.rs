//! The app icon, drawn at runtime: a white arrow on a blue disc.

pub fn rgba(size: u32) -> Vec<u8> {
    const SS: u32 = 4; // samples per axis, for smooth edges
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut disc, mut arrow) = (0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32;
                    if (x - 0.5).powi(2) + (y - 0.5).powi(2) <= 0.25 {
                        disc += 1;
                        let shaft = (x - 0.5).abs() <= 0.075 && (0.2..0.56).contains(&y);
                        let head = (0.48..0.8).contains(&y) && (x - 0.5).abs() <= (0.8 - y) * 0.85;
                        if shaft || head {
                            arrow += 1;
                        }
                    }
                }
            }
            let n = (SS * SS) as f32;
            let a = arrow as f32 / disc.max(1) as f32;
            let mix = |blue: f32| (blue + (255.0 - blue) * a) as u8;
            out.extend([mix(0.0), mix(120.0), mix(212.0), (disc as f32 / n * 255.0) as u8]);
        }
    }
    out
}
