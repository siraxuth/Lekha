//! Graphs of equations: reading them, finding their curves, and drawing them with axes.

use crate::model::{Brush, Item, Kind, Pt, Rgba, Stroke, Text};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub src: String,
    pub color: Rgba,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub x: [f64; 2],
    pub y: [f64; 2],
    pub curves: Vec<Curve>,
    /// Axes and numbers.
    pub color: Rgba,
    pub font: String,
    #[serde(default)]
    pub grid: bool,
    #[serde(default)]
    pub numbers: bool,
    /// Mark where curves cross the axes and turn.
    #[serde(default)]
    pub points: bool,
    /// Write the equations beside their curves.
    #[serde(default)]
    pub names: bool,
}

pub const COLORS: [Rgba; 6] = [[206, 52, 58, 255], [31, 99, 196, 255], [22, 140, 96, 255], [204, 110, 10, 255], [130, 70, 190, 255], [190, 60, 130, 255]];

impl Default for Graph {
    fn default() -> Self {
        Self { pos: [0.0; 2], size: [300.0; 2], x: [-5.0, 5.0], y: [-5.0, 5.0], curves: vec![], color: [60, 66, 74, 255], font: String::new(), grid: true, numbers: true, points: true, names: true }
    }
}

// ---------------------------------------------------------------- expressions

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fun {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sqrt,
    Abs,
    Ln,
    Log,
    Exp,
    Floor,
}

#[derive(Clone, Debug, PartialEq)]
enum Ex {
    Num(f64),
    X,
    Y,
    Neg(Box<Ex>),
    Bin(char, Box<Ex>, Box<Ex>),
    Fun(Fun, Box<Ex>),
}

impl Ex {
    fn at(&self, x: f64, y: f64) -> f64 {
        match self {
            Ex::Num(n) => *n,
            Ex::X => x,
            Ex::Y => y,
            Ex::Neg(a) => -a.at(x, y),
            Ex::Bin(o, a, b) => {
                let (u, v) = (a.at(x, y), b.at(x, y));
                match o {
                    '+' => u + v,
                    '-' => u - v,
                    '*' => u * v,
                    '/' => u / v,
                    _ => power(u, v),
                }
            }
            Ex::Fun(f, a) => {
                let v = a.at(x, y);
                match f {
                    Fun::Sin => v.sin(),
                    Fun::Cos => v.cos(),
                    Fun::Tan => v.tan(),
                    Fun::Asin => v.asin(),
                    Fun::Acos => v.acos(),
                    Fun::Atan => v.atan(),
                    Fun::Sqrt => v.sqrt(),
                    Fun::Abs => v.abs(),
                    Fun::Ln => v.ln(),
                    Fun::Log => v.log10(),
                    Fun::Exp => v.exp(),
                    Fun::Floor => v.floor(),
                }
            }
        }
    }
    fn has(&self, w: &Ex) -> bool {
        self == w
            || match self {
                Ex::Neg(a) | Ex::Fun(_, a) => a.has(w),
                Ex::Bin(_, a, b) => a.has(w) || b.has(w),
                _ => false,
            }
    }
}

/// Odd roots of negative numbers are real: x^(1/3).
fn power(u: f64, v: f64) -> f64 {
    let r = u.powf(v);
    if r.is_nan() && u < 0.0 {
        let n = 1.0 / v;
        if (n - n.round()).abs() < 1e-9 && n.round() as i64 % 2 != 0 {
            return -(-u).powf(v);
        }
    }
    r
}

/// Turn what the formula reader writes, or someone types, into plain signs.
pub fn plain(s: &str) -> String {
    let mut s = s.replace("\\left", "").replace("\\right", "").replace("\\limits", "");
    for (a, b) in [
        ("\\cdot", "*"), ("\\times", "*"), ("\\div", "/"), ("\\pi", "π"), ("\\ln", "ln"), ("\\log", "log"), ("\\exp", "exp"), ("\\arcsin", "asin"), ("\\arccos", "acos"), ("\\arctan", "atan"),
        ("\\sin", "sin"), ("\\cos", "cos"), ("\\tan", "tan"), ("\\dfrac", "\\frac"), ("\\tfrac", "\\frac"), ("\\lvert", "|"), ("\\rvert", "|"), ("\\{", "("), ("\\}", ")"),
        ("\\,", " "), ("\\;", " "), ("\\!", ""), ("\\ ", " "), ("−", "-"), ("–", "-"), ("—", "-"), ("×", "*"), ("·", "*"), ("÷", "/"), ("√", "sqrt"), ("²", "^2"), ("³", "^3"), ("⁴", "^4"),
        ("**", "^"), ("arcsin", "asin"), ("arccos", "acos"), ("arctan", "atan"), ("f(x)", "y"), ("g(x)", "y"), ("h(x)", "y"),
    ] {
        s = s.replace(a, b);
    }
    // Fractions and roots, from the outside in.
    let close = |v: &[char], from: usize| -> Option<usize> {
        let mut depth = 0;
        for (i, c) in v.iter().enumerate().skip(from) {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ if depth == 0 => return Some(i), // a single sign needs no braces
                _ => {}
            }
        }
        None
    };
    for _ in 0..64 {
        let v: Vec<char> = s.chars().collect();
        let at = |w: &str| {
            let w: Vec<char> = w.chars().collect();
            v.windows(w.len()).position(|x| x == w.as_slice())
        };
        let part = |a: usize, b: usize| v[a..=b].iter().collect::<String>();
        if let Some(i) = at("\\frac") {
            let Some((a, b)) = close(&v, i + 5).and_then(|a| Some((a, close(&v, a + 1)?))) else { break };
            s = format!("{}(({})/({})){}", v[..i].iter().collect::<String>(), part(i + 5, a), part(a + 1, b), v[b + 1..].iter().collect::<String>());
        } else if let Some(i) = at("\\sqrt[") {
            let Some(e) = v[i..].iter().position(|c| *c == ']').map(|e| e + i) else { break };
            let Some(b) = close(&v, e + 1) else { break };
            s = format!("{}(({})^(1/({}))){}", v[..i].iter().collect::<String>(), part(e + 1, b), v[i + 6..e].iter().collect::<String>(), v[b + 1..].iter().collect::<String>());
        } else if at("\\sqrt").is_some() {
            s = s.replacen("\\sqrt", "sqrt", 1);
        } else {
            break;
        }
    }
    s.replace('{', "(").replace('}', ")").replace('[', "(").replace(']', ")")
}

