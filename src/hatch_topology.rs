//! Own bounded planar loop construction and containment, separate from DWG wire.
//! ODA5.4.1 §20.4.75 style0/1/2 and Autodesk HATCH boundary/OCS semantics.
//! No CAD pattern rendering/gradient approximation and no spline tessellation.
use crate::{
    hatches::{BoundaryGeometry, Edge, Hatch},
    Affine3, Error, ErrorKind, Result,
};
use std::f64::consts::TAU;
type Point = [f64; 2];
fn error(kind: ErrorKind, context: &'static str) -> Error {
    Error::new(kind, 0, context)
}
#[derive(Clone, Debug)]
pub struct BoundaryLimits {
    pub max_points: usize,
    pub max_curve_segments: usize,
    pub tolerance_mm: f64,
    pub join_tolerance_mm: f64,
}
impl Default for BoundaryLimits {
    fn default() -> Self {
        Self {
            max_points: 500_000,
            max_curve_segments: 8192,
            tolerance_mm: 0.25,
            join_tolerance_mm: 1e-6,
        }
    }
}
#[derive(Clone, Debug)]
pub struct TopologyLimits {
    pub max_rings: usize,
    pub max_intersection_tests: usize,
    pub max_depth: usize,
    pub tolerance_mm: f64,
}
impl Default for TopologyLimits {
    fn default() -> Self {
        Self {
            max_rings: 4096,
            max_intersection_tests: 2_000_000,
            max_depth: 32,
            tolerance_mm: 1e-6,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub outer: usize,
    pub holes: Vec<usize>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Topology {
    pub parents: Vec<Option<usize>>,
    pub depths: Vec<usize>,
    pub regions: Vec<Region>,
}
fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn valid(p: Point) -> Result<Point> {
    if p.iter().any(|v| !v.is_finite() || v.abs() > 1e15) {
        return Err(error(
            ErrorKind::InvalidEncoding,
            "HATCH projected coordinates",
        ));
    }
    Ok(p)
}
struct Builder<'a> {
    transform: Affine3,
    ocs: crate::geometry::Ocs,
    elevation: f64,
    unit: f64,
    limits: &'a BoundaryLimits,
    used: usize,
}
impl Builder<'_> {
    fn point(&self, p: Point) -> Result<Point> {
        let world = self.ocs.to_world([p[0], p[1], self.elevation])?;
        let p = self.transform.point(world)?;
        valid([p[0] * self.unit, p[1] * self.unit])
    }
    fn vector(&self, p: Point) -> Result<Point> {
        let world = self.ocs.to_world([p[0], p[1], 0.])?;
        let p = self.transform.vector(world)?;
        valid([p[0] * self.unit, p[1] * self.unit])
    }
    fn push(&mut self, ring: &mut Vec<Point>, p: Point) -> Result<()> {
        valid(p)?;
        if ring
            .last()
            .is_some_and(|q| distance(*q, p) <= self.limits.join_tolerance_mm)
        {
            return Ok(());
        }
        if self.used >= self.limits.max_points {
            return Err(error(
                ErrorKind::LimitExceeded,
                "HATCH flattened point budget",
            ));
        }
        ring.try_reserve(1)
            .map_err(|_| error(ErrorKind::LimitExceeded, "HATCH flattened allocation"))?;
        ring.push(p);
        self.used += 1;
        Ok(())
    }
    fn start(&mut self, ring: &mut Vec<Point>, p: Point) -> Result<()> {
        if let Some(last) = ring.last() {
            if distance(*last, p) > self.limits.join_tolerance_mm {
                return Err(error(
                    ErrorKind::UnsupportedFeature,
                    "unordered/disconnected HATCH boundary edges",
                ));
            }
            Ok(())
        } else {
            self.push(ring, p)
        }
    }
    fn line(&mut self, ring: &mut Vec<Point>, start: Point, end: Point) -> Result<()> {
        let a = self.point(start)?;
        let b = self.point(end)?;
        self.start(ring, a)?;
        self.push(ring, b)
    }
    fn curve(
        &mut self,
        ring: &mut Vec<Point>,
        center: Point,
        a: Point,
        b: Point,
        start: f64,
        sweep: f64,
    ) -> Result<()> {
        if !start.is_finite() || !sweep.is_finite() || sweep.abs() > TAU + 1e-8 {
            return Err(error(
                ErrorKind::UnsupportedFeature,
                "HATCH curve parameter interval",
            ));
        }
        let c = self.point(center)?;
        let a = self.vector(a)?;
        let b = self.vector(b)?;
        let bound = a[0].hypot(a[1]).hypot(b[0].hypot(b[1]));
        let step = 2.
            * (1. - self.limits.tolerance_mm / bound.max(self.limits.tolerance_mm))
                .clamp(-1., 1.)
                .acos();
        let n = ((sweep.abs() / step).ceil() as usize).max(if (sweep.abs() - TAU).abs() < 1e-8 {
            32
        } else {
            8
        });
        if n > self.limits.max_curve_segments {
            return Err(error(
                ErrorKind::LimitExceeded,
                "HATCH curve tessellation budget",
            ));
        }
        let at = |angle: f64| {
            [
                c[0] + a[0] * angle.cos() + b[0] * angle.sin(),
                c[1] + a[1] * angle.cos() + b[1] * angle.sin(),
            ]
        };
        self.start(ring, at(start))?;
        for i in 1..=n {
            self.push(ring, at(start + sweep * i as f64 / n as f64))?;
        }
        Ok(())
    }
    fn edge(&mut self, ring: &mut Vec<Point>, edge: &Edge) -> Result<()> {
        match edge {
            Edge::Line { start, end } => self.line(ring, *start, *end),
            Edge::Arc {
                center,
                radius,
                start,
                end,
                ccw,
            } => {
                // A circular HATCH edge measures both angles in its traversal
                // direction. Convert both to the positive-CCW OCS basis before
                // computing the sweep, including intervals crossing zero.
                let (from, to) = if *ccw {
                    (*start, *end)
                } else {
                    (-*start, -*end)
                };
                self.curve(
                    ring,
                    *center,
                    [*radius, 0.],
                    [0., *radius],
                    from,
                    signed_sweep(from, to, *ccw)?,
                )
            }
            Edge::Ellipse {
                center,
                major,
                ratio,
                start,
                end,
                ccw,
            } => self.curve(
                ring,
                *center,
                *major,
                [-major[1] * ratio, major[0] * ratio],
                *start,
                signed_sweep(*start, *end, *ccw)?,
            ),
            Edge::Spline(_) => Err(error(
                ErrorKind::UnsupportedFeature,
                "HATCH spline boundary tessellation unavailable",
            )),
        }
    }
}
fn signed_sweep(start: f64, end: f64, ccw: bool) -> Result<f64> {
    let delta = end - start;
    if !delta.is_finite() || delta.abs() > TAU + 1e-8 {
        return Err(error(ErrorKind::UnsupportedFeature, "HATCH arc interval"));
    }
    let sweep = if (delta.abs() - TAU).abs() < 1e-8 {
        TAU
    } else if ccw {
        delta.rem_euclid(TAU)
    } else {
        (-delta).rem_euclid(TAU)
    };
    Ok(if ccw { sweep } else { -sweep })
}
/// Projection with a path index for each output ring. A pinched boundary
/// contributes two rings but remains a single unmodified path in the file.
#[derive(Clone, Debug)]
pub struct ProjectedRings {
    pub rings: Vec<Vec<Point>>,
    pub source_paths: Vec<usize>,
}

/// An isolated vertex shared by two rings. Use source_paths to tell a
/// split path from a point contact between independent paths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VertexContact {
    pub rings: [usize; 2],
    pub point: Point,
}

