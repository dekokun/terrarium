use std::time::Duration;
/// Cooperative pacing seam; callbacks let tests model a heavy indivisible tick.
pub fn pace(
    mut deficit: impl FnMut() -> f64,
    mut remaining: impl FnMut() -> f64,
    mut stop: impl FnMut() -> bool,
    mut sleep: impl FnMut(Duration),
) {
    while !stop() {
        let d = deficit().min(remaining()).min(0.1);
        if d <= 1e-9 {
            return;
        }
        sleep(Duration::from_secs_f64(d));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    #[test]
    fn heavy_tick_debt_is_repaid_before_another_tick() {
        let wall = Cell::new(1.0);
        pace(
            || 4.0 - wall.get(),
            || 10.0 - wall.get(),
            || false,
            |d| wall.set(wall.get() + d.as_secs_f64()),
        );
        assert!(
            wall.get() >= 4.0 - 1e-9,
            "CPU debt must not be discarded after a 100ms chunk"
        );
    }
    #[test]
    fn pacing_respects_remaining_wall_budget() {
        let wall = Cell::new(1.0);
        pace(
            || 4.0 - wall.get(),
            || 1.2 - wall.get(),
            || false,
            |d| wall.set(wall.get() + d.as_secs_f64()),
        );
        assert!(wall.get() >= 1.2 - 1e-9 && wall.get() <= 1.2 + 1e-9);
    }
}
