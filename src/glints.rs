//! Compact point sprites for the quota ring. All positions are in ring diameters.
use super::dragon;
use std::sync::OnceLock;
struct Spark {
    x: f32,
    y: f32,
    size: f32,
    opacity: f32,
    star: bool,
}
type Frame = Vec<Spark>;
const FRAMES: [usize; 4] = [18, 30, 38, 42];
fn make(kind: usize, idx: usize) -> Frame {
    let t = idx as f32 / FRAMES[kind] as f32;
    let mut f = Vec::new();
    let mut spark = |angle: f32, r: f32, size: f32, opacity: f32, star: bool| {
        let (s, c) = (angle * std::f32::consts::TAU).sin_cos();
        f.push(Spark {
            x: r * s,
            y: -r * c,
            size,
            opacity,
            star,
        });
    };
    let ease = |u: f32| (u.clamp(0., 1.) * std::f32::consts::PI).sin().max(0.);
    match kind {
        0 => {
            for side in [0.25, 0.75] {
                for j in 0..3 {
                    let u = t - j as f32 * 0.085;
                    let a = ease(u * 1.22);
                    spark(
                        side + (u - 0.5) * 0.12,
                        0.46 + 0.14 * u,
                        0.033 + a * 0.075,
                        a,
                        j == 0,
                    );
                }
            }
        }
        1 => {
            for j in 0..14 {
                let u = t - j as f32 * 0.012;
                let a = (1. - j as f32 / 14.) * ease(u * 1.05).min(0.48) * 2.;
                spark(
                    u,
                    0.42,
                    if j == 0 {
                        0.092
                    } else {
                        0.052 - j as f32 * 0.002
                    },
                    a,
                    j == 0,
                );
            }
        }
        2 => {
            for j in 0..10 {
                let u = (t - 0.08 * (j % 3) as f32) * 1.22;
                let a = ease(u);
                spark(
                    0.12 + 0.08 * j as f32 + u * 0.025,
                    0.41 + u * (0.11 + 0.07 * (j % 2) as f32),
                    0.032 + 0.064 * a,
                    a,
                    true,
                );
            }
        }
        _ => {
            for (delay, side) in [(0., 0.70), (0.18, 0.29), (0.39, 0.77)] {
                let u = (t - delay) * 1.8;
                let a = ease(u);
                spark(
                    side + if side > 0.5 { 0.056 * u } else { -0.056 * u },
                    0.55 + 0.06 * u,
                    0.105 * a,
                    0.93 * a,
                    true,
                );
            }
        }
    }
    f
}
static ATLAS: OnceLock<[Vec<Frame>; 4]> = OnceLock::new();
pub fn draw(out: &mut [u32], w: i32, h: i32, d: f32, kind: u8, t: f32, color: u32) {
    if t >= 1. {
        return;
    }
    let frames = &ATLAS
        .get_or_init(|| std::array::from_fn(|k| (0..FRAMES[k]).map(|i| make(k, i)).collect()))
        [kind as usize];
    let frame = &frames[(t * frames.len() as f32) as usize];
    for p in frame {
        if p.opacity < 0.01 {
            continue;
        }
        let (cx, cy) = (w as f32 * 0.5 + p.x * d, h as f32 + (p.y - 0.5) * d);
        let r = (p.size * d).max(1.);
        let pad = r * 1.45;
        for y in ((cy - pad) as i32).max(h - d as i32 + 1)..((cy + pad).ceil() as i32).min(h) {
            for x in ((cx - pad) as i32).max(0)..((cx + pad).ceil() as i32).min(w) {
                let u = (x as f32 + 0.5 - cx).abs() / r;
                let v = (y as f32 + 0.5 - cy).abs() / r;
                let l = u * u + v * v;
                let shape = if p.star {
                    (1. - u - v - 5. * u * v) * r + 0.45
                } else {
                    (0.56 - l) * r
                };
                let core = shape.clamp(0., 1.);
                let alpha = ((core + 0.52 * (1. - l / 1.8).max(0.).powi(2)).min(1.)
                    * p.opacity
                    * 255.) as u32;
                if alpha == 0 {
                    continue;
                }
                let ch = |s: u32| {
                    let b = ((color >> s) & 255) as f32;
                    ((((b + (255. - b) * core * 0.88) as u32 * alpha + 127) / 255).min(alpha)) << s
                };
                let i = (y * w + x) as usize;
                out[i] = dragon::over(out[i], alpha << 24 | ch(16) | ch(8) | ch(0));
            }
        }
    }
}
#[test]
fn sequenced_light() {
    for k in 0..4 {
        let mut hashes = std::collections::HashSet::new();
        for n in 0..FRAMES[k] {
            let mut out = vec![0; 88 * 110];
            draw(
                &mut out,
                88,
                110,
                54.,
                k as u8,
                n as f32 / FRAMES[k] as f32,
                0x8c7dff,
            );
            assert!(out[..88 * 56].iter().all(|p| *p == 0));
            assert_eq!(out[83 * 88 + 44], 0);
            hashes.insert(out);
        }
        assert!(hashes.len() > FRAMES[k] / 2);
    }
}