fn point_key(p: Point) -> [u64; 2] {
    p.map(|x| if x == 0. { 0 } else { x.to_bits() })
}

impl ProjectedRings {
    fn push(&mut self, source: usize, mut ring: Vec<Point>) -> Result<()> {
        // Only an exact, single shared vertex can be separated without
        // moving endpoints. Never snap narrow gaps or invent cut edges.
        let mut seen = std::collections::BTreeMap::new();
        let mut pinch = None;
        for (i, &p) in ring.iter().enumerate() {
            if let Some(first) = seen.insert(point_key(p), i) {
                if pinch.replace((first, i)).is_some() {
                    return Err(error(
                        ErrorKind::UnsupportedFeature,
                        "multiple repeated HATCH vertices",
                    ));
                }
            }
        }
        if let Some((a, b)) = pinch {
            let part: Vec<_> = ring.drain(a..b).collect();
            if part.len() < 3 || ring.len() < 3 || area(&part) * area(&ring) <= 0. {
                return Err(error(
                    ErrorKind::UnsupportedFeature,
                    "ambiguous pinched HATCH path",
                ));
            }
            self.rings.push(part);
            self.source_paths.push(source);
        }
        self.rings.push(ring);
        self.source_paths.push(source);
        Ok(())
    }
}

impl Hatch {
    /// Closed WCS/INSERT-projected XY rings in millimeters. Validate the
    /// whole result with classify before filling. A path may split at a pinch.
    pub fn boundary_rings(
        &self,
        transform: Affine3,
        unit_mm: f64,
        limits: &BoundaryLimits,
    ) -> Result<Vec<Vec<Point>>> {
        Ok(self
            .boundary_rings_with_sources(transform, unit_mm, limits)?
            .rings)
    }
    pub fn boundary_rings_with_sources(
        &self,
        transform: Affine3,
        unit_mm: f64,
        limits: &BoundaryLimits,
    ) -> Result<ProjectedRings> {
        self.project_rings(transform, unit_mm, limits, false)
    }
    /// Closed OCS XY rings for pattern clipping before INSERT/units.
    /// The two tolerance fields in BoundaryLimits are source drawing units here.
    pub fn boundary_rings_ocs(&self, limits: &BoundaryLimits) -> Result<Vec<Vec<Point>>> {
        Ok(self.boundary_rings_ocs_with_sources(limits)?.rings)
    }
    pub fn boundary_rings_ocs_with_sources(
        &self,
        limits: &BoundaryLimits,
    ) -> Result<ProjectedRings> {
        self.project_rings(Affine3::IDENTITY, 1., limits, true)
    }
    fn project_rings(
        &self,
        transform: Affine3,
        unit_mm: f64,
        limits: &BoundaryLimits,
        ocs_only: bool,
    ) -> Result<ProjectedRings> {
        if !unit_mm.is_finite()
            || unit_mm <= 0.
            || !limits.tolerance_mm.is_finite()
            || limits.tolerance_mm <= 0.
            || !limits.join_tolerance_mm.is_finite()
            || limits.join_tolerance_mm <= 0.
        {
            return Err(error(
                ErrorKind::InvalidEncoding,
                "HATCH boundary projection policy",
            ));
        }
        let mut builder = Builder {
            transform,
            ocs: crate::geometry::Ocs::new(if ocs_only {
                [0., 0., 1.]
            } else {
                self.extrusion
            })?,
            elevation: if ocs_only { 0. } else { self.elevation },
            unit: unit_mm,
            limits,
            used: 0,
        };
        let mut projected = ProjectedRings {
            rings: Vec::new(),
            source_paths: Vec::new(),
        };
        projected
            .rings
            .try_reserve_exact(self.paths.len())
            .map_err(|_| error(ErrorKind::LimitExceeded, "HATCH ring allocation"))?;
        for (source, path) in self.paths.iter().enumerate() {
            let mut ring = Vec::new();
            match &path.geometry {
                BoundaryGeometry::Edges(edges) => {
                    for edge in edges {
                        builder.edge(&mut ring, edge)?;
                    }
                }
                BoundaryGeometry::Polyline {
                    closed, vertices, ..
                } => {
                    if !closed || vertices.len() < 2 {
                        return Err(error(
                            ErrorKind::UnsupportedFeature,
                            "open/short HATCH polyline boundary",
                        ));
                    }
                    for i in 0..vertices.len() {
                        let a = &vertices[i];
                        let b = &vertices[(i + 1) % vertices.len()];
                        if let Some(arc) = crate::geometry::bulge_arc(a.point, b.point, a.bulge)? {
                            builder.curve(
                                &mut ring,
                                arc.center,
                                [arc.radius, 0.],
                                [0., arc.radius],
                                arc.start_angle,
                                arc.sweep,
                            )?;
                        } else {
                            builder.line(&mut ring, a.point, b.point)?;
                        }
                    }
                }
            }
            if ring.len() < 3 || distance(ring[0], *ring.last().unwrap()) > limits.join_tolerance_mm
            {
                return Err(error(
                    ErrorKind::UnsupportedFeature,
                    "open/degenerate projected HATCH loop",
                ));
            }
            ring.pop();
            if ring.len() < 3 {
                return Err(error(
                    ErrorKind::UnsupportedFeature,
                    "HATCH ring has fewer than three points",
                ));
            }
            projected.push(source, ring)?;
        }
        Ok(projected)
    }
}