struct Parser {
    v: Vec<char>,
    i: usize,
    /// Inside |…| a bar ends the group.
    bars: u32,
}

type Parsed<T> = Result<T, Bad>;

/// What is wrong with an equation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bad {
    Empty,
    /// It stops too early.
    Short,
    Sign(char),
}

impl Parser {
    fn new(s: &str) -> Self {
        Self { v: s.chars().filter(|c| !c.is_whitespace()).collect(), i: 0, bars: 0 }
    }
    fn peek(&self) -> Option<char> {
        self.v.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        let y = self.peek() == Some(c);
        self.i += y as usize;
        y
    }
    fn all(mut self) -> Parsed<Ex> {
        if self.v.is_empty() {
            return Err(Bad::Empty);
        }
        let e = self.sum()?;
        match self.peek() {
            Some(c) => Err(Bad::Sign(c)),
            None => Ok(e),
        }
    }
    fn sum(&mut self) -> Parsed<Ex> {
        let mut a = self.product()?;
        while let Some(c @ ('+' | '-')) = self.peek() {
            self.i += 1;
            a = Ex::Bin(c, a.into(), self.product()?.into());
        }
        Ok(a)
    }
    /// Does a factor start here, so that a product is meant?
    fn starts(&self) -> bool {
        self.peek().is_some_and(|c| c.is_ascii_digit() || c.is_alphabetic() || c == '(' || c == '.' || c == '|' && self.bars == 0)
    }
    fn product(&mut self) -> Parsed<Ex> {
        let mut a = self.signed()?;
        loop {
            if let Some(c @ ('*' | '/')) = self.peek() {
                self.i += 1;
                a = Ex::Bin(c, a.into(), self.signed()?.into());
            } else if self.starts() {
                a = Ex::Bin('*', a.into(), self.raised()?.into());
            } else {
                return Ok(a);
            }
        }
    }
    fn signed(&mut self) -> Parsed<Ex> {
        if self.eat('-') {
            return Ok(Ex::Neg(self.signed()?.into()));
        }
        if self.eat('+') {
            return self.signed();
        }
        self.raised()
    }
    fn raised(&mut self) -> Parsed<Ex> {
        let a = self.atom()?;
        if self.eat('^') {
            return Ok(Ex::Bin('^', a.into(), self.signed()?.into()));
        }
        Ok(a)
    }
    fn atom(&mut self) -> Parsed<Ex> {
        let c = self.peek().ok_or(Bad::Short)?;
        if c.is_ascii_digit() || c == '.' {
            let from = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                self.i += 1;
            }
            return self.v[from..self.i].iter().collect::<String>().parse().map(Ex::Num).map_err(|_| Bad::Sign('.'));
        }
        if self.eat('(') {
            let bars = std::mem::take(&mut self.bars);
            let e = self.sum()?;
            self.bars = bars;
            return if self.eat(')') { Ok(e) } else { Err(self.peek().map_or(Bad::Short, Bad::Sign)) };
        }
        if self.eat('|') {
            self.bars += 1;
            let e = self.sum()?;
            self.bars -= 1;
            return if self.eat('|') { Ok(Ex::Fun(Fun::Abs, e.into())) } else { Err(self.peek().map_or(Bad::Short, Bad::Sign)) };
        }
        const NAMES: [(&str, Fun); 13] = [
            ("asin", Fun::Asin), ("acos", Fun::Acos), ("atan", Fun::Atan), ("sin", Fun::Sin), ("cos", Fun::Cos), ("tan", Fun::Tan), ("sqrt", Fun::Sqrt),
            ("abs", Fun::Abs), ("ln", Fun::Ln), ("log", Fun::Log), ("exp", Fun::Exp), ("floor", Fun::Floor), ("int", Fun::Floor),
        ];
        let low: String = self.v[self.i..].iter().take(5).flat_map(|c| c.to_lowercase()).collect();
        if let Some((n, f)) = NAMES.iter().find(|n| low.starts_with(n.0)) {
            self.i += n.len();
            // sin^2 x means (sin x)^2.
            let up = if self.eat('^') { Some(self.atom()?) } else { None };
            // Without brackets, everything multiplied on belongs to it: sin 2x.
            let arg = if self.peek() == Some('(') {
                self.atom()?
            } else {
                let mut a = self.signed()?;
                while self.starts() && !NAMES.iter().any(|n| self.v[self.i..].iter().collect::<String>().to_lowercase().starts_with(n.0)) {
                    a = Ex::Bin('*', a.into(), self.raised()?.into());
                }
                a
            };
            let e = Ex::Fun(*f, arg.into());
            return Ok(match up {
                Some(p) => Ex::Bin('^', e.into(), p.into()),
                None => e,
            });
        }
        self.i += 1;
        match c {
            'x' | 'X' => Ok(Ex::X),
            'y' | 'Y' => Ok(Ex::Y),
            'e' => Ok(Ex::Num(std::f64::consts::E)),
            'π' => Ok(Ex::Num(std::f64::consts::PI)),
            'p' | 'P' if matches!(self.peek(), Some('i' | 'I')) => {
                self.i += 1;
                Ok(Ex::Num(std::f64::consts::PI))
            }
            c => Err(Bad::Sign(c)),
        }
    }
}

