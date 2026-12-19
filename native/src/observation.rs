use crate::engine::Observer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    pub label: String,
    pub ids: Vec<u64>,
    pub lineages: Vec<u64>,
    pub cutoff: u64,
    pub initial_count: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observations {
    pub version: u32,
    pub instructions: u64,
    pub read_attempts: u64,
    pub read_successes: u64,
    pub omitted_edge_events: u64,
    pub omitted_raw_events: u64,
    pub dropped_frames: u64,
    pub first_tick: Option<u64>,
    pub last_tick: Option<u64>,
    pub last_sample: Option<u64>,
    pub sample_every: u64,
    pub bin_size: usize,
    pub edges: BTreeMap<String, Value>,
    pub raw: VecDeque<Value>,
    pub frames: VecDeque<Value>,
    pub watches: Vec<Watch>,
    pub gaps: VecDeque<Value>,
    pub instruction_bins: BTreeMap<usize, u64>,
    pub read_bins: BTreeMap<usize, u64>,
}
impl Default for Observations {
    fn default() -> Self {
        Self {
            version: 1,
            instructions: 0,
            read_attempts: 0,
            read_successes: 0,
            omitted_edge_events: 0,
            omitted_raw_events: 0,
            dropped_frames: 0,
            first_tick: None,
            last_tick: None,
            last_sample: None,
            sample_every: 100,
            bin_size: 128,
            edges: BTreeMap::new(),
            raw: VecDeque::new(),
            frames: VecDeque::new(),
            watches: vec![],
            gaps: VecDeque::new(),
            instruction_bins: BTreeMap::new(),
            read_bins: BTreeMap::new(),
        }
    }
}
fn u(x: &Value, k: &str) -> u64 {
    x[k].as_u64().unwrap_or(0)
}
impl Observations {
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let s: Self = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid observation state: {e}"))?;
        if s.version != 1
            || s.sample_every == 0
            || s.sample_every > 1_000_000
            || s.bin_size == 0
            || s.bin_size > 8192
            || s.edges.len() > 128
            || s.raw.len() > 32
            || s.frames.len() > 8
            || s.watches.len() > 8
            || s.gaps.len() > 8
            || s.read_successes > s.read_attempts
        {
            return Err("invalid observation bounds or version".into());
        }
        for w in &s.watches {
            if w.label.len() > 100 || w.ids.len() > 32 || w.lineages.len() > 32 {
                return Err("invalid watch bounds".into());
            }
        }
        Ok(s)
    }
    pub fn value(&self) -> Value {
        serde_json::to_value(self).expect("finite observer state")
    }
    pub fn configure(&mut self, every: u64, bin: usize) -> Result<(), String> {
        if !(1..=1_000_000).contains(&every) || !(1..=8192).contains(&bin) {
            return Err("invalid observation sampling or bin size".into());
        }
        self.sample_every = every;
        self.bin_size = bin;
        Ok(())
    }
    pub fn gap(&mut self, from: u64, to: u64) {
        if to > from {
            self.gaps.push_back(
                json!({"fromTick":from,"throughTick":to,"reason":"instrumentation-disabled"}),
            );
            while self.gaps.len() > 8 {
                self.gaps.pop_front();
            }
        }
    }
    pub fn watch(
        &mut self,
        label: String,
        ids: Vec<u64>,
        lineages: Vec<u64>,
        census: &Value,
    ) -> Result<Value, String> {
        if self.watches.len() >= 8
            || label.is_empty()
            || label.len() > 100
            || ids.len() > 32
            || lineages.len() > 32
            || (ids.is_empty() && lineages.is_empty())
            || ids.iter().chain(lineages.iter()).any(|n| *n == 0)
        {
            return Err("watch requires bounded nonempty positive ID/lineage selectors (8 watches, 32 selectors)".into());
        }
        if self.watches.iter().any(|w| w.label == label) {
            return Err("watch label already exists".into());
        }
        let bodies = census["organisms"]
            .as_array()
            .ok_or("census organisms missing")?;
        let cutoff = bodies.iter().map(|o| u(o, "id")).max().unwrap_or(0);
        let initial_count = bodies
            .iter()
            .filter(|o| ids.contains(&u(o, "id")) || lineages.contains(&u(o, "lineage")))
            .count();
        let w = Watch {
            label,
            ids,
            lineages,
            cutoff,
            initial_count,
        };
        let result = serde_json::to_value(&w).unwrap();
        self.watches.push(w);
        Ok(result)
    }
    pub fn due(&self, tick: u64) -> bool {
        self.last_sample
            .is_none_or(|t| tick.saturating_sub(t) >= self.sample_every)
    }
    pub fn sample(&mut self, census: &Value) {
        let tick = u(census, "tick");
        let Some(bodies) = census["organisms"].as_array() else {
            return;
        };
        if self.last_sample == Some(tick) {
            self.frames.pop_back();
        }
        let patches = u(&census["config"], "patches") as usize;
        let bin = self.bin_size.max(patches.div_ceil(256));
        let mut regions: Vec<Value> = vec![];
        for start in (0..patches).step_by(bin) {
            let end = (start + bin).min(patches);
            let local: Vec<_> = bodies
                .iter()
                .filter(|o| {
                    let p = u(o, "patch") as usize;
                    p >= start && p < end
                })
                .collect();
            let mut codes: BTreeMap<String, usize> = BTreeMap::new();
            let mut lineages: BTreeMap<u64, usize> = BTreeMap::new();
            let mut carriers = 0;
            for o in &local {
                let code = o["code"].as_array().cloned().unwrap_or_default();
                if code.iter().any(|n| n.as_u64() == Some(13)) {
                    carriers += 1;
                }
                let key = code
                    .iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                *codes.entry(key).or_default() += 1;
                *lineages.entry(u(o, "lineage")).or_default() += 1;
            }
            let mut top: Vec<_> = codes.into_iter().collect();
            top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            top.truncate(3);
            let instructions = self
                .instruction_bins
                .iter()
                .filter(|(p, _)| **p >= start && **p < end)
                .map(|(_, n)| *n)
                .sum::<u64>();
            let reads = self
                .read_bins
                .iter()
                .filter(|(p, _)| **p >= start && **p < end)
                .map(|(_, n)| *n)
                .sum::<u64>();
            regions.push(json!({"start":start,"endExclusive":end,"population":local.len(),"readCarriers":carriers,"lineages":lineages.len(),"topCodes":top,"executedInstructionsCumulative":instructions,"readAttemptsCumulative":reads}));
        }
        let mut cohorts = vec![];
        for w in &self.watches {
            let selected: Vec<_> = bodies
                .iter()
                .filter(|o| w.ids.contains(&u(o, "id")) || w.lineages.contains(&u(o, "lineage")))
                .collect();
            let original = selected.iter().filter(|o| u(o, "id") <= w.cutoff).count();
            let mut sites: BTreeMap<u64, usize> = BTreeMap::new();
            for o in &selected {
                *sites.entry(u(o, "patch")).or_default() += 1;
            }
            cohorts.push(json!({"label":w.label,"population":selected.len(),"originalAlive":original,"originalMissing":w.initial_count.saturating_sub(original),"postWatchBirthsAlive":selected.len()-original,"occupiedPatches":sites.len(),"maxColocated":sites.values().max().copied().unwrap_or(0),"memberDetails":selected.iter().take(32).map(|o|json!({"id":o["id"],"lineage":o["lineage"],"patch":o["patch"]})).collect::<Vec<_>>(),"detailsTruncated":selected.len()>32}));
        }
        self.frames.push_back(json!({"tick":tick,"population":bodies.len(),"binSize":bin,"regions":regions,"cohorts":cohorts}));
        self.last_sample = Some(tick);
        if self.frames.len() > 8 {
            self.frames.pop_front();
            self.dropped_frames = self.dropped_frames.saturating_add(1);
        }
    }
    pub fn report(&self) -> Value {
        json!({"mode":"bounded-full","instructions":self.instructions,"readAttempts":self.read_attempts,"readSuccesses":self.read_successes,"coverage":{"firstTick":self.first_tick,"lastTick":self.last_tick,"gaps":self.gaps},"retention":{"maxEdges":128,"maxRawEvents":32,"maxFrames":8,"omittedSuccessfulEdgeEvents":self.omitted_edge_events,"omittedRawEvents":self.omitted_raw_events,"droppedFrames":self.dropped_frames},"edges":self.edges,"recentReads":self.raw,"latestFrame":self.frames.back(),"limitations":["READ-to-WRITE/COPY_R-to-descendant provenance is not measured","co-location or reading does not establish cooperation or multicellularity","first-neighbor and bounded first-seen edge retention introduce selection bias","frames are tick samples, not continuous pair contact"]})
    }
}
impl Observer for Observations {
    fn instruction(&mut self, tick: u64, patch: usize, _opcode: u8) {
        self.instructions = self.instructions.saturating_add(1);
        self.first_tick.get_or_insert(tick);
        self.last_tick = Some(tick);
        let n = self.instruction_bins.entry(patch).or_default();
        *n = n.saturating_add(1);
    }
    fn read(&mut self, event: Value) {
        self.read_attempts = self.read_attempts.saturating_add(1);
        let p = u(&event, "patch") as usize;
        let n = self.read_bins.entry(p).or_default();
        *n = n.saturating_add(1);
        if event["success"].as_bool() == Some(true) {
            self.read_successes = self.read_successes.saturating_add(1);
            let key = format!("{}:{}", u(&event, "sourceId"), u(&event, "targetId"));
            if let Some(e) = self.edges.get_mut(&key) {
                let count = u(e, "count").saturating_add(1);
                *e = json!({"count":count,"latest":event});
            } else if self.edges.len() < 128 {
                self.edges.insert(key, json!({"count":1,"latest":event}));
            } else {
                self.omitted_edge_events = self.omitted_edge_events.saturating_add(1);
            }
        }
        self.raw.push_back(event);
        if self.raw.len() > 32 {
            self.raw.pop_front();
            self.omitted_raw_events = self.omitted_raw_events.saturating_add(1);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_counts_and_failed_reads_are_separate() {
        let mut o = Observations::default();
        o.instruction(1, 0, 13);
        o.read(json!({"tick":1,"patch":0,"success":false}));
        assert_eq!(o.instructions, 1);
        assert_eq!(o.read_attempts, 1);
        assert_eq!(o.read_successes, 0);
        for _ in 0..50 {
            o.read(json!({"tick":1,"patch":0,"success":false}));
        }
        assert_eq!(o.raw.len(), 32);
        assert_eq!(o.omitted_raw_events, 19);
        assert!(Observations::from_value(&o.value()).is_ok());
    }
    #[test]
    fn lineage_watch_distinguishes_replacement() {
        let mut o = Observations::default();
        let c = json!({"tick":1,"config":{"patches":4},"organisms":[{"id":1,"lineage":1,"patch":0,"code":[13]}]});
        o.watch("a".into(), vec![], vec![1], &c).unwrap();
        let c = json!({"tick":2,"config":{"patches":4},"organisms":[{"id":2,"lineage":1,"patch":0,"code":[13]}]});
        o.sample(&c);
        assert_eq!(o.frames[0]["cohorts"][0]["originalAlive"], 0);
        assert_eq!(o.frames[0]["cohorts"][0]["postWatchBirthsAlive"], 1);
    }
}
