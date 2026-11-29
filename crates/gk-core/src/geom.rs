//! Képernyő-geometria: szélek, belépési pontok, kurzormozgás több monitor esetén.

use crate::proto::{Edge, Rect};

pub fn bbox(screens: &[Rect]) -> Rect {
    if screens.is_empty() {
        return Rect { x: 0, y: 0, w: 1920, h: 1080 };
    }
    let x0 = screens.iter().map(|r| r.x).min().unwrap();
    let y0 = screens.iter().map(|r| r.y).min().unwrap();
    let x1 = screens.iter().map(|r| r.right()).max().unwrap();
    let y1 = screens.iter().map(|r| r.bottom()).max().unwrap();
    Rect { x: x0, y: y0, w: (x1 - x0).max(1), h: (y1 - y0).max(1) }
}

pub fn in_any(screens: &[Rect], x: i32, y: i32) -> bool {
    screens.iter().any(|r| r.contains(x, y))
}

fn clamp_in(r: &Rect, x: i32, y: i32) -> (i32, i32) {
    (x.clamp(r.x, r.right() - 1), y.clamp(r.y, r.bottom() - 1))
}

/// A ponthoz legközelebbi monitor
pub fn nearest<'a>(screens: &'a [Rect], x: i32, y: i32) -> Option<&'a Rect> {
    screens.iter().min_by_key(|r| {
        let (cx, cy) = clamp_in(r, x, y);
        let (dx, dy) = ((cx - x) as i64, (cy - y) as i64);
        dx * dx + dy * dy
    })
}

/// Arány (0..1) a szél mentén, a teljes asztal befoglaló téglalapjához mérve
pub fn frac_along(screens: &[Rect], edge: Edge, x: i32, y: i32) -> f32 {
    let b = bbox(screens);
    let f = match edge {
        Edge::Left | Edge::Right => (y - b.y) as f32 / (b.h - 1).max(1) as f32,
        Edge::Top | Edge::Bottom => (x - b.x) as f32 / (b.w - 1).max(1) as f32,
    };
    f.clamp(0.0, 1.0)
}

/// Hol jelenjen meg a kurzor, ha ezen a szélen, ennél az aránynál érkezik
pub fn entry_point(screens: &[Rect], edge: Edge, frac: f32) -> (i32, i32) {
    const M: i32 = 3; // ennyi képpontra a széltől, hogy ne váltson azonnal vissza
    let b = bbox(screens);
    let frac = frac.clamp(0.0, 1.0);
    match edge {
        Edge::Left | Edge::Right => {
            let y = b.y + ((b.h - 1) as f32 * frac).round() as i32;
            let cands: Vec<&Rect> = screens.iter().filter(|r| y >= r.y && y < r.bottom()).collect();
            let m = if edge == Edge::Left { cands.iter().min_by_key(|r| r.x) } else { cands.iter().max_by_key(|r| r.right()) };
            match m {
                Some(m) => (if edge == Edge::Left { m.x + M } else { m.right() - 1 - M }, y),
                None => {
                    let x = if edge == Edge::Left { b.x } else { b.right() - 1 };
                    match nearest(screens, x, y) {
                        Some(r) => {
                            let (_, cy) = clamp_in(r, x, y);
                            (if edge == Edge::Left { r.x + M } else { r.right() - 1 - M }, cy)
                        }
                        None => (b.x + b.w / 2, b.y + b.h / 2),
                    }
                }
            }
        }
        Edge::Top | Edge::Bottom => {
            let x = b.x + ((b.w - 1) as f32 * frac).round() as i32;
            let cands: Vec<&Rect> = screens.iter().filter(|r| x >= r.x && x < r.right()).collect();
            let m = if edge == Edge::Top { cands.iter().min_by_key(|r| r.y) } else { cands.iter().max_by_key(|r| r.bottom()) };
            match m {
                Some(m) => (x, if edge == Edge::Top { m.y + M } else { m.bottom() - 1 - M }),
                None => {
                    let y = if edge == Edge::Top { b.y } else { b.bottom() - 1 };
                    match nearest(screens, x, y) {
                        Some(r) => {
                            let (cx, _) = clamp_in(r, x, y);
                            (cx, if edge == Edge::Top { r.y + M } else { r.bottom() - 1 - M })
                        }
                        None => (b.x + b.w / 2, b.y + b.h / 2),
                    }
                }
            }
        }
    }
}