type Bounds = [f64; 4];
fn bounds(ring: &[Point]) -> Bounds {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in ring {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
    }
    b
}
fn disjoint(a: Bounds, b: Bounds, e: f64) -> bool {
    a[2] + e < b[0] || b[2] + e < a[0] || a[3] + e < b[1] || b[3] + e < a[1]
}
fn area(ring: &[Point]) -> f64 {
    let o = ring[0];
    (0..ring.len())
        .map(|i| {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
        })
        .sum::<f64>()
        * 0.5
}
fn orientation(a: Point, b: Point, c: Point, e: f64) -> i8 {
    let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let tolerance = e * distance(a, b).max(distance(a, c)).max(1.);
    if cross.abs() <= tolerance {
        0
    } else if cross > 0. {
        1
    } else {
        -1
    }
}
fn on_segment(p: Point, a: Point, b: Point, e: f64) -> bool {
    orientation(a, b, p, e) == 0
        && p[0] >= a[0].min(b[0]) - e
        && p[0] <= a[0].max(b[0]) + e
        && p[1] >= a[1].min(b[1]) - e
        && p[1] <= a[1].max(b[1]) + e
}
fn intersects(a: Point, b: Point, c: Point, d: Point, e: f64) -> bool {
    if disjoint(bounds(&[a, b]), bounds(&[c, d]), e) {
        return false;
    }
    let x = orientation(a, b, c, e);
    let y = orientation(a, b, d, e);
    let u = orientation(c, d, a, e);
    let v = orientation(c, d, b, e);
    x * y < 0 && u * v < 0
        || x == 0 && on_segment(c, a, b, e)
        || y == 0 && on_segment(d, a, b, e)
        || u == 0 && on_segment(a, c, d, e)
        || v == 0 && on_segment(b, c, d, e)
}
struct Work {
    left: usize,
}
impl Work {
    fn step(&mut self) -> Result<()> {
        if self.left == 0 {
            return Err(error(
                ErrorKind::LimitExceeded,
                "HATCH topology intersection/containment budget",
            ));
        }
        self.left -= 1;
        Ok(())
    }
}
fn inside(p: Point, ring: &[Point], e: f64, work: &mut Work) -> Result<bool> {
    let mut yes = false;
    for i in 0..ring.len() {
        work.step()?;
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        if on_segment(p, a, b, e) {
            return Err(error(
                ErrorKind::UnsupportedFeature,
                "touching HATCH boundary containment",
            ));
        }
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            yes = !yes;
        }
    }
    Ok(yes)
}
// A crossing, T-junction or a shared interval is not a vertex contact.
fn shared_endpoint(a: Point, b: Point, c: Point, d: Point, e: f64) -> Result<Point> {
    for (p, x) in [(a, b), (b, a)] {
        for (q, y) in [(c, d), (d, c)] {
            if p == q && !on_segment(x, p, y, e) && !on_segment(y, p, x, e) {
                return Ok(p);
            }
        }
    }
    Err(error(
        ErrorKind::UnsupportedFeature,
        "crossing or overlapping HATCH boundaries",
    ))
}

