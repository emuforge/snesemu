//! Each command against what its equation gives in `f64`, worked out separately.

mod common;
use common::{Console, EDGES, Random};

const ROUNDS: usize = 50_000;

/// Rounding to the nearest is at most 1/2 off. The rest is for the tables and the steps.
const NEAREST: f64 = 0.501;

fn limited(value: f64) -> f64 {
    value.clamp(-32768.0, 32767.0)
}

fn near(got: i16, exact: f64, bound: f64, what: &dyn std::fmt::Debug) {
    let error = (f64::from(got) - limited(exact)).abs();
    assert!(error <= bound, "{what:?}: got {got}, and {exact} is exact");
}

fn radians(angle: i16) -> f64 {
    f64::from(angle) * std::f64::consts::PI / 32768.0
}

/// Calls `test` with random inputs, and with all combinations of the edges (up to 4 inputs), or
/// with each input on an edge while the others are random.
fn inputs<const N: usize>(mut test: impl FnMut([i16; N])) {
    let mut random = Random(N as u64);
    for _ in 0..ROUNDS {
        test(random.words());
    }
    if N <= 4 {
        for mut n in 0..EDGES.len().pow(N as u32) {
            test(std::array::from_fn(|_| {
                let edge = EDGES[n % EDGES.len()];
                n /= EDGES.len();
                edge
            }));
        }
    }
    for at in 0..N {
        for edge in EDGES {
            let mut words = random.words();
            words[at] = edge;
            test(words);
        }
    }
    for edge in EDGES {
        test([edge; N]);
    }
}

#[test]
fn multiply_is_rounded_down_by_less_than_one() {
    let mut c = Console::new();
    inputs(|i: [i16; 2]| {
        let exact = limited((f64::from(i[0]) * f64::from(i[1]) / 32768.0).floor());
        for opcode in [0x00, 0x20] {
            let [got] = c.command(opcode, &i);
            assert_eq!(f64::from(got), exact, "{i:?}");
        }
    });
}

#[test]
fn an_inverse_times_its_input_is_one_within_a_32768th() {
    let mut c = Console::new();
    let mut random = Random(1);
    for m in (i16::MIN..=i16::MAX).filter(|&m| m != 0) {
        let e = random.word() >> 1;
        let [got, exponent] = c.command(0x10, &[m, e]);
        assert!((0x4000..=0x7FFF).contains(&got.unsigned_abs()), "{m}: {got}");
        let product = f64::from(m) / 32768.0 * (f64::from(got) / 32768.0);
        let product = product * f64::from(i32::from(e) + i32::from(exponent)).exp2();
        assert!((product - 1.0).abs() <= 1.0 / 32768.0, "{m}, {e}: {got}, {exponent}");
    }
}

#[test]
fn special_inverses_are_what_the_comments_say() {
    let mut c = Console::new();
    assert_eq!(c.command(0x10, &[0x4000, 0]), [0x4000, 2]);
    assert_eq!(c.command(0x10, &[i16::MIN, 0]), [-0x4000, 1]);
    assert_eq!(c.command(0x10, &[1, 0]), [0x4000, 16]);
    assert_eq!(c.command(0x10, &[0, 0]), [i16::MAX, 16]);
    assert_eq!(c.command(0x10, &[0, i16::MIN]), [i16::MAX, i16::MAX]);
    assert_eq!(c.command(0x10, &[0x5000, i16::MIN]), [0x6666, i16::MAX]);
    assert_eq!(c.command(0x10, &[0x5000, i16::MAX]), [0x6666, -32766]);
}

#[test]
fn sine_and_cosine_are_the_nearest_value_for_every_angle() {
    let mut c = Console::new();
    let mut random = Random(2);
    let mut test = |angle: i16, r: i16| {
        let [sin, cos] = c.command(0x04, &[angle, r]);
        near(sin, radians(angle).sin() * f64::from(r), NEAREST, &(angle, r));
        near(cos, radians(angle).cos() * f64::from(r), NEAREST, &(angle, r));
    };
    for angle in i16::MIN..=i16::MAX {
        test(angle, random.word());
        test(angle, i16::MIN);
    }
    inputs(|[angle, r]| test(angle, r));
}

