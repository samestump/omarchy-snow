//! Turbulent wind over the snow: a two-dimensional lattice Boltzmann model (D2Q9) after Tanji, Inatsu & Okaze (2021).
//! Unlike theirs, its ground changes: drifts and balls are solid cells, so the snow reshapes the wind that carries it.
//! The lattice always looks downwind and in units of the wind; whoever asks scales and mirrors the answer.

use crate::sim::random;

/// Size of a cell, px: four drift columns.
pub const CELL: f32 = 12.0;
/// Cells the wind crosses in one step. Much more and the air would act compressible.
const SPEED: f32 = 0.1;
/// Friction velocity as a share of the wind ten metres up, and the height the full wind is reached at, in cells.
const FRICTION: f32 = 0.037;
const LAYER: f32 = 20.0;
/// Relaxation time of air alone, and the Smagorinsky constant squared.
const TAU: f32 = 0.5001;
const EDDIES: f32 = 0.12 * 0.12;
/// Share of the air that sticks to the ground; the rest slides along, as cells this big cannot resolve its thin still layer.
const STICKS: f32 = 0.005;
/// Cells before the outlet where eddies are damped, so that none come back from it.
const DAMPED: usize = 15;

const DIRS: [[i32; 2]; 9] = [[0, 0], [1, 0], [0, 1], [-1, 0], [0, -1], [1, 1], [-1, 1], [-1, -1], [1, -1]];
const WEIGHTS: [f32; 9] =
    [4.0 / 9.0, 1.0 / 9.0, 1.0 / 9.0, 1.0 / 9.0, 1.0 / 9.0, 1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0, 1.0 / 36.0];
/// How much of the stresses xx, yy and xy each direction carries.
const STRESS: [[f32; 3]; 9] = {
    let mut all = [[0.0; 3]; 9];
    let mut k = 0;
    while k < 9 {
        let (x, y, w) = (DIRS[k][0] as f32, DIRS[k][1] as f32, 4.5 * WEIGHTS[k]);
        all[k] = [w * (x * x - 1.0 / 3.0), w * (y * y - 1.0 / 3.0), w * 2.0 * x * y];
        k += 1;
    }
    all
};
/// Where each direction goes after hitting a wall, and after sliding along the open top.
const BACK: [usize; 9] = [0, 3, 4, 1, 2, 7, 8, 5, 6];
const SLIP: [usize; 9] = [0, 1, 4, 3, 2, 8, 7, 6, 5];

fn equilibrium(rho: f32, [u, v]: [f32; 2]) -> [f32; 9] {
    std::array::from_fn(|i| {
        let along = DIRS[i][0] as f32 * u + DIRS[i][1] as f32 * v;
        WEIGHTS[i] * rho * (1.0 + 3.0 * along + 4.5 * along * along - 1.5 * (u * u + v * v))
    })
}

fn moments(f: &[f32; 9]) -> (f32, [f32; 2]) {
    let rho: f32 = f.iter().sum();
    // Faster than this the lattice falls apart; only a sudden change of the ground gets there.
    let limit = |v: f32| v.clamp(-0.3, 0.3);
    (rho, [limit((f[1] + f[5] + f[8] - f[3] - f[6] - f[7]) / rho), limit((f[2] + f[5] + f[6] - f[4] - f[7] - f[8]) / rho)])
}

pub struct Air {
    nx: usize,
    ny: usize,
    f: Vec<[f32; 9]>,
    next: Vec<[f32; 9]>,
    solid: Vec<bool>,
    /// Cells with nothing but air on all sides.
    clear: Vec<bool>,
    /// Smoothed velocity in units of the wind.
    flow: Vec<[f32; 2]>,
    /// Turbulence of the incoming wind, for every row.
    noise: Vec<[f32; 2]>,
    /// The part of a step still owed to the clock.
    due: f32,
}

