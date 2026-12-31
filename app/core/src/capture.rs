//! Recordings of what the camera saw, one frame per line, to study gestures that are missed.
//! Only the tracked points are kept: never a picture.
use crate::poses::{Face, Hand, Landmark, Point, Scene};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Frame {
    /// Seconds since the recording began.
    pub t: f64,
    pub aspect: f32,
    /// Each hand as the camera gave it: 21 points, x then y, and whether it was pinching.
    pub hands: Vec<(Vec<f32>, bool)>,
    /// How far behind its wrist each point of each hand is. Not in recordings from before 0.9.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depth: Vec<Vec<f32>>,
    /// The face's points, x then y, and its expressions.
    pub face: Option<(Vec<f32>, Vec<f32>)>,
}

fn round(v: f32) -> f32 { (v * 10000.0).round() / 10000.0 }

impl Frame {
    pub fn of(t: f64, scene: &Scene) -> Frame {
        // Back to the camera's own coordinates, before mirroring.
        let raw = |p: &Point, aspect: f32| [round(1.0 - p.0 / aspect), round(p.1)];
        let hands: Vec<&Hand> = [&scene.hand, &scene.other].into_iter().flatten().collect();
        let aspect = hands.first().map(|h| h.aspect).or(scene.face.as_ref().map(|f| f.aspect)).unwrap_or(16.0 / 9.0);
        Frame {
            t: (t * 1000.0).round() / 1000.0,
            aspect,
            hands: hands.iter().map(|h| (h.pts.iter().flat_map(|p| raw(p, h.aspect)).collect(), h.pose == crate::poses::Pose::Pinch)).collect(),
            depth: hands.iter().map(|h| h.depth.iter().map(|z| round(z / h.aspect)).collect()).collect(),
            face: scene.face.as_ref().map(|f| (f.pts.iter().flat_map(|p| raw(p, f.aspect)).collect(), f.expressions.iter().map(|v| round(*v)).collect())),
        }
    }
    /// The hands, as the camera gave them, for `Scene::next`.
    pub fn raw_hands(&self) -> Vec<[Landmark; 21]> {
        self.hands.iter().enumerate().filter(|(_, (v, _))| v.len() == 42)
            .map(|(n, (v, _))| std::array::from_fn(|i| (v[2 * i], v[2 * i + 1], self.depth.get(n).and_then(|d| d.get(i)).copied().unwrap_or(0.0)))).collect()
    }
    pub fn face(&self) -> Option<Face> {
        let (v, e) = self.face.as_ref()?;
        let pts: Vec<Point> = v.chunks(2).map(|c| (c[0], c[1])).collect();
        Face::new(&pts, e.clone(), self.aspect)
    }
    pub fn line(&self) -> String { serde_json::to_string(self).unwrap_or_default() }
    pub fn parse(line: &str) -> Option<Frame> { serde_json::from_str(line).ok() }
}