/// Style 0: odd parity with islands, 1: outermost, 2: ignore holes.
/// A single shared vertex per pair is allowed. Crossings remain errors.
pub fn classify(rings: &[Vec<Point>], style: u16, limits: &TopologyLimits) -> Result<Topology> {
    Ok(classify_with_contacts(rings, style, limits)?.0)
}

pub fn classify_with_contacts(
    rings: &[Vec<Point>],
    style: u16,
    limits: &TopologyLimits,
) -> Result<(Topology, Vec<VertexContact>)> {
    if style > 2 || !limits.tolerance_mm.is_finite() || limits.tolerance_mm <= 0. {
        return Err(error(
            ErrorKind::InvalidEncoding,
            "HATCH topology style/tolerance",
        ));
    }
    if rings.len() > limits.max_rings {
        return Err(error(ErrorKind::LimitExceeded, "HATCH topology ring count"));
    }
    let e = limits.tolerance_mm;
    let mut work = Work {
        left: limits.max_intersection_tests,
    };
    let mut boxes = Vec::new();
    let mut areas = Vec::new();
    for ring in rings {
        if ring.len() < 3 {
            return Err(error(
                ErrorKind::UnsupportedFeature,
                "short HATCH topology ring",
            ));
        }
        for p in ring {
            valid(*p)?;
        }
        let a = area(ring).abs();
        if !a.is_finite() || a <= e * e {
            return Err(error(
                ErrorKind::UnsupportedFeature,
                "degenerate HATCH topology ring",
            ));
        }
        boxes.push(bounds(ring));
        areas.push(a);
        for i in 0..ring.len() {
            for j in i + 1..ring.len() {
                if j == i + 1 || i == 0 && j == ring.len() - 1 {
                    continue;
                }
                work.step()?;
                if intersects(
                    ring[i],
                    ring[(i + 1) % ring.len()],
                    ring[j],
                    ring[(j + 1) % ring.len()],
                    e,
                ) {
                    return Err(error(
                        ErrorKind::UnsupportedFeature,
                        "self-intersecting HATCH loop",
                    ));
                }
            }
        }
    }
    let mut contacts = Vec::new();
    let mut parents: Vec<Option<usize>> = vec![None; rings.len()];
    for i in 0..rings.len() {
        for j in i + 1..rings.len() {
            work.step()?;
            if disjoint(boxes[i], boxes[j], e) {
                continue;
            }
            let mut contact = None;
            for a in 0..rings[i].len() {
                let p = rings[i][a];
                let q = rings[i][(a + 1) % rings[i].len()];
                for b in 0..rings[j].len() {
                    work.step()?;
                    let u = rings[j][b];
                    let v = rings[j][(b + 1) % rings[j].len()];
                    if intersects(p, q, u, v, e) {
                        let point = shared_endpoint(p, q, u, v, e)?;
                        if contact.is_some_and(|prev| prev != point) {
                            return Err(error(
                                ErrorKind::UnsupportedFeature,
                                "multiple HATCH contacts between two rings",
                            ));
                        }
                        contact = Some(point);
                    }
                }
            }
            let (small, large) = if areas[i] < areas[j] { (i, j) } else { (j, i) };
            let probe = if let Some(point) = contact {
                if contacts.len() >= limits.max_rings {
                    return Err(error(
                        ErrorKind::LimitExceeded,
                        "HATCH vertex contact budget",
                    ));
                }
                contacts.push(VertexContact {
                    rings: [i, j],
                    point,
                });
                // Never use the common vertex for the containment test.
                // With no further intersections the rest of the ring is
                // connected and lies on just one side of the other boundary.
                usize::from(rings[small][0] == point)
            } else {
                0
            };
            if areas[small] < areas[large]
                && parents[small].is_none_or(|parent| areas[large] < areas[parent])
                && inside(rings[small][probe], &rings[large], e, &mut work)?
            {
                parents[small] = Some(large);
            }
        }
    }
    let mut depths = vec![0; rings.len()];
    for i in 0..rings.len() {
        let mut node = parents[i];
        while let Some(parent) = node {
            depths[i] += 1;
            if depths[i] > limits.max_depth || depths[i] > rings.len() {
                return Err(error(ErrorKind::LimitExceeded, "HATCH containment depth"));
            }
            node = parents[parent];
        }
    }
    let mut regions = Vec::new();
    for i in 0..rings.len() {
        if style == 0 && !depths[i].is_multiple_of(2) || style != 0 && parents[i].is_some() {
            continue;
        }
        let holes = if style == 2 {
            Vec::new()
        } else {
            (0..rings.len())
                .filter(|j| parents[*j] == Some(i))
                .collect()
        };
        regions.push(Region { outer: i, holes });
    }
    Ok((
        Topology {
            parents,
            depths,
            regions,
        },
        contacts,
    ))
}