/// Vezérelt gépen: relatív elmozdulás alkalmazása. Visszaadja az új pozíciót, és ha a kurzor
/// az asztal szélén "kifelé tolódott", akkor azt a szélt (és az arányt).
pub fn apply_move(screens: &[Rect], cur: (i32, i32), dx: i32, dy: i32) -> ((i32, i32), Option<(Edge, f32)>) {
    if screens.is_empty() {
        return ((cur.0 + dx, cur.1 + dy), None);
    }
    let (cx, cy) = if in_any(screens, cur.0, cur.1) {
        cur
    } else {
        let r = nearest(screens, cur.0, cur.1).unwrap();
        clamp_in(r, cur.0, cur.1)
    };
    let (tx, ty) = (cx + dx, cy + dy);
    if in_any(screens, tx, ty) {
        return ((tx, ty), None);
    }
    let mut exit_x = None;
    let mut exit_y = None;
    // vízszintes lépés
    let nx = if in_any(screens, tx, cy) {
        tx
    } else {
        let m = screens.iter().find(|r| r.contains(cx, cy)).unwrap();
        let clamped = tx.clamp(m.x, m.right() - 1);
        if dx < 0 && tx < m.x {
            exit_x = Some(Edge::Left);
        } else if dx > 0 && tx >= m.right() {
            exit_x = Some(Edge::Right);
        }
        clamped
    };
    // függőleges lépés a már elmozdított x-szel
    let ny = if in_any(screens, nx, ty) {
        ty
    } else {
        let m = screens.iter().find(|r| r.contains(nx, cy)).or_else(|| nearest(screens, nx, cy)).unwrap();
        let clamped = ty.clamp(m.y, m.bottom() - 1);
        if dy < 0 && ty < m.y {
            exit_y = Some(Edge::Top);
        } else if dy > 0 && ty >= m.bottom() {
            exit_y = Some(Edge::Bottom);
        }
        clamped
    };
    let (nx, ny) = if in_any(screens, nx, ny) { (nx, ny) } else { clamp_in(nearest(screens, nx, ny).unwrap(), nx, ny) };
    let exit = match (exit_x, exit_y) {
        (Some(a), Some(b)) => Some(if dx.abs() >= dy.abs() { a } else { b }),
        (a, b) => a.or(b),
    };
    ((nx, ny), exit.map(|e| (e, frac_along(screens, e, nx, ny))))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    #[test]
    fn single_screen_exit() {
        let s = [r(0, 0, 1920, 1080)];
        assert_eq!(apply_move(&s, (100, 100), 10, 0), ((110, 100), None));
        let (p, e) = apply_move(&s, (1915, 540), 20, 0);
        assert_eq!(p, (1919, 540));
        assert_eq!(e.unwrap().0, Edge::Right);
        let (p, e) = apply_move(&s, (3, 540), -20, 3);
        assert_eq!(p, (0, 543));
        assert_eq!(e.unwrap().0, Edge::Left);
        let (_, e) = apply_move(&s, (500, 2), 0, -5);
        assert_eq!(e.unwrap().0, Edge::Top);
    }
    #[test]
    fn dual_screen_cross_inside() {
        // két monitor egymás mellett, a jobb oldali alacsonyabb
        let s = [r(0, 0, 1920, 1080), r(1920, 200, 1280, 720)];
        // átmegy a belső határon
        assert_eq!(apply_move(&s, (1910, 500), 20, 0), ((1930, 500), None));
        // a jobb monitor fölötti üres részbe ütközik: nem kilépés, csak megáll (függőlegesen)
        let (p, e) = apply_move(&s, (2000, 210), 0, -30);
        assert_eq!(p, (2000, 200));
        assert_eq!(e.unwrap().0, Edge::Top); // a jobb monitor teteje az asztal széle
        // bal monitor alsó része mellől jobbra: nincs ott monitor → clamp, kilépés jobbra
        let (p, e) = apply_move(&s, (1915, 1000), 20, 0);
        assert_eq!(p, (1919, 1000));
        assert_eq!(e.unwrap().0, Edge::Right);
    }
    #[test]
    fn entry_points() {
        let s = [r(0, 0, 1920, 1080), r(1920, 200, 1280, 720)];
        assert_eq!(entry_point(&s, Edge::Left, 0.5), (3, 540));
        let (x, y) = entry_point(&s, Edge::Right, 0.5);
        assert_eq!((x, y), (3200 - 4, 540));
        let (x, y) = entry_point(&s, Edge::Right, 0.05); // y=54: csak a bal monitoron
        assert_eq!((x, y), (1920 - 4, 54));
        let f = frac_along(&s, Edge::Left, 0, 540);
        assert!((f - 0.5).abs() < 0.01);
    }
}
