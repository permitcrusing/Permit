use std::collections::BTreeSet;
#[derive(Default)]
pub struct Thresholds(BTreeSet<(u64, String, u64, u8)>);
impl Thresholds {
    pub fn crossed(
        &mut self,
        user: u64,
        bucket: &str,
        end: u64,
        percent: f64,
        now: u64,
    ) -> Vec<u8> {
        self.0.retain(|(_, _, e, _)| *e > now);
        if user == 0 || end <= now || !(0.0..=100.0).contains(&percent) {
            return vec![];
        }
        [80, 95, 100]
            .into_iter()
            .filter(|p| percent >= f64::from(*p) && self.0.insert((user, bucket.into(), end, *p)))
            .collect()
    }
}
