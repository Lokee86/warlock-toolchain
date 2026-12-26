use iced::{Point, Rectangle};

const NEAR_PLANE: f32 = 20.0;
const MIN_DISTANCE: f32 = 80.0;
const MAX_DISTANCE: f32 = 2600.0;
const PAN_WORLD_PER_PIXEL: f32 = 520.0;

#[derive(Debug, Clone)]
pub struct Camera3D {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
    pub fov: f32,
    pub goal_target: Option<[f32; 3]>,
    pub goal_distance: Option<f32>,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            distance: 580.0,
            target: [0.0; 3],
            fov: 520.0,
            goal_target: None,
            goal_distance: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProjectedPoint {
    pub screen: Point,
    pub depth: f32,
    pub scale: f32,
}

impl Camera3D {
    /// World → screen perspective projection. Returns `None` for points at or
    /// behind the near plane.
    pub fn project(&self, x: f32, y: f32, z: f32, bounds: Rectangle) -> Option<ProjectedPoint> {
        let tx = x - self.target[0];
        let ty = y - self.target[1];
        let tz = z - self.target[2];
        // Rotate by -yaw around Y, then -pitch around X.
        let (sy, cy) = self.yaw.sin_cos();
        let rx = tx * cy - tz * sy;
        let rz = tx * sy + tz * cy;
        let (sp, cp) = self.pitch.sin_cos();
        let ry = ty * cp + rz * sp;
        let rz = -ty * sp + rz * cp;
        let z_cam = rz + self.distance;
        if z_cam <= NEAR_PLANE {
            return None;
        }
        let scale = self.fov * (bounds.width.min(bounds.height) / 600.0) / z_cam;
        Some(ProjectedPoint {
            screen: Point::new(
                bounds.x + bounds.width / 2.0 + rx * scale,
                bounds.y + bounds.height / 2.0 - ry * scale,
            ),
            depth: z_cam,
            scale,
        })
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.cancel_easing();
        self.yaw += dx * 0.005;
        self.pitch = (self.pitch + dy * 0.005).clamp(-1.45, 1.45);
    }

    /// Drag-pan the target in the camera-right / camera-up plane, scaled so the
    /// scene roughly follows the cursor at the current zoom depth.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.cancel_easing();
        let (right, up, _) = self.basis();
        let s = self.distance / PAN_WORLD_PER_PIXEL;
        for i in 0..3 {
            self.target[i] += (-right[i] * dx + up[i] * dy) * s;
        }
    }