/// An equation ready to plot.
#[derive(Clone, Debug, PartialEq)]
pub enum Eq {
    /// y = f(x)
    Of(Box<Ex2>),
    /// f(x, y) = 0
    Zero(Box<Ex2>),
}
/// Keeps the expression type private to this file.
#[derive(Clone, Debug, PartialEq)]
pub struct Ex2(Ex);

pub fn parse(s: &str) -> Parsed<Eq> {
    let s = plain(s);
    let of = |e: Ex| Ok(Eq::Of(Box::new(Ex2(e))));
    let mut p = s.splitn(2, '=');
    let (a, b) = (p.next().unwrap_or(""), p.next());
    let a = Parser::new(a).all()?;
    let Some(b) = b else {
        return if a.has(&Ex::Y) { Ok(Eq::Zero(Box::new(Ex2(a)))) } else { of(a) };
    };
    let b = Parser::new(b).all()?;
    match (&a, &b) {
        (Ex::Y, r) if !r.has(&Ex::Y) => of(b),
        (l, Ex::Y) if !l.has(&Ex::Y) => of(a),
        _ => Ok(Eq::Zero(Box::new(Ex2(Ex::Bin('-', a.into(), b.into()))))),
    }
}

impl Eq {
    pub fn at(&self, x: f64) -> Option<f64> {
        match self {
            Eq::Of(e) => Some(e.0.at(x, 0.0)).filter(|v| v.is_finite()),
            Eq::Zero(_) => None,
        }
    }
}

// ---------------------------------------------------------------- points worth knowing

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Crosses the x axis.
    Root,
    /// Crosses the y axis.
    Start,
    Low,
    High,
    /// Two curves meet.
    Meet,
}

fn round(v: f64) -> f64 {
    let r = (v * 1e6).round() / 1e6;
    if r == 0.0 { 0.0 } else { r }
}

/// Zeroes of a function on an interval.
fn zeroes(f: &dyn Fn(f64) -> Option<f64>, x: [f64; 2]) -> Vec<f64> {
    const N: usize = 800;
    // Off the round numbers, so a root is met between two samples rather than on one.
    let at = |i: usize| x[0] + (x[1] - x[0]) * (i as f64 - 0.37) / (N as f64 - 0.74);
    let mut out: Vec<f64> = vec![];
    for i in 0..N {
        let (mut a, mut b) = (at(i), at(i + 1));
        let (Some(fa), Some(fb)) = (f(a), f(b)) else { continue };
        if fa.signum() == fb.signum() {
            continue;
        }
        let jump = (fa - fb).abs();
        for _ in 0..60 {
            let m = (a + b) / 2.0;
            match f(m) {
                Some(v) if v.signum() == fa.signum() => a = m,
                Some(_) => b = m,
                None => break,
            }
        }
        let r = round((a + b) / 2.0);
        // A jump from minus to plus is a gap, not a crossing.
        if f(a).is_some_and(|v| v.abs() <= jump * 0.01 + 1e-9) && out.last().is_none_or(|l| (l - r).abs() > 1e-6) {
            out.push(r);
        }
    }
    out
}