#[test]
fn a_squared_size_is_exact_until_it_no_longer_fits() {
    let mut c = Console::new();
    inputs(|i: [i16; 3]| {
        let exact = i.iter().map(|&n| f64::from(n) * f64::from(n)).sum::<f64>() * 2.0;
        let [low, high] = c.command(0x08, &i);
        let got = i32::from(high) << 16 | i32::from(low as u16);
        assert_eq!(f64::from(got), exact.min(f64::from(i32::MAX)), "{i:?}");
    });
}

#[test]
fn a_size_comparison_is_rounded_down_by_less_than_one() {
    let mut c = Console::new();
    inputs(|i: [i16; 4]| {
        let [x, y, z, r] = i.map(f64::from);
        let exact = limited(((x * x + y * y + z * z - r * r) / 32768.0).floor());
        for opcode in [0x18, 0x38] {
            let [got] = c.command(opcode, &i);
            assert_eq!(f64::from(got), exact, "{i:?}");
        }
    });
}

#[test]
fn a_size_is_the_nearest_value() {
    let mut c = Console::new();
    inputs(|i: [i16; 3]| {
        let exact = i.iter().map(|&n| f64::from(n) * f64::from(n)).sum::<f64>().sqrt();
        let [got] = c.command(0x28, &i);
        near(got, exact, 0.5, &i);
    });
}

#[test]
fn a_rotation_in_2d_is_the_nearest_value() {
    let mut c = Console::new();
    inputs(|i: [i16; 3]| {
        let (sin, cos) = radians(i[0]).sin_cos();
        let (x, y) = (f64::from(i[1]), f64::from(i[2]));
        let [got_x, got_y] = c.command(0x0C, &i);
        near(got_x, x * cos + y * sin, NEAREST, &i);
        near(got_y, -x * sin + y * cos, NEAREST, &i);
    });
}

/// A row times a matrix.
fn times(v: [f64; 3], m: [[f64; 3]; 3]) -> [f64; 3] {
    std::array::from_fn(|column| (0..3).map(|row| v[row] * m[row][column]).sum())
}

#[test]
fn a_rotation_in_3d_is_the_product_of_the_three_matrices() {
    let mut c = Console::new();
    inputs(|i: [i16; 6]| {
        let (s1, c1) = radians(i[0]).sin_cos();
        let (s2, c2) = radians(i[1]).sin_cos();
        let (s3, c3) = radians(i[2]).sin_cos();
        let v = [i[3], i[4], i[5]].map(f64::from);
        let v = times(v, [[c3, 0.0, s3], [0.0, 1.0, 0.0], [-s3, 0.0, c3]]);
        let v = times(v, [[1.0, 0.0, 0.0], [0.0, c2, -s2], [0.0, s2, c2]]);
        let v = times(v, [[c1, -s1, 0.0], [s1, c1, 0.0], [0.0, 0.0, 1.0]]);
        let got: [i16; 3] = c.command(0x1C, &i);
        for (got, exact) in got.into_iter().zip(v) {
            near(got, exact, NEAREST, &i);
        }
    });
}

#[test]
fn quarter_turns_move_coordinates_without_any_error() {
    let mut c = Console::new();
    assert_eq!(c.command(0x0C, &[0x4000, 100, 7]), [7, -100]);
    assert_eq!(c.command(0x0C, &[i16::MIN, 100, 7]), [-100, -7]);
    assert_eq!(c.command(0x1C, &[0, 0, 0, 1, 2, 3]), [1, 2, 3]);
    assert_eq!(c.command(0x1C, &[0x4000, 0, 0, 1, 2, 3]), [2, -1, 3]);
    assert_eq!(c.command(0x1C, &[0, 0x4000, 0, 1, 2, 3]), [1, 3, -2]);
    assert_eq!(c.command(0x1C, &[0, 0, 0x4000, 1, 2, 3]), [-3, 2, 1]);
}

#[test]
fn results_that_do_not_fit_are_limited() {
    let mut c = Console::new();
    let min = i16::MIN;
    assert_eq!(c.command(0x00, &[min, min]), [i16::MAX]);
    assert_eq!(c.command(0x04, &[min, min]), [0, i16::MAX]);
    assert_eq!(c.command(0x08, &[min, min, min]), [-1, i16::MAX]);
    assert_eq!(c.command(0x18, &[min, min, min, 0]), [i16::MAX]);
    assert_eq!(c.command(0x18, &[0, 0, 0, min]), [min]);
    assert_eq!(c.command(0x28, &[min, min, min]), [i16::MAX]);
    assert_eq!(c.command(0x0C, &[min, min, 0]), [i16::MAX, 0]);
}