// Pattern definitions are already expressed in final OCS angle/spacing/phase.
pub use crate::hatch_pattern::{pattern_segments, PatternLimits};

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    fn builder(limits: &BoundaryLimits) -> Builder<'_> {
        Builder {
            transform: Affine3::IDENTITY,
            ocs: crate::geometry::Ocs::new([0., 0., 1.]).unwrap(),
            elevation: 0.,
            unit: 1.,
            limits,
            used: 0,
        }
    }

    fn arc(start: f64, end: f64, ccw: bool) -> Edge {
        Edge::Arc {
            center: [0., 0.],
            radius: 2.,
            start,
            end,
            ccw,
        }
    }

    #[test]
    fn circular_edges_measure_angles_in_their_traversal_direction() {
        let limits = BoundaryLimits::default();
        for ccw in [false, true] {
            let sign = if ccw { 1. } else { -1. };
            let edge = arc(FRAC_PI_2, PI, ccw);
            let mut ring = vec![[0., 2. * sign]];
            let mut b = builder(&limits);
            b.edge(&mut ring, &edge).unwrap();
            assert!(ring.iter().all(|p| p[0] <= 1e-12 && p[1] * sign >= -1e-12));
            assert!(distance(*ring.last().unwrap(), [-2., 0.]) < 1e-12);
            // Real gaps must not be bridged to make a fill.
            assert!(b.edge(&mut vec![[0., 2. * sign + 1e-4]], &edge).is_err());
        }
    }

    #[test]
    fn clockwise_arc_crosses_zero_in_ocs_before_reflection() {
        let limits = BoundaryLimits::default();
        let mut b = builder(&limits);
        b.transform.rows[0][0] = -1.;
        let mut path = vec![];
        b.edge(&mut path, &arc(7. * FRAC_PI_4, FRAC_PI_4, false))
            .unwrap();
        let d = 2_f64.sqrt();
        assert!(distance(path[0], [-d, d]) < 1e-12);
        assert!(distance(*path.last().unwrap(), [-d, -d]) < 1e-12);
        assert!(path.iter().all(|p| p[0] <= -d + 1e-12));
        assert!(path.windows(2).all(|p| p[0][1] > p[1][1]));

        let mut circle = vec![];
        b.edge(&mut circle, &arc(0., TAU, false)).unwrap();
        assert!(circle.len() >= 33);
        assert!(circle[1][1] < 0.);
        assert!(distance(circle[0], *circle.last().unwrap()) < 1e-12);
    }
}