impl Air {
    pub fn new(w: f32, h: f32) -> Self {
        let (nx, ny) = ((w / CELL).ceil().max(4.0) as usize, (h / CELL).ceil().max(4.0) as usize);
        let still = equilibrium(1.0, [0.0, 0.0]);
        let mut air = Air {
            nx,
            ny,
            f: vec![still; nx * ny],
            next: vec![still; nx * ny],
            solid: vec![false; nx * ny],
            clear: vec![false; nx * ny],
            flow: vec![[0.0; 2]; nx * ny],
            noise: vec![[0.0; 2]; ny],
            due: 0.0,
        };
        // Undisturbed wind everywhere.
        for i in 0..air.f.len() {
            let u = profile((i / nx) as f32 + 0.5);
            air.flow[i] = [u, 0.0];
            air.f[i] = equilibrium(1.0, [u * SPEED, 0.0]);
        }
        air
    }

    /// Mark the cells that snow fills; `solid` gets the middle of each cell in px along and up.
    pub fn shape(&mut self, solid: impl Fn(f32, f32) -> bool) {
        for i in 0..self.solid.len() {
            let now = solid(((i % self.nx) as f32 + 0.5) * CELL, ((i / self.nx) as f32 + 0.5) * CELL);
            if now != self.solid[i] {
                self.solid[i] = now;
                self.f[i] = equilibrium(1.0, [0.0, 0.0]);
                self.flow[i] = [0.0; 2];
            }
        }
        for y in 1..self.ny - 1 {
            for x in 1..self.nx - 1 {
                let i = y * self.nx + x;
                self.clear[i] = [i - self.nx, i, i + self.nx].iter().all(|m| !self.solid[m - 1..=m + 1].contains(&true));
            }
        }
    }

    /// Let the air move `way` px on.
    pub fn blow(&mut self, way: f32, rng: &mut u32) {
        self.due += way / (CELL * SPEED);
        while self.due >= 1.0 {
            self.due -= 1.0;
            self.step(rng);
        }
    }

    fn step(&mut self, rng: &mut u32) {
        let (nx, ny) = (self.nx, self.ny);
        self.next.fill([0.0; 9]);
        for y in 0..ny {
            for x in 0..nx {
                let i = y * nx + x;
                if self.solid[i] {
                    continue;
                }
                let f = &self.f[i];
                let (rho, u) = moments(f);
                let seen = &mut self.flow[i];
                // Averaged over about ten steps: sound waves of the lattice are not wind.
                seen[0] += (u[0] / SPEED - seen[0]) * 0.1;
                seen[1] += (u[1] / SPEED - seen[1]) * 0.1;
                let eq = equilibrium(rho, u);
                let off: [f32; 9] = std::array::from_fn(|k| f[k] - eq[k]);
                // Eddies too small for the lattice act as extra viscosity (Smagorinsky), solved for the relaxation time.
                let xx = off[1] + off[3] + off[5] + off[6] + off[7] + off[8];
                let yy = off[2] + off[4] + off[5] + off[6] + off[7] + off[8];
                let xy = off[5] - off[6] + off[7] - off[8];
                let stress = (xx * xx + yy * yy + 2.0 * xy * xy).sqrt();
                let mut tau = 0.5 * (TAU + (TAU * TAU + 18.0 * 2.0_f32.sqrt() * EDDIES * stress / rho).sqrt());
                tau += 0.3 * (x + DAMPED).saturating_sub(nx) as f32 / DAMPED as f32;
                // Only the stress is passed on (a regularized collision): the rest is what makes thin air unstable.
                let keep = 1.0 - 1.0 / tau;
                let after: [f32; 9] =
                    std::array::from_fn(|k| eq[k] + keep * (STRESS[k][0] * xx + STRESS[k][1] * yy + STRESS[k][2] * xy));
                if self.clear[i] {
                    for (k, out) in after.into_iter().enumerate() {
                        let to = i as i32 + DIRS[k][1] * nx as i32 + DIRS[k][0];
                        self.next[to as usize][k] += out;
                    }
                    continue;
                }
                for (k, out) in after.into_iter().enumerate() {
                    let (tx, mut ty, mut dir) = (x as i32 + DIRS[k][0], y as i32 + DIRS[k][1], k);
                    if tx < 0 || tx >= nx as i32 {
                        continue;
                    }
                    if ty >= ny as i32 {
                        (ty, dir) = (y as i32, SLIP[k]);
                    }
                    let to = ty.max(0) as usize * nx + tx as usize;
                    if ty >= 0 && !self.solid[to] {
                        self.next[to][dir] += out;
                        continue;
                    }
                    // Over level ground the air slides on into the cell beside; at steps it is thrown back.
                    let side = y * nx + tx as usize;
                    let level = tx != x as i32 && ty < y as i32 && (y == 0 || self.solid[i - nx]) && !self.solid[side];
                    let back = if level { STICKS } else { 1.0 };
                    self.next[i][BACK[k]] += out * back;
                    self.next[side][SLIP[k]] += out * (1.0 - back);
                }
            }
        }
        std::mem::swap(&mut self.f, &mut self.next);
        self.edges(rng);
    }

