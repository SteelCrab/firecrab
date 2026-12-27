use serde::Serialize;
use std::ops::{Add, Mul, Sub};

pub type Point = [f64; 2];

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Curve {
    Io,
    Out,
    Linear,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Num {
    Keys(Vec<(f64, f64, Curve)>),
    Sum(Box<[Num; 2]>),
    Product(Box<[Num; 2]>),
    Hop(f64, f64, f64),
    Along(Vec<Point>, Box<Num>, usize),
    #[serde(untagged)]
    Constant(f64),
}

pub fn progress(start: f64, end: f64, curve: Curve) -> Num {
    Num::Keys(vec![(start, 0., curve), (end, 1., curve)])
}
pub fn p(a: f64, b: f64) -> Num {
    progress(a, b, Curve::Io)
}
pub fn out(a: f64, b: f64) -> Num {
    progress(a, b, Curve::Out)
}
pub fn linear(a: f64, b: f64) -> Num {
    progress(a, b, Curve::Linear)
}
pub fn after(a: f64) -> Num {
    linear(a, a)
}
pub fn during(a: f64, b: f64) -> Num {
    after(a) - after(b)
}
pub fn fade(a: f64, b: f64, f: f64) -> Num {
    out(a, a + f) * out(b, b + f * 0.7).inv()
}
pub fn vis(a: f64, b: f64) -> Num {
    fade(a, b, 0.25)
}
pub fn hop(a: f64, b: f64) -> Num {
    Num::Hop(a, b, 3.)
}
pub fn along(path: &[Point], part: Num) -> (Num, Num) {
    (
        Num::Along(path.to_vec(), Box::new(part.clone()), 0),
        Num::Along(path.to_vec(), Box::new(part), 1),
    )
}

impl Num {
    pub fn inv(&self) -> Self {
        Num::from(1) - self
    }
    pub fn range(&self, a: f64, b: f64) -> Self {
        self.clone() * (b - a) + a
    }
    pub fn at(&self, t: f64) -> f64 {
        match self {
            Self::Constant(v) => *v,
            Self::Sum(pair) => pair[0].at(t) + pair[1].at(t),
            Self::Product(pair) => pair[0].at(t) * pair[1].at(t),
            Self::Hop(a, b, h) if (*a..=*b).contains(&t) => {
                -h * ((t - a) * std::f64::consts::PI * 1.8).sin().abs()
            }
            Self::Hop(..) => 0.,
            Self::Along(path, n, axis) => point(path, n.at(t))[*axis],
            Self::Keys(keys) => {
                let i = keys.partition_point(|(start, _, _)| *start <= t);
                if i == 0 {
                    return keys.first().map_or(0., |k| k.1);
                }
                let (a, from, curve) = keys[i - 1];
                let Some(&(b, to, _)) = keys.get(i) else {
                    return from;
                };
                let v = (t - a) / (b - a);
                let k = match curve {
                    Curve::Linear => v,
                    Curve::Io if v < 0.5 => 8. * v.powi(4),
                    Curve::Io => 1. - (-2. * v + 2.).powi(4) * 0.5,
                    Curve::Out => 1. - (1. - v).powi(4),
                };
                from + (to - from) * k
            }
        }
    }
}
fn point(path: &[Point], p: f64) -> Point {
    let length = |s: &[Point]| (s[1][0] - s[0][0]).abs() + (s[1][1] - s[0][1]).abs();
    let mut d = path.windows(2).map(length).sum::<f64>() * p.clamp(0., 1.);
    for pair in path.windows(2) {
        let size = length(pair);
        if size > 0. && d <= size {
            return std::array::from_fn(|i| pair[0][i] + (pair[1][i] - pair[0][i]) * d / size);
        }
        d -= size;
    }
    path.last().copied().unwrap_or_default()
}

impl From<i32> for Num {
    fn from(v: i32) -> Self {
        Self::Constant(v.into())
    }
}
impl From<f64> for Num {
    fn from(v: f64) -> Self {
        Self::Constant(v)
    }
}
impl From<&Num> for Num {
    fn from(v: &Num) -> Self {
        v.clone()
    }
}
impl<T: Into<Num>> Add<T> for Num {
    type Output = Self;
    fn add(self, rhs: T) -> Self {
        Self::Sum(Box::new([self, rhs.into()]))
    }
}
impl<T: Into<Num>> Sub<T> for Num {
    type Output = Self;
    fn sub(self, rhs: T) -> Self {
        self + rhs.into() * -1
    }
}
impl<T: Into<Num>> Mul<T> for Num {
    type Output = Self;
    fn mul(self, rhs: T) -> Self {
        Self::Product(Box::new([self, rhs.into()]))
    }
}
