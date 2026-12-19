type Point = [f32; 2];
type Rect = [f32; 4];

/// Whether the new pointer point is inside the polygon from its previous point to all four popup
/// corners. On the first move, the source element's corners stand in for a previous point.
pub(super) fn in_corridor(source: Option<Rect>, target: Rect, from: Option<Point>, point: Point) -> bool {
    if !point.into_iter().all(f32::is_finite)
        || !target.into_iter().all(f32::is_finite)
        || target[2] < 0.0
        || target[3] < 0.0
    {
        return false;
    }
    let mut points = match from {
        Some(point) => vec![point],
        None => {
            let Some(source) =
                source.filter(|rect| rect.iter().all(|value| value.is_finite()) && rect[2] >= 0.0 && rect[3] >= 0.0)
            else {
                return false;
            };
            corners(source).to_vec()
        }
    };
    points.extend(corners(target));
    let polygon = convex_hull(points);
    if polygon.len() < 3 {
        return false;
    }
    polygon.iter().zip(polygon.iter().cycle().skip(1)).take(polygon.len()).all(|(&a, &b)| cross(a, b, point) >= -0.1)
}

fn corners([x, y, width, height]: Rect) -> [Point; 4] {
    [[x, y], [x + width, y], [x + width, y + height], [x, y + height]]
}

fn cross(a: Point, b: Point, c: Point) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn convex_hull(mut points: Vec<Point>) -> Vec<Point> {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();

    let mut lower = Vec::new();
    for &point in &points {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0 {
            lower.pop();
        }
        lower.push(point);
    }
    let mut upper = Vec::new();
    for &point in points.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0 {
            upper.pop();
        }
        upper.push(point);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}