    /// Wind with turbulence comes in on one side and leaves freely on the other.
    fn edges(&mut self, rng: &mut u32) {
        let nx = self.nx;
        let ground = (0..self.ny).take_while(|y| self.solid[y * nx]).count();
        let mut last = [0.0; 2];
        for y in ground..self.ny {
            let height = (y - ground) as f32 + 0.5;
            let mean = profile(height);
            // Eddies grow with the height; each lasts as long as it takes to pass.
            let keep = (-mean * SPEED / (0.4 * height / 3.0).max(2.0)).exp();
            for (noise, last) in self.noise[y].iter_mut().zip(&mut last) {
                // Neighbouring rows share half of their gusts.
                let fresh = (random(rng) * 2.0 - 1.0) * 3.0_f32.sqrt();
                *last = (*last + fresh) * 0.5_f32.sqrt();
                *noise = *noise * keep + *last * (1.0 - keep * keep).sqrt();
            }
            // Stresses u'u' = 10/3, w'w' = 5/3 and u'w' = -1 in units of the friction velocity squared.
            let [a, b] = self.noise[y].map(|n| n * FRICTION);
            let u = [(mean + 1.826 * a) * SPEED, (1.169 * b - 0.548 * a) * SPEED];
            let row = y * nx;
            if !self.solid[row + 1] {
                // Not the density of the cell beside: sound would bounce between the two and shake the whole side.
                self.f[row] = equilibrium(1.0, u);
            }
        }
        for row in (0..self.f.len()).step_by(nx).filter(|row| !self.solid[row + nx - 1]) {
            let inside = if self.solid[row + nx - 2] { [0.0; 2] } else { moments(&self.f[row + nx - 2]).1 };
            // An eddy that reaches the outlet must not suck air back in.
            self.f[row + nx - 1] = equilibrium(1.0, [inside[0].max(0.0), inside[1]]);
        }
    }

    /// Wind along and up at a point in px, in units of the wind.
    pub fn at(&self, along: f32, up: f32) -> [f32; 2] {
        let (x, y) = ((along / CELL - 0.5).clamp(0.0, self.nx as f32 - 1.001), (up / CELL - 0.5).max(0.0));
        if y >= self.ny as f32 - 1.0 {
            return [1.0, 0.0];
        }
        let (i, j) = (x as usize, y as usize);
        let (fx, fy) = (x - i as f32, y - j as f32);
        std::array::from_fn(|k| {
            let v = |x: usize, y: usize| self.flow[y * self.nx + x][k];
            (v(i, j) * (1.0 - fx) + v(i + 1, j) * fx) * (1.0 - fy) + (v(i, j + 1) * (1.0 - fx) + v(i + 1, j + 1) * fx) * fy
        })
    }
}