    /// `factor > 1` zooms in, `factor < 1` zooms out.
    pub fn zoom(&mut self, factor: f32) {
        self.cancel_easing();
        self.distance = (self.distance / factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }

    /// Queue a smooth glide toward `(x, y, z)` at a comfortable viewing
    /// distance instead of snapping.
    pub fn focus_point(&mut self, x: f32, y: f32, z: f32) {
        self.goal_target = Some([x, y, z]);
        self.goal_distance = Some(300.0);
    }

    /// Advance any queued focus glide by one tick (exponential lerp `t = 0.16`).
    /// Returns `true` while the camera is still moving.
    pub fn step_easing(&mut self) -> bool {
        const T: f32 = 0.16;
        const EPSILON: f32 = 0.5;
        let mut moved = false;
        if let Some(goal) = self.goal_target {
            let mut residual = 0.0f32;
            for i in 0..3 {
                let delta = goal[i] - self.target[i];
                self.target[i] += delta * T;
                residual = residual.max(delta.abs());
            }
            if residual <= EPSILON {
                self.target = goal;
                self.goal_target = None;
            }
            moved = true;
        }
        if let Some(goal) = self.goal_distance {
            let delta = goal - self.distance;
            self.distance += delta * T;
            if delta.abs() <= EPSILON {
                self.distance = goal;
                self.goal_distance = None;
            }
            moved = true;
        }
        moved
    }

    fn cancel_easing(&mut self) {
        self.goal_target = None;
        self.goal_distance = None;
    }

    /// Camera-basis flight (forward/right/up deltas in world units).
    pub fn fly(&mut self, forward: f32, right: f32, up: f32) {
        let (r, u, f) = self.basis();
        for i in 0..3 {
            self.target[i] += f[i] * forward + r[i] * right + u[i] * up;
        }
    }

    /// (right, up, forward) world-space basis vectors of the camera.
    fn basis(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let right = [cy, 0.0, -sy];
        let up = [sp * sy, cp, sp * cy];
        let forward = [cp * sy, -sp, cp * cy];
        (right, up, forward)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Rectangle {
        Rectangle::new(Point::ORIGIN, iced::Size::new(800.0, 600.0))
    }

    #[test]
    fn projects_target_to_canvas_center() {
        let camera = Camera3D::default();
        let p = camera.project(0.0, 0.0, 0.0, bounds()).unwrap();
        assert!((p.screen.x - 400.0).abs() < 0.01);
        assert!((p.screen.y - 300.0).abs() < 0.01);
        assert!((p.depth - camera.distance).abs() < 0.01);
        assert!((p.scale - camera.fov / camera.distance).abs() < 0.001);
    }

    #[test]
    fn orbit_rotates_yaw_and_clamps_pitch() {
        let mut camera = Camera3D::default();
        camera.orbit(100.0, 0.0);
        assert!(camera.yaw > 0.45);
        camera.orbit(0.0, 10000.0);
        assert_eq!(camera.pitch, 1.45);
        camera.orbit(0.0, -100000.0);
        assert_eq!(camera.pitch, -1.45);
    }

    #[test]
    fn zoom_clamps_distance() {
        let mut camera = Camera3D::default();
        camera.zoom(1000.0);
        assert_eq!(camera.distance, MIN_DISTANCE);
        camera.zoom(0.0001);
        assert_eq!(camera.distance, MAX_DISTANCE);
    }

    #[test]
    fn project_rejects_points_behind_near_plane() {
        let camera = Camera3D {
            yaw: 0.0,
            pitch: 0.0,
            ..Camera3D::default()
        };
        assert!(
            camera
                .project(0.0, 0.0, -camera.distance - 100.0, bounds())
                .is_none()
        );
        assert!(camera.project(0.0, 0.0, 0.0, bounds()).is_some());
    }

    #[test]
    fn pan_moves_target_in_camera_plane() {
        let mut camera = Camera3D {
            yaw: 0.0,
            pitch: 0.0,
            ..Camera3D::default()
        };
        camera.pan(100.0, 0.0);
        assert!(camera.target[0] < 0.0);
        assert_eq!(camera.target[2], 0.0);
    }

    #[test]
    fn focus_point_queues_goal_and_step_easing_converges() {
        let mut camera = Camera3D::default();
        camera.focus_point(10.0, 20.0, 30.0);
        assert_eq!(camera.goal_target, Some([10.0, 20.0, 30.0]));
        assert_eq!(camera.goal_distance, Some(300.0));
        for _ in 0..200 {
            camera.step_easing();
        }
        assert_eq!(camera.target, [10.0, 20.0, 30.0]);
        assert_eq!(camera.distance, 300.0);
        assert_eq!(camera.goal_target, None);
        assert_eq!(camera.goal_distance, None);
        assert!(!camera.step_easing());
    }

    #[test]
    fn manual_input_cancels_easing() {
        let mut camera = Camera3D::default();
        camera.focus_point(10.0, 20.0, 30.0);
        camera.pan(5.0, 5.0);
        assert_eq!(camera.goal_target, None);
        camera.focus_point(1.0, 2.0, 3.0);
        camera.orbit(10.0, 0.0);
        assert_eq!(camera.goal_target, None);
        camera.focus_point(1.0, 2.0, 3.0);
        camera.zoom(1.2);
        assert_eq!(camera.goal_target, None);
    }

    #[test]
    fn fly_moves_target_along_camera_basis() {
        let mut camera = Camera3D {
            yaw: 0.0,
            pitch: 0.0,
            ..Camera3D::default()
        };
        camera.fly(50.0, 0.0, 0.0);
        assert!((camera.target[2] - 50.0).abs() < 0.001);
    }
}