pub fn marks(e: &Eq, x: [f64; 2]) -> Vec<(Mark, f64, f64)> {
    let f = |x: f64| e.at(x);
    if matches!(e, Eq::Zero(_)) {
        return vec![];
    }
    // A level line has nothing to mark.
    let some: Vec<f64> = (0..20).filter_map(|i| f(x[0] + (x[1] - x[0]) * i as f64 / 19.0)).collect();
    if some.iter().all(|v| (v - some[0]).abs() < 1e-9) {
        return vec![];
    }
    let mut out: Vec<(Mark, f64, f64)> = vec![];
    let h = (x[1] - x[0]) * 1e-5;
    let slope = |x: f64| Some((f(x + h)? - f(x - h)?) / (2.0 * h));
    for t in zeroes(&slope, x) {
        let (Some(v), Some(a), Some(b)) = (f(t), slope(t - 20.0 * h), slope(t + 20.0 * h)) else { continue };
        if a.signum() != b.signum() && a.abs().max(b.abs()) < 1e6 {
            // Clean up what the difference quotient blurs.
            let n = (t * 1000.0).round() / 1000.0;
            let t = if (n - t).abs() < 2e-5 { n } else { t };
            out.push((if a < 0.0 { Mark::Low } else { Mark::High }, round(t), round(f(t).unwrap_or(v))));
        }
    }
    for r in zeroes(&f, x) {
        out.push((Mark::Root, r, 0.0));
    }
    // A curve that touches the axis without crossing it.
    let touch: Vec<_> = out.iter().filter(|m| matches!(m.0, Mark::Low | Mark::High) && m.2.abs() < 1e-6).map(|m| m.1).collect();
    out.retain(|m| m.0 != Mark::Root || !touch.iter().any(|t| (t - m.1).abs() < 1e-3));
    if x[0] <= 0.0 && x[1] >= 0.0
        && let Some(v) = f(0.0)
        && !out.iter().any(|m| m.1.abs() < 1e-6)
    {
        out.push((Mark::Start, 0.0, round(v)));
    }
    if out.len() > 14 {
        out.truncate(14);
    }
    out
}

pub fn meet(a: &Eq, b: &Eq, x: [f64; 2]) -> Vec<(Mark, f64, f64)> {
    let d = |x: f64| Some(a.at(x)? - b.at(x)?);
    zeroes(&d, x).into_iter().filter_map(|x| Some((Mark::Meet, x, round(a.at(x)?)))).take(8).collect()
}

/// `[a, b, c]` when the curve is y = ax² + bx + c.
pub fn quadratic(e: &Eq) -> Option<[f64; 3]> {
    let (p, q, r) = (e.at(-1.0)?, e.at(0.0)?, e.at(1.0)?);
    let (a, b, c) = ((p + r) / 2.0 - q, (r - p) / 2.0, q);
    [-7.3, -2.6, 0.4, 3.1, 9.7].iter().all(|x| e.at(*x).is_some_and(|y| (y - (a * x * x + b * x + c)).abs() < 1e-6 * (1.0 + y.abs()))).then(|| [round(a), round(b), round(c)])
}

pub fn number(v: f64) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.replace('-', "−") }
}

// ---------------------------------------------------------------- drawing

/// 1, 2 or 5 times a power of ten.
fn step(span: f64, most: f64) -> f64 {
    let raw = span / most.max(1.0);
    let p = 10f64.powf(raw.log10().floor());
    let m = raw / p;
    p * if m <= 1.0 { 1.0 } else if m <= 2.0 { 2.0 } else if m <= 5.0 { 5.0 } else { 10.0 }
}

impl Graph {
    fn sane(&self) -> bool {
        self.x[1] - self.x[0] > 1e-9 && self.y[1] - self.y[0] > 1e-9 && self.x.iter().chain(&self.y).all(|v| v.is_finite())
    }
    pub fn place(&self, x: f64, y: f64) -> [f32; 2] {
        [
            self.pos[0] + ((x - self.x[0]) / (self.x[1] - self.x[0])) as f32 * self.size[0],
            self.pos[1] + ((self.y[1] - y) / (self.y[1] - self.y[0])) as f32 * self.size[1],
        ]
    }

    fn line(&self, v: &[[f32; 2]], color: Rgba, width: f32) -> Arc<Item> {
        let pts = v.iter().map(|p| Pt { x: p[0], y: p[1], p: 0.5, t: 0 }).collect();
        // The same id each time: these are made anew for every drawing and never stored.
        Arc::new(Item { id: 0, ink: vec![], kind: Kind::Stroke(Stroke { brush: Brush::Shape, color, width, fill: None, dashed: false, pts, at: 0 }) })
    }

    fn text(&self, s: String, at: [f32; 2], size: f32, color: Rgba, align: u8) -> Arc<Item> {
        let w = 160.0;
        let x = at[0] - [0.0, w / 2.0, w][align.min(2) as usize];
        Arc::new(Item { id: 0, ink: vec![], kind: Kind::Text(Text { pos: [x, at[1]], width: w, text: s, font: self.font.clone(), size, color, bold: false, underline: false, align, fill: None }) })
    }