/// Mean wind over open ground, `height` in cells: logarithmic near the surface.
fn profile(height: f32) -> f32 {
    (1.0 + (height / LAYER).ln() * FRICTION / 0.4 * 2.0).clamp(0.2, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mean(air: &mut Air, spots: &[(f32, f32)]) -> Vec<[f32; 2]> {
        let mut rng = 7;
        air.blow(3000.0, &mut rng);
        let mut sums = vec![[0.0; 2]; spots.len()];
        for _ in 0..600 {
            air.blow(12.0, &mut rng);
            for (s, (x, y)) in sums.iter_mut().zip(spots) {
                let v = air.at(*x, *y);
                (s[0], s[1]) = (s[0] + v[0] / 600.0, s[1] + v[1] / 600.0);
            }
        }
        sums
    }

    #[test]
    fn wind_is_even_over_open_ground() {
        let mut air = Air::new(1440.0, 576.0);
        air.shape(|_, up| up < 60.0);
        let near = mean(&mut air, &[(200.0, 81.0), (700.0, 81.0), (1200.0, 81.0), (700.0, 400.0)]);
        assert!(near[..3].iter().all(|v| (0.4..0.6).contains(&v[0]) && v[1].abs() < 0.05) && near[3][0] > 0.95, "{near:?}");
    }

    /// Figure 7 of the paper, with the fence 72 px high: the air turns back behind it.
    /// Here for nine or ten heights, in the paper for six or seven: a flat world has no eddies across the wind.
    #[test]
    fn behind_a_fence_the_wind_turns_back() {
        let mut air = Air::new(1600.0, 540.0);
        air.shape(|x, up| up < 72.0 && (500.0..512.0).contains(&x));
        let [far, front, over, behind, beyond] = mean(
            &mut air,
            &[(150.0, 22.0), (434.0, 22.0), (506.0, 110.0), (506.0 + 72.0 * 6.0, 22.0), (506.0 + 72.0 * 12.0, 22.0)],
        )[..] else { unreachable!() };
        assert!(front[0] < far[0] * 0.5 && over[1] > 0.2, "{far:?} {front:?} {over:?}");
        assert!(behind[0] < -0.1 && beyond[0] > 0.1, "{behind:?} {beyond:?}");
    }

    #[test]
    fn the_air_does_not_shake_where_it_comes_in() {
        let (mut air, mut rng) = (Air::new(1440.0, 576.0), 7);
        air.shape(|x, up| up < 60.0 + x * 0.05);
        air.blow(4000.0, &mut rng);
        for along in [15.0, 40.0, 100.0, 250.0] {
            let (mut last, mut jumps) = (air.at(along, 300.0)[1], 0.0);
            for _ in 0..600 {
                // One frame of the strongest wind.
                air.blow(400.0 / 60.0, &mut rng);
                let now = air.at(along, 300.0)[1];
                jumps += (now - last).abs() / 600.0;
                last = now;
            }
            assert!(jumps < 0.03, "{along}: {jumps}");
        }
    }

    #[test]
    fn the_air_survives_a_restless_ground() {
        let (mut air, mut rng) = (Air::new(1440.0, 576.0), 7);
        for k in 0..400 {
            let at = 300.0 + 97.0 * (k * k % 11) as f32;
            air.shape(|x, up| up < 60.0 + 50.0 * (x / 70.0 + k as f32).sin() || (x - at).hypot(up - 180.0) < 50.0);
            air.blow(20.0, &mut rng);
        }
        air.blow(3000.0, &mut rng);
        let fastest = air.flow.iter().map(|v| v[0].hypot(v[1])).fold(0.0, f32::max);
        assert!(fastest > 1.0 && fastest < 2.5 && air.f.iter().flatten().all(|f| f.is_finite()), "{fastest}");
    }
}