    /// Everything to draw, as plain strokes and texts.
    pub fn items(&self) -> Vec<Arc<Item>> {
        let mut out = vec![];
        if !self.sane() {
            return out;
        }
        let [w, h] = self.size;
        let unit = (w.min(h) / 300.0).clamp(0.35, 3.0);
        let small = 10.5 * unit;
        let (sx, sy) = (step(self.x[1] - self.x[0], (w / (34.0 * unit)) as f64), step(self.y[1] - self.y[0], (h / (30.0 * unit)) as f64));
        let ticks = |r: [f64; 2], s: f64| ((r[0] / s - 1e-9).ceil() as i64..=(r[1] / s + 1e-9).floor() as i64).map(move |i| i as f64 * s);
        let (l, t, r, b) = (self.pos[0], self.pos[1], self.pos[0] + w, self.pos[1] + h);
        if self.grid {
            let mut c = self.color;
            c[3] = 46;
            for x in ticks(self.x, sx) {
                let p = self.place(x, 0.0)[0];
                out.push(self.line(&[[p, t], [p, b]], c, 0.7 * unit));
            }
            for y in ticks(self.y, sy) {
                let p = self.place(0.0, y)[1];
                out.push(self.line(&[[l, p], [r, p]], c, 0.7 * unit));
            }
        }
        // Axes keep to the edge when zero is out of sight.
        let o = self.place(0.0f64.clamp(self.x[0], self.x[1]), 0.0f64.clamp(self.y[0], self.y[1]));
        let a = 5.0 * unit;
        out.push(self.line(&[[l, o[1]], [r, o[1]]], self.color, 1.3 * unit));
        out.push(self.line(&[[o[0], b], [o[0], t]], self.color, 1.3 * unit));
        out.push(self.line(&[[r - a, o[1] - 0.7 * a], [r, o[1]], [r - a, o[1] + 0.7 * a]], self.color, 1.3 * unit));
        out.push(self.line(&[[o[0] - 0.7 * a, t + a], [o[0], t], [o[0] + 0.7 * a, t + a]], self.color, 1.3 * unit));
        out.push(self.text("x".into(), [r + 9.0 * unit, o[1] - 0.75 * 13.0 * unit], 13.0 * unit, self.color, 1));
        out.push(self.text("y".into(), [o[0], t - 20.0 * unit], 13.0 * unit, self.color, 1));
        if self.numbers {
            for x in ticks(self.x, sx) {
                let p = self.place(x, 0.0)[0];
                if x.abs() < sx / 2.0 || p > r - 12.0 * unit || p < l + 3.0 {
                    continue;
                }
                out.push(self.line(&[[p, o[1] - 2.5 * unit], [p, o[1] + 2.5 * unit]], self.color, unit));
                out.push(self.text(number(x), [p, (o[1] + 2.0 * unit).min(b)], small, self.color, 1));
            }
            for y in ticks(self.y, sy) {
                let p = self.place(0.0, y)[1];
                if y.abs() < sy / 2.0 || p < t + 12.0 * unit || p > b - 3.0 {
                    continue;
                }
                out.push(self.line(&[[o[0] - 2.5 * unit, p], [o[0] + 2.5 * unit, p]], self.color, unit));
                out.push(self.text(number(y), [o[0] - 5.0 * unit, p - 0.8 * small], small, self.color, 2));
            }
        }
        let eqs: Vec<_> = self.curves.iter().map(|c| (parse(&c.src).ok(), c.color)).collect();
        let paths: Vec<Vec<Vec<[f32; 2]>>> = eqs.iter().map(|(e, _)| e.iter().flat_map(|e| self.trace(e)).collect()).collect();
        // The equations go where the curves are least in the way, a corner if possible.
        let named = eqs.iter().filter(|e| e.0.is_some()).count() as f32;
        let wide = self.curves.iter().map(|c| pretty(&c.src).chars().count()).max().unwrap_or(0) as f32 * 5.3 * unit + 26.0 * unit;
        let tall = named * 17.0 * unit + 6.0 * unit;
        let used = |(x, y): (f32, f32)| {
            let near = |a: &[f32; 2], b: &[f32; 2]| (0..=8).any(|k| {
                let f = k as f32 / 8.0;
                let (px, py) = (a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f);
                px > x && px < x + wide && py > y && py < y + tall
            });
            let over = paths.iter().flatten().flat_map(|v| v.windows(2)).filter(|w| near(&w[0], &w[1])).map(|w| (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1])).sum::<f32>();
            // Crossing an axis is not as bad as crossing a curve.
            over + if x < o[0] && x + wide > o[0] - 14.0 * unit { 12.0 } else { 0.0 } + if y < o[1] + 14.0 * unit && y + tall > o[1] - 4.0 * unit { 12.0 } else { 0.0 }
        };
        let (left, right, top, low) = (l + 6.0 * unit, r - wide, t + 4.0 * unit, b - tall);
        let mut corner = (left, top);
        for c in [0.0, 1.0, 0.25, 0.75, 0.5].into_iter().flat_map(|f| [left, right].map(|x| (x, top + (low - top) * f))) {
            if used(c) + 1.0 < used(corner) {
                corner = c;
            }
        }
        let mut named = 0;
        for (((e, color), c), path) in eqs.iter().zip(&self.curves).zip(&paths) {
            if e.is_none() {
                continue;
            }
            for v in path {
                out.push(self.line(v, *color, 2.1 * unit));
            }
            if self.names {
                let (l, y) = (corner.0 - 6.0 * unit, corner.1 + 2.0 * unit + named as f32 * 17.0 * unit);
                out.push(self.line(&[[l + 6.0 * unit, y + 9.0 * unit], [l + 20.0 * unit, y + 9.0 * unit]], *color, 2.4 * unit));
                out.push(self.text(pretty(&c.src), [l + 25.0 * unit, y], 12.0 * unit, *color, 0));
                named += 1;
            }
        }
        if self.points {
            let mut all: Vec<(f64, f64, Rgba)> = vec![];
            for (e, c) in &eqs {
                all.extend(e.iter().flat_map(|e| marks(e, self.x)).map(|m| (m.1, m.2, *c)));
            }
            for (i, a) in eqs.iter().enumerate() {
                for b in &eqs[i + 1..] {
                    if let (Some(a), Some(b)) = (&a.0, &b.0) {
                        all.extend(meet(a, b, self.x).into_iter().map(|m| (m.1, m.2, self.color)));
                    }
                }
            }
            let mut taken: Vec<[f32; 2]> = vec![];
            for (x, y, c) in all {
                if y < self.y[0] || y > self.y[1] {
                    continue;
                }
                let p = self.place(x, y);
                let ring: Vec<[f32; 2]> = (0..=12).map(|k| (k as f32 * std::f32::consts::TAU / 12.0).sin_cos()).map(|(s, k)| [p[0] + 1.6 * unit * k, p[1] + 1.6 * unit * s]).collect();
                out.push(self.line(&ring, c, 2.6 * unit));
                // Names only where there is room for them.
                if !taken.iter().any(|q| (q[0] - p[0]).abs() < 52.0 * unit && (q[1] - p[1]).abs() < 13.0 * unit) {
                    taken.push(p);
                    out.push(self.text(format!("({}, {})", number(x), number(y)), [p[0] + 5.0 * unit, p[1] - 18.0 * unit], small, c, 0));
                }
            }
        }
        out
    }

    /// The parts of a curve inside the frame.
    fn trace(&self, e: &Eq) -> Vec<Vec<[f32; 2]>> {
        match e {
            Eq::Of(_) => self.trace_of(e),
            Eq::Zero(f) => self.trace_zero(&f.0),
        }
    }

    fn trace_of(&self, e: &Eq) -> Vec<Vec<[f32; 2]>> {
        let n = (self.size[0] * 1.5).clamp(200.0, 1500.0) as usize;
        let at = |i: usize| self.x[0] + (self.x[1] - self.x[0]) * i as f64 / n as f64;
        let [lo, hi] = self.y;
        let span = hi - lo;
        let mut out = vec![];
        let mut cur: Vec<[f32; 2]> = vec![];
        let mut last: Option<(f64, f64)> = None;
        for i in 0..=n {
            let x = at(i);
            let v = e.at(x);
            if let (Some((px, py)), Some(y)) = (last, v) {
                // Between two samples a curve may leap over a gap instead of climbing.
                let leap = (y - py).abs() > 0.25 * span && {
                    let m = e.at((px + x) / 2.0);
                    m.is_none_or(|m| {
                        let (a, b) = (py.min(y), py.max(y));
                        m < a || m > b || (m - py).abs().max((m - y).abs()) > 0.93 * (y - py).abs()
                    })
                };
                if !leap {
                    // Keep the part between top and bottom.
                    let (mut a, mut b) = (0.0f64, 1.0f64);
                    let d = y - py;
                    if d.abs() < 1e-300 {
                        if y < lo || y > hi {
                            (a, b) = (1.0, 0.0);
                        }
                    } else {
                        let (p, q) = ((lo - py) / d, (hi - py) / d);
                        a = a.max(p.min(q));
                        b = b.min(p.max(q));
                    }
                    if a <= b {
                        let f = |k: f64| self.place(px + (x - px) * k, py + d * k);
                        if cur.is_empty() || a > 0.0 {
                            if cur.len() > 1 {
                                out.push(std::mem::take(&mut cur));
                            }
                            cur = vec![f(a)];
                        }
                        cur.push(f(b));
                        if b < 1.0 {
                            out.push(std::mem::take(&mut cur));
                        }
                    } else if cur.len() > 1 {
                        out.push(std::mem::take(&mut cur));
                    }
                } else if cur.len() > 1 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
            } else if cur.len() > 1 {
                out.push(std::mem::take(&mut cur));
            }
            last = v.map(|y| (x, y));
        }
        if cur.len() > 1 {
            out.push(cur);
        }
        out
    }

    /// Walk the zero line of f(x, y) through a net of small cells.
    fn trace_zero(&self, f: &Ex) -> Vec<Vec<[f32; 2]>> {
        const N: usize = 140;
        let gx = |i: usize| self.x[0] + (self.x[1] - self.x[0]) * i as f64 / N as f64;
        let gy = |j: usize| self.y[0] + (self.y[1] - self.y[0]) * j as f64 / N as f64;
        // A hair off zero, so a line never runs exactly through the corners.
        let v: Vec<f64> = (0..(N + 1) * (N + 1)).map(|k| f.at(gx(k % (N + 1)), gy(k / (N + 1))) + 1e-11).collect();
        let val = |i: usize, j: usize| v[j * (N + 1) + i];
        // An edge is named by its lower left corner and whether it goes up.
        let cross = |i: usize, j: usize, up: bool| -> Option<[f32; 2]> {
            let (i2, j2) = if up { (i, j + 1) } else { (i + 1, j) };
            let (a, b) = (val(i, j), val(i2, j2));
            if !a.is_finite() || !b.is_finite() || (a > 0.0) == (b > 0.0) {
                return None;
            }
            let k = a / (a - b);
            let (x, y) = (gx(i) + (gx(i2) - gx(i)) * k, gy(j) + (gy(j2) - gy(j)) * k);
            // At a pole the sign changes too, but the value there is anything but small.
            (f.at(x, y).abs() <= a.abs().max(b.abs()) * 1.001).then(|| self.place(x, y))
        };
        type Edge = (usize, usize, bool);
        let mut next: std::collections::HashMap<Edge, Vec<Edge>> = std::collections::HashMap::new();
        for j in 0..N {
            for i in 0..N {
                let hit: Vec<Edge> = [(i, j, false), (i + 1, j, true), (i, j + 1, false), (i, j, true)].into_iter().filter(|e| cross(e.0, e.1, e.2).is_some()).collect();
                let mut join = |a: Edge, b: Edge| {
                    next.entry(a).or_default().push(b);
                    next.entry(b).or_default().push(a);
                };
                match hit[..] {
                    [a, b] => join(a, b),
                    [a, b, c, d] => {
                        // Two branches in one cell: the middle says which corners belong together.
                        let m = f.at((gx(i) + gx(i + 1)) / 2.0, (gy(j) + gy(j + 1)) / 2.0) > 0.0;
                        if m == (val(i, j) > 0.0) { (join(a, b), join(c, d)) } else { (join(a, d), join(b, c)) };
                    }
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        let mut keys: Vec<Edge> = next.keys().copied().collect();
        // Open lines from their ends first, then closed ones.
        keys.sort_by_key(|k| (next[k].len() != 1, *k));
        for k in keys {
            let mut line: Vec<[f32; 2]> = vec![];
            let mut at = k;
            if next.get(&at).is_none_or(Vec::is_empty) {
                continue;
            }
            line.extend(cross(at.0, at.1, at.2));
            while let Some(to) = next.get_mut(&at).and_then(Vec::pop) {
                if let Some(back) = next.get_mut(&to)
                    && let Some(i) = back.iter().position(|b| *b == at)
                {
                    back.swap_remove(i);
                }
                line.extend(cross(to.0, to.1, to.2));
                at = to;
            }
            if line.len() > 1 {
                out.push(line);
            }
        }
        out
    }

    /// Choose the height so that what matters is in view.
    pub fn fit(&mut self) {
        let mut v: Vec<f64> = vec![0.0];
        for c in &self.curves {
            let Ok(e) = parse(&c.src) else { continue };
            if matches!(e, Eq::Zero(_)) {
                self.even();
                return;
            }
            let mut y: Vec<f64> = (0..=200).filter_map(|i| e.at(self.x[0] + (self.x[1] - self.x[0]) * i as f64 / 200.0)).collect();
            y.sort_by(f64::total_cmp);
            // The far ends of steep curves may leave the picture.
            if let (Some(a), Some(b)) = (y.get(y.len() / 5), y.get((y.len() * 4 / 5).min(y.len().saturating_sub(1)))) {
                v.extend([*a, *b]);
            }
            v.extend(marks(&e, self.x).iter().map(|m| m.2));
        }
        let (a, b) = (v.iter().copied().fold(f64::MAX, f64::min), v.iter().copied().fold(f64::MIN, f64::max));
        let pad = ((b - a) * 0.15).max(0.5);
        self.y = [a - pad, b + pad];
    }

    /// One unit as long upwards as sideways, so circles are round.
    pub fn even(&mut self) {
        let half = (self.x[1] - self.x[0]) / 2.0 * (self.size[1] / self.size[0].max(1.0)) as f64;
        let mid = (self.y[0] + self.y[1]) / 2.0;
        self.y = [mid - half, mid + half];
    }

    pub fn zoom(&mut self, k: f64, about: [f64; 2]) {
        let span = (self.x[1] - self.x[0]) * k;
        if !(1e-4..1e6).contains(&span) {
            return;
        }
        for (r, c) in [(&mut self.x, about[0]), (&mut self.y, about[1])] {
            *r = [c + (r[0] - c) * k, c + (r[1] - c) * k];
        }
    }
}

/// An equation as one would write it.
pub fn pretty(s: &str) -> String {
    let s = plain(s);
    let v: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = String::new();
    let mut i = 0;
    while i < v.len() {
        let c = v[i];
        let raised = |c: char| "0123456789".find(c).map(|k| "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().nth(k).unwrap_or(c));
        if c == '^' && v.get(i + 1).is_some_and(char::is_ascii_digit) && !v.get(i + 2).is_some_and(char::is_ascii_digit) && matches!(v[i + 1], '1'..='3') {
            out.extend(raised(v[i + 1]));
            i += 2;
            continue;
        }
        if c == '^' && v.get(i + 1) == Some(&'(') && v.get(i + 3) == Some(&')') && matches!(v[i + 2], '1'..='3') {
            out.extend(raised(v[i + 2]));
            i += 4;
            continue;
        }
        match c {
            '-' if i > 0 && !matches!(v[i - 1], '(' | '=' | '^' | '/' | '*') => out += " − ",
            '-' => out.push('−'),
            '+' | '=' => out += &format!(" {c} "),
            '*' => out.push('·'),
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn y(s: &str, x: f64) -> f64 {
        parse(s).unwrap_or_else(|e| panic!("{s}: {e:?}")).at(x).unwrap_or(f64::NAN)
    }

    #[test]
    fn reads_equations_as_written() {
        for (s, x, want) in [
            ("y=2x+3", 2.0, 7.0), ("x^2-4x+3", 5.0, 8.0), ("y = -x^2", 3.0, -9.0), ("2(x+1)(x-1)", 3.0, 16.0), ("f(x)=x²/2", 4.0, 8.0), ("y=\\frac{x^{2}}{4}-1", 4.0, 3.0),
            ("\\sqrt{x+1}", 8.0, 3.0), ("|x-3|", 1.0, 2.0), ("2|x|+1", -4.0, 9.0), ("sin^2x+cos^2x", 0.7, 1.0), ("sin 2x", 0.5, 1f64.sin()), ("e^x", 1.0, std::f64::consts::E), ("log 100x", 1.0, 2.0),
            ("2^x", 3.0, 8.0), ("x^3", -2.0, -8.0), ("x^(1/3)", -8.0, -2.0), ("πx", 1.0, std::f64::consts::PI), ("2pi", 0.0, std::f64::consts::TAU), ("\\sqrt[3]{x}", 27.0, 3.0), ("3=y", 0.0, 3.0), ("-2^2", 0.0, -4.0),
            ("\\frac{1}{2}x", 4.0, 2.0), ("x\\cdot 3", 2.0, 6.0), ("2x3", 2.0, 12.0),
        ] {
            assert!((y(s, x) - want).abs() < 1e-9, "{s} at {x}: {} not {want}", y(s, x));
        }
        assert_eq!(parse(""), Err(Bad::Empty));
        assert_eq!(parse("2x+"), Err(Bad::Short));
        assert_eq!(parse("2x+q"), Err(Bad::Sign('q')));
        assert!(parse("(x+1").is_err() && parse("y=x=2").is_err() && parse("ก").is_err());
        assert!(matches!(parse("2x+3y=6"), Ok(Eq::Zero(_))) && matches!(parse("x=3"), Ok(Eq::Zero(_))));
        assert_eq!(pretty("y=x^{2}-4x+3"), "y = x² − 4x + 3");
    }

    #[test]
    fn finds_vertex_and_roots() {
        let e = parse("x^2-4x+3").unwrap();
        let m = marks(&e, [-5.0, 5.0]);
        let has = |k: Mark, x: f64, y: f64| m.iter().any(|m| m.0 == k && (m.1 - x).abs() < 1e-3 && (m.2 - y).abs() < 1e-3);
        assert!(has(Mark::Low, 2.0, -1.0) && has(Mark::Root, 1.0, 0.0) && has(Mark::Root, 3.0, 0.0) && has(Mark::Start, 0.0, 3.0) && m.len() == 4, "{m:?}");
        assert_eq!(quadratic(&e), Some([1.0, -4.0, 3.0]));
        assert_eq!(quadratic(&parse("2x-1").unwrap()), Some([0.0, 2.0, -1.0]));
        assert_eq!(quadratic(&parse("sin x").unwrap()), None);
        // A gap is not a root.
        assert!(marks(&parse("1/x").unwrap(), [-5.0, 5.0]).is_empty());
        let m = meet(&parse("x^2").unwrap(), &parse("x+2").unwrap(), [-5.0, 5.0]);
        assert!(m.len() == 2 && (m[0].1 + 1.0).abs() < 1e-5 && (m[1].2 - 4.0).abs() < 1e-4, "{m:?}");
    }

    #[test]
    fn curves_stay_in_the_frame_and_break_at_gaps() {
        let g = Graph::default();
        for s in ["x^2", "1/x", "tan x", "x^2+y^2=9", "2x+3y=6", "x=3", "sqrt x", "xy=1"] {
            let v = g.trace(&parse(s).unwrap());
            assert!(!v.is_empty(), "{s}");
            for p in v.iter().flatten() {
                assert!((-0.1..=300.1).contains(&p[0]) && (-0.1..=300.1).contains(&p[1]), "{s} {p:?}");
            }
        }
        assert_eq!(g.trace(&parse("1/x").unwrap()).len(), 2);
        assert_eq!(g.trace(&parse("x^2").unwrap()).len(), 1);
        assert_eq!(g.trace(&parse("tan x").unwrap()).len(), 5); // five branches from -5 to 5, two of them cut
        let round = g.trace(&parse("x^2+y^2=9").unwrap());
        assert_eq!(round.len(), 1);
        for p in &round[0] {
            assert!(((p[0] - 150.0).hypot(p[1] - 150.0) - 90.0).abs() < 0.5, "{p:?}");
        }
        assert!(Graph { x: [2.0, 2.0], ..g }.items().is_empty());
    }
}
