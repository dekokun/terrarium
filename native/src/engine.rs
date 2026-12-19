//! Deterministic, bounded, operandless artificial-life VM. No host I/O.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};

pub const OPS: [&str; 17] = [
    "NOP",
    "HARVEST0",
    "HARVEST1",
    "ALLOC",
    "COPY",
    "IF_MORE",
    "JUMP_COPY",
    "DIVIDE",
    "JUMP_START",
    "INC",
    "DEC",
    "IF_ZERO",
    "MOVE",
    "READ",
    "WRITE",
    "COPY_R",
    "SEEK",
];
pub const ANCESTOR: [u8; 12] = [1, 1, 1, 1, 1, 1, 3, 4, 5, 6, 7, 8];
pub trait Observer {
    fn instruction(&mut self, tick: u64, patch: usize, opcode: u8);
    fn read(&mut self, event: Value);
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    patches: usize,
    resource_cap: f64,
    influx: f64,
    harvest_amount: f64,
    instruction_cost: f64,
    memory_cost: f64,
    allocation_cost: f64,
    copy_cost: f64,
    edit_cost: f64,
    move_cost: f64,
    max_energy: f64,
    initial_energy: f64,
    child_energy: f64,
    recycle_fraction: f64,
    max_population: usize,
    max_memory: usize,
    min_genome: usize,
    max_genome: usize,
    slice: usize,
    max_age: u64,
    mutation_rate: f64,
    insertion_rate: f64,
    deletion_rate: f64,
    history_limit: usize,
    trace_limit: usize,
    archive_limit: usize,
    lineage_limit: usize,
    inoculate: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            patches: 16,
            resource_cap: 200.,
            influx: 8.,
            harvest_amount: 8.,
            instruction_cost: 0.1,
            memory_cost: 0.002,
            allocation_cost: 0.1,
            copy_cost: 0.05,
            edit_cost: 0.2,
            move_cost: 0.2,
            max_energy: 160.,
            initial_energy: 40.,
            child_energy: 8.,
            recycle_fraction: 0.5,
            max_population: 128,
            max_memory: 8192,
            min_genome: 1,
            max_genome: 128,
            slice: 12,
            max_age: 1200,
            mutation_rate: 0.01,
            insertion_rate: 0.002,
            deletion_rate: 0.002,
            history_limit: 2000,
            trace_limit: 32,
            archive_limit: 512,
            lineage_limit: 512,
            inoculate: true,
        }
    }
}
fn normalize_number(v: &mut Value) {
    if let Value::Number(n) = v
        && n.is_f64()
        && let Some(x) = n.as_f64()
        && x.fract() == 0.
        && x.abs() <= 9_007_199_254_740_991.
    {
        *v = if x < 0. {
            json!(x as i64)
        } else {
            json!(x as u64)
        };
    }
}
fn normalize_members(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for v in o.values_mut() {
                normalize_number(v);
            }
        }
        Value::Array(a) => {
            for v in a {
                normalize_number(v);
            }
        }
        _ => {}
    }
}
impl Config {
    fn parse(v: Value, partial: bool) -> Result<Self, String> {
        let v = if partial {
            let mut defaults = serde_json::to_value(Self::default()).map_err(|e| e.to_string())?;
            let obj = v.as_object().ok_or("config must be object")?;
            for (k, v) in obj {
                if !defaults.as_object().unwrap().contains_key(k) {
                    return Err(format!("unknown config {k}"));
                }
                if if k == "inoculate" {
                    !v.is_boolean()
                } else {
                    !v.is_number()
                } {
                    return Err(format!("invalid config {k}"));
                }
                defaults[k] = v.clone();
            }
            defaults
        } else {
            v
        };
        let mut v = v;
        normalize_members(&mut v);
        let c: Self = serde_json::from_value(v).map_err(|e| format!("config: {e}"))?;
        c.validate()?;
        Ok(c)
    }
    fn validate(&self) -> Result<(), String> {
        let c = self;
        for (name, x, lo, hi) in [
            ("resourceCap", c.resource_cap, 0., 10000.),
            ("influx", c.influx, 0., 1000.),
            ("harvestAmount", c.harvest_amount, 0., 1000.),
            ("instructionCost", c.instruction_cost, 0., 100.),
            ("memoryCost", c.memory_cost, 0., 100.),
            ("allocationCost", c.allocation_cost, 0., 100.),
            ("copyCost", c.copy_cost, 0., 100.),
            ("editCost", c.edit_cost, 0., 100.),
            ("moveCost", c.move_cost, 0., 100.),
            ("maxEnergy", c.max_energy, 1., 10000.),
            ("initialEnergy", c.initial_energy, 0., 10000.),
            ("childEnergy", c.child_energy, 0.01, 10000.),
            ("recycleFraction", c.recycle_fraction, 0., 1.),
            ("mutationRate", c.mutation_rate, 0., 1.),
            ("insertionRate", c.insertion_rate, 0., 1.),
            ("deletionRate", c.deletion_rate, 0., 1.),
        ] {
            bound(x, lo, hi, name)?;
        }
        for (name, x, lo, hi) in [
            ("patches", c.patches, 1, 8192),
            ("maxPopulation", c.max_population, 1, 65536),
            ("maxMemory", c.max_memory, 1, 8388608),
            ("minGenome", c.min_genome, 1, 256),
            ("maxGenome", c.max_genome, 1, 256),
            ("slice", c.slice, 1, 64),
            ("historyLimit", c.history_limit, 0, 10000),
            ("traceLimit", c.trace_limit, 0, 64),
            ("archiveLimit", c.archive_limit, 1, 262144),
            ("lineageLimit", c.lineage_limit, 1, 262144),
        ] {
            if x < lo || x > hi {
                return Err(format!("invalid {name}"));
            }
        }
        if !(1..=1000000).contains(&c.max_age)
            || c.min_genome > c.max_genome
            || c.initial_energy > c.max_energy
            || c.child_energy > c.max_energy / 2.
            || c.max_memory < c.max_genome
            || c.archive_limit < c.max_population
            || c.lineage_limit < c.max_population
            || (c.inoculate && (c.max_genome < 12 || c.min_genome > 12 || c.max_memory < 12))
        {
            return Err("incompatible configuration".into());
        }
        Ok(())
    }
    fn capacity(&self, n: usize) -> usize {
        self.max_genome.min(n + (n / 4).max(1))
    }
}
fn bound(x: f64, lo: f64, hi: f64, name: &str) -> Result<(), String> {
    if !x.is_finite() || x < lo || x > hi {
        Err(format!("invalid {name}"))
    } else {
        Ok(())
    }
}
fn count(x: u64, max: u64, name: &str) -> Result<(), String> {
    if x > max {
        Err(format!("invalid {name}"))
    } else {
        Ok(())
    }
}
fn identity(x: u64, max: u64, name: &str) -> Result<(), String> {
    if x == 0 || x > max {
        Err(format!("invalid {name}"))
    } else {
        Ok(())
    }
}
macro_rules! counters {($name:ident {$($field:ident),*})=>{
 #[derive(Clone,Default,Serialize,Deserialize)] #[serde(rename_all="camelCase",deny_unknown_fields)] struct $name {$( $field:u64),*}
 impl $name {fn values(&self)->Vec<u64>{vec![$(self.$field),*]}}
};}
counters!(Stats {
    births,
    deaths,
    mutations,
    copies,
    instructions,
    failed_allocations,
    reads,
    writes,
    moves
});
counters!(Retention {
    events_dropped,
    genomes_dropped,
    lineages_dropped,
    traces_dropped
});
macro_rules! flows {($($field:ident),*)=>{
 #[derive(Clone,Default,Serialize,Deserialize)] #[serde(rename_all="camelCase",deny_unknown_fields)] struct Flows {$( $field:f64),*}
 impl Flows {fn values(&self)->Vec<f64>{vec![$(self.$field),*]}}
};}
flows!(
    initial_resources,
    initial_energy,
    injected_energy,
    influx_accepted,
    influx_spilled,
    harvested,
    spent_instruction,
    spent_memory,
    spent_allocation,
    spent_copy,
    spent_edit,
    spent_move,
    recycled,
    death_loss,
    child_transferred
);
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Genome {
    id: u64,
    code: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Lineage {
    id: u64,
    parent_id: Option<u64>,
    genome_id: u64,
    founder_id: u64,
    birth_tick: u64,
    births: u64,
    deaths: u64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Child {
    capacity: usize,
    code: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    tick: u64,
    ip: usize,
    opcode: u8,
    op: String,
    energy: f64,
    patch: usize,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Organism {
    id: u64,
    parent_id: Option<u64>,
    lineage: u64,
    genome_id: u64,
    code: Vec<u8>,
    energy: f64,
    patch: usize,
    ip: usize,
    read_head: usize,
    child: Option<Child>,
    age: u64,
    trace: VecDeque<Trace>,
    trace_dropped: u64,
    register: i16,
    head: usize,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Provenance {
    action: String,
    parent_tick: u64,
    label: String,
    organism_id: Option<u64>,
    habitat: String,
}
// Optional event fields retain the exact v2 JSON distinction of absent vs null.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Event {
    seq: u64,
    tick: u64,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lineage: Option<u64>,
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    parent_id: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    genome_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capacity: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    position: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    partner_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    changes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}
fn present_value<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct World {
    version: u8,
    config: Config,
    rng: u32,
    tick: u64,
    organisms: Vec<Organism>,
    genomes: Vec<Genome>,
    lineages: Vec<Lineage>,
    events: VecDeque<Event>,
    next_event_id: u64,
    retention: Retention,
    next_id: u64,
    next_genome_id: u64,
    next_lineage_id: u64,
    patches: Vec<[f64; 2]>,
    stats: Stats,
    flows: Flows,
    flow_compensation: Flows,
    provenance: Option<Provenance>,
    #[serde(skip)]
    memory: usize,
    #[serde(skip)]
    genome_index: HashMap<Vec<u8>, u64>,
    #[serde(skip)]
    lineage_index: HashMap<u64, usize>,
}
#[cfg(test)]
mod unit_tests {
    use super::*;
    #[test]
    fn reproduction_and_kahan_survive_restart() {
        let mut a = World::new(json!({}), 19).unwrap();
        for _ in 0..3 {
            a.step(None).unwrap();
        }
        assert!(a.organisms.iter().any(|o| o.child.is_some()));
        let mut b = World::from_value(a.to_value()).unwrap();
        for _ in 0..100 {
            a.step(None).unwrap();
            b.step(None).unwrap();
        }
        assert!(a.stats.births > 0);
        assert_eq!(a.to_value(), b.to_value());
        assert!(a.resources()["balanceError"].as_f64().unwrap().abs() < 1e-8);
    }
    #[test]
    fn no_copy_is_not_host_cloned() {
        let mut w = World::new(
            json!({"inoculate":false,"historyLimit":0,"traceLimit":0}),
            1,
        )
        .unwrap();
        w.add(vec![1, 3, 7, 8], 0, 40., None);
        w.flows.injected_energy = 40.;
        for _ in 0..1000 {
            w.step(None).unwrap();
        }
        assert_eq!(w.stats.births, 0);
        assert!(w.events.is_empty());
        World::from_value(w.to_value()).unwrap();
    }
}
macro_rules! credit {
    ($s:expr,$field:ident,$amount:expr) => {{
        let amount = $amount;
        let corrected = amount - $s.flow_compensation.$field;
        let sum = $s.flows.$field + corrected;
        $s.flow_compensation.$field = (sum - $s.flows.$field) - corrected;
        $s.flows.$field = sum;
    }};
}
#[derive(Clone, Copy)]
enum Cost {
    Instruction,
    Memory,
    Allocation,
    Copy,
    Edit,
    Move,
}
impl World {
    fn random(&mut self) -> f64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x as f64 / 4294967296.
    }
    fn spend(&mut self, i: usize, amount: f64, category: Cost) {
        let actual = self.organisms[i].energy.min(amount);
        self.organisms[i].energy -= actual;
        match category {
            Cost::Instruction => credit!(self, spent_instruction, actual),
            Cost::Memory => credit!(self, spent_memory, actual),
            Cost::Allocation => credit!(self, spent_allocation, actual),
            Cost::Copy => credit!(self, spent_copy, actual),
            Cost::Edit => credit!(self, spent_edit, actual),
            Cost::Move => credit!(self, spent_move, actual),
        }
    }
    pub fn step(&mut self, mut observer: Option<&mut dyn Observer>) -> Result<(), String> {
        if self.tick >= 1_000_000_000 {
            return Err("finite tick horizon reached".into());
        }
        let room = self.config.max_population as f64
            * (self.config.slice * 4 + self.config.trace_limit + 8) as f64
            + 8.;
        for n in [
            self.next_id,
            self.next_genome_id,
            self.next_lineage_id,
            self.next_event_id,
        ]
        .into_iter()
        .chain(self.stats.values())
        .chain(self.retention.values())
        {
            if n as f64 > 1e15 - room {
                return Err("finite counter horizon reached".into());
            }
        }
        for n in self.flows.values() {
            if n > 1e18 - room * 1000000. {
                return Err("finite flow horizon reached".into());
            }
        }
        self.tick += 1;
        for i in 0..self.patches.len() {
            for ch in 0..2 {
                let added = self
                    .config
                    .influx
                    .min(self.config.resource_cap - self.patches[i][ch]);
                self.patches[i][ch] += added;
                credit!(self, influx_accepted, added);
                credit!(self, influx_spilled, self.config.influx - added);
            }
        }
        let cutoff = self.next_id;
        let mut i = 0;
        while i < self.organisms.len() && self.organisms[i].id < cutoff {
            self.organisms[i].age += 1;
            let memory = self.organisms[i].code.len()
                + self.organisms[i].child.as_ref().map_or(0, |c| c.capacity);
            self.spend(i, self.config.memory_cost * memory as f64, Cost::Memory);
            for _ in 0..self.config.slice {
                if self.organisms[i].energy <= 0. {
                    break;
                }
                self.execute(i, &mut observer);
            }
            if self.organisms[i].energy <= 0. || self.organisms[i].age >= self.config.max_age {
                self.remove(i);
            } else {
                i += 1;
            }
        }
        Ok(())
    }
    fn execute(&mut self, i: usize, observer: &mut Option<&mut dyn Observer>) {
        if self.organisms[i].energy < self.config.instruction_cost {
            self.spend(i, self.organisms[i].energy, Cost::Instruction);
            return;
        }
        let ip = self.organisms[i].ip;
        let op = self.organisms[i].code[ip];
        self.organisms[i].ip = (ip + 1) % self.organisms[i].code.len();
        self.spend(i, self.config.instruction_cost, Cost::Instruction);
        self.stats.instructions += 1;
        if let Some(obs) = observer.as_deref_mut()
            && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                obs.instruction(self.tick, self.organisms[i].patch, op)
            }))
            .is_err()
        {
            *observer = None;
        }
        let o = &mut self.organisms[i];
        o.trace.push_back(Trace {
            tick: self.tick,
            ip,
            opcode: op,
            op: OPS[op as usize].into(),
            energy: o.energy,
            patch: o.patch,
        });
        if o.trace.len() > self.config.trace_limit {
            o.trace.pop_front();
            o.trace_dropped += 1;
            self.retention.traces_dropped += 1;
        }
        match op {
            1 | 2 => {
                let ch = (op - 1) as usize;
                let patch = self.organisms[i].patch;
                let amount = self
                    .config
                    .harvest_amount
                    .min(self.patches[patch][ch])
                    .min(self.config.max_energy - self.organisms[i].energy)
                    .max(0.);
                self.patches[patch][ch] -= amount;
                self.organisms[i].energy += amount;
                credit!(self, harvested, amount);
            }
            3 => {
                let capacity = self.config.capacity(self.organisms[i].code.len());
                let reason = if self.organisms[i].child.is_some() {
                    Some("existing-buffer")
                } else if self.organisms.len() >= self.config.max_population {
                    Some("population")
                } else if self.memory + capacity > self.config.max_memory {
                    Some("memory")
                } else if self.organisms[i].energy < (capacity as f64 * self.config.allocation_cost)
                {
                    Some("energy")
                } else {
                    None
                };
                if let Some(reason) = reason {
                    self.stats.failed_allocations += 1;
                    self.event("allocation-failed",json!({"id":self.organisms[i].id,"lineage":self.organisms[i].lineage,"reason":reason}));
                } else {
                    self.spend(
                        i,
                        capacity as f64 * self.config.allocation_cost,
                        Cost::Allocation,
                    );
                    self.memory += capacity;
                    self.organisms[i].child = Some(Child {
                        capacity,
                        code: vec![],
                    });
                    self.organisms[i].read_head = 0;
                    self.event("allocation",json!({"id":self.organisms[i].id,"lineage":self.organisms[i].lineage,"capacity":capacity}));
                }
            }
            4 | 15 => {
                if self.organisms[i].child.is_some()
                    && self.organisms[i].read_head < self.organisms[i].code.len()
                    && self.organisms[i].energy >= self.config.copy_cost
                {
                    let before = self.stats.mutations;
                    let mut value = if op == 15 {
                        (self.organisms[i].register as i32).rem_euclid(17) as u8
                    } else {
                        self.organisms[i].code[self.organisms[i].read_head]
                    };
                    self.organisms[i].read_head += 1;
                    if self.config.mutation_rate > 0. && self.random() < self.config.mutation_rate {
                        value = (value + 1 + (self.random() * 16.).floor() as u8) % 17;
                        self.stats.mutations += 1;
                    }
                    if self.config.deletion_rate > 0. && self.random() < self.config.deletion_rate {
                        self.stats.mutations += 1;
                    } else {
                        let c = self.organisms[i].child.as_mut().unwrap();
                        if c.code.len() < c.capacity {
                            c.code.push(value);
                        }
                    }
                    if self.config.insertion_rate > 0.
                        && self.random() < self.config.insertion_rate
                        && self.organisms[i].child.as_ref().unwrap().code.len()
                            < self.organisms[i].child.as_ref().unwrap().capacity
                    {
                        let value = (self.random() * 17.).floor() as u8;
                        self.organisms[i].child.as_mut().unwrap().code.push(value);
                        self.stats.mutations += 1;
                    }
                    self.spend(i, self.config.copy_cost, Cost::Copy);
                    self.stats.copies += 1;
                    if self.stats.mutations > before {
                        self.event("mutation",json!({"id":self.organisms[i].id,"lineage":self.organisms[i].lineage,"position":self.organisms[i].read_head-1,"count":self.stats.mutations-before}));
                    }
                }
            }
            5 => {
                if self.organisms[i].child.is_none()
                    || self.organisms[i].read_head >= self.organisms[i].code.len()
                {
                    self.organisms[i].ip =
                        (self.organisms[i].ip + 1) % self.organisms[i].code.len();
                }
            }
            6 => {
                let o = &mut self.organisms[i];
                for k in 1..=o.code.len() {
                    let p = (o.ip + o.code.len() * 2 - 1 - k) % o.code.len();
                    if o.code[p] == 4 || o.code[p] == 15 {
                        o.ip = p;
                        break;
                    }
                }
            }
            7 => {
                let o = &self.organisms[i];
                if let Some(c) = &o.child
                    && o.read_head == o.code.len()
                    && c.code.len() >= self.config.min_genome
                    && o.energy >= self.config.child_energy * 2.
                    && self.organisms.len() < self.config.max_population
                    && self.memory - c.capacity + c.code.len() <= self.config.max_memory
                {
                    let parent = (o.id, o.lineage, o.genome_id);
                    let patch = o.patch;
                    let energy = o.energy / 2.;
                    self.organisms[i].energy -= energy;
                    let child = self.organisms[i].child.take().unwrap();
                    self.memory -= child.capacity;
                    self.add(child.code, patch, energy, Some(parent));
                    credit!(self, child_transferred, energy);
                    self.stats.births += 1;
                }
            }
            8 => self.organisms[i].ip = 0,
            9 => self.organisms[i].register = self.organisms[i].register.wrapping_add(1),
            10 => self.organisms[i].register = self.organisms[i].register.wrapping_sub(1),
            11 => {
                if self.organisms[i].register != 0 {
                    self.organisms[i].ip =
                        (self.organisms[i].ip + 1) % self.organisms[i].code.len();
                }
            }
            12 => {
                if self.organisms[i].energy >= self.config.move_cost {
                    self.spend(i, self.config.move_cost, Cost::Move);
                    let o = &mut self.organisms[i];
                    o.patch = if o.register & 1 != 0 {
                        (o.patch + self.config.patches - 1) % self.config.patches
                    } else {
                        (o.patch + 1) % self.config.patches
                    };
                    self.stats.moves += 1;
                }
            }
            13 => {
                let patch = self.organisms[i].patch;
                let target = self
                    .organisms
                    .iter()
                    .position(|n| n.id != self.organisms[i].id && n.patch == patch);
                if let Some(j) = target {
                    self.organisms[i].register = self.organisms[j].code
                        [self.organisms[i].head % self.organisms[j].code.len()]
                        as i16;
                    self.stats.reads += 1;
                    self.event("read",json!({"id":self.organisms[i].id,"lineage":self.organisms[i].lineage,"partnerId":self.organisms[j].id}));
                }
                if observer.is_some() {
                    let o = &self.organisms[i];
                    let n = target.map(|j| &self.organisms[j]);
                    let event = json!({"tick":self.tick,"patch":o.patch,"sourceId":o.id,"sourceLineage":o.lineage,"sourceGenomeId":o.genome_id,"sourceCode":o.code,"targetId":n.map(|n|n.id),"targetLineage":n.map(|n|n.lineage),"targetGenomeId":n.map(|n|n.genome_id),"targetCode":n.map(|n|&n.code),"value":n.map(|_|o.register),"head":o.head,"success":n.is_some()});
                    if let Some(obs) = observer.as_deref_mut()
                        && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            obs.read(event)
                        }))
                        .is_err()
                    {
                        *observer = None;
                    }
                }
            }
            14 => {
                if self.organisms[i].energy >= self.config.edit_cost {
                    self.spend(i, self.config.edit_cost, Cost::Edit);
                    let o = &mut self.organisms[i];
                    let position = o.head % o.code.len();
                    let before = o.code[position];
                    let after = (o.register as i32).rem_euclid(17) as u8;
                    o.code[position] = after;
                    self.stats.writes += 1;
                    let (id, lineage) = (o.id, o.lineage);
                    self.event("write",json!({"id":id,"lineage":lineage,"position":position,"before":before,"after":after}));
                }
            }
            16 => self.organisms[i].head = (self.organisms[i].head + 1) % self.config.max_genome,
            _ => {}
        }
    }
    fn remove(&mut self, i: usize) {
        let o = self.organisms.remove(i);
        self.event(
            "death",
            json!({"id":o.id,"lineage":o.lineage,"parentId":o.parent_id,"genomeId":o.genome_id}),
        );
        self.retention.traces_dropped += o.trace.len() as u64;
        self.lineages[self.lineage_index[&o.lineage]].deaths += 1;
        self.memory -= o.code.len() + o.child.as_ref().map_or(0, |c| c.capacity);
        let recycled = (o.energy * self.config.recycle_fraction)
            .min(self.config.resource_cap - self.patches[o.patch][0]);
        self.patches[o.patch][0] += recycled;
        credit!(self, recycled, recycled);
        credit!(self, death_loss, o.energy - recycled);
        self.stats.deaths += 1;
    }
    fn resources(&self) -> Value {
        let total = self.patches.iter().fold(0., |n, p| n + p[0] + p[1]);
        let energy = self.organisms.iter().fold(0., |n, o| n + o.energy);
        let (input, dissipated) = self.accounting();
        json!({"patches":self.patches.iter().enumerate().map(|(id,channels)|json!({"id":id,"channels":channels})).collect::<Vec<_>>(),"total":total,"energy":energy,"memory":self.memory,"flows":self.flows,"dissipated":dissipated,"balanceError":input-total-energy-dissipated})
    }
    pub fn observe(&self, kind: &str, params: &Value) -> Result<Value, String> {
        let p = params
            .as_object()
            .ok_or("observation params must be object")?;
        let extra: &[&str] = match kind {
            "summary" | "survey" | "resources" | "population" => &[],
            "compare" => &["snapshot"],
            "lineages" => &["aliveOnly"],
            "trace" | "genome" => &["id"],
            "events" => &["since", "until", "lineage", "id", "type"],
            "diff" => &["a", "b"],
            _ => return Err("unknown observation".into()),
        };
        for k in p.keys() {
            if k != "offset" && k != "limit" && !extra.contains(&k.as_str()) {
                return Err(format!("unknown observation parameter {k}"));
            }
        }
        let num = |k: &str, default: u64, lo: u64, hi: u64| -> Result<u64, String> {
            let x = match p.get(k) {
                Some(x) => x.as_u64().ok_or_else(|| format!("invalid {k}"))?,
                None => default,
            };
            if x < lo || x > hi {
                return Err(format!("invalid {k}"));
            }
            Ok(x)
        };
        for k in ["id", "a", "b", "lineage"] {
            if p.contains_key(k) {
                num(k, 1, 1, 1_000_000_000_000_000)?;
            }
        }
        if p.get("aliveOnly").is_some_and(|x| !x.is_boolean()) {
            return Err("aliveOnly must be boolean".into());
        }
        let offset = num("offset", 0, 0, 1_000_000_000)? as usize;
        let limit = num("limit", if kind == "trace" { 100 } else { 1000 }, 0, 1000)? as usize;
        let page = |items: Vec<Value>| {
            let total = items.len();
            json!({"items":items.into_iter().skip(offset).take(limit).collect::<Vec<_>>(),"total":total,"offset":offset,"limit":limit,"hasMore":offset+limit<total,"retention":self.retention})
        };
        let mut lineage_counts: HashMap<u64, usize> = HashMap::new();
        for o in &self.organisms {
            *lineage_counts.entry(o.lineage).or_default() += 1;
        }
        let row = |l: &Lineage| {
            let mut v = serde_json::to_value(l).unwrap();
            v["population"] = json!(lineage_counts.get(&l.id).copied().unwrap_or(0));
            v["parentRetained"] = json!(
                l.parent_id
                    .is_none_or(|id| self.lineage_index.contains_key(&id))
            );
            v["genomeRetained"] = json!(self.genomes.iter().any(|g| g.id == l.genome_id));
            v
        };
        match kind {
            "summary" => Ok(
                json!({"tick":self.tick,"population":self.organisms.len(),"stats":self.stats,"config":self.config,"resources":self.resources(),"retention":self.retention}),
            ),
            "survey" => {
                let mut s = self.observe("summary", &json!({}))?;
                s["resources"].as_object_mut().unwrap().remove("patches");
                let mut counts: Vec<(String, usize)> = vec![];
                let mut index = HashMap::new();
                let mut births = HashSet::new();
                for o in &self.organisms {
                    let key = o
                        .code
                        .iter()
                        .map(u8::to_string)
                        .collect::<Vec<_>>()
                        .join(",");
                    let i = *index.entry(key.clone()).or_insert_with(|| {
                        counts.push((key, 0));
                        counts.len() - 1
                    });
                    counts[i].1 += 1;
                    births.insert(o.genome_id);
                }
                let sequence_count = counts.len();
                counts.sort_by_key(|a| std::cmp::Reverse(a.1));
                let mut lineages: Vec<_> = self
                    .lineages
                    .iter()
                    .filter(|l| lineage_counts.contains_key(&l.id))
                    .collect();
                lineages.sort_by_key(|l| (std::cmp::Reverse(lineage_counts[&l.id]), l.id));
                s["liveBirthGenotypes"] = json!(births.len());
                s["liveCurrentSequences"] = json!(sequence_count);
                s["liveLineageCount"] = json!(lineage_counts.len());
                s["topCurrentSequences"] = json!(counts.into_iter().take(5).collect::<Vec<_>>());
                s["topLineages"] = json!(lineages.into_iter().take(5).map(row).collect::<Vec<_>>());
                Ok(s)
            }
            "resources" => Ok(self.resources()),
            "population" => Ok(page(
                self.organisms
                    .iter()
                    .map(|o| serde_json::to_value(o).unwrap())
                    .collect(),
            )),
            "lineages" => Ok(page(
                self.lineages
                    .iter()
                    .filter(|l| {
                        p.get("aliveOnly") != Some(&Value::Bool(true))
                            || lineage_counts.contains_key(&l.id)
                    })
                    .map(row)
                    .collect(),
            )),
            "trace" => {
                let id = p.get("id").and_then(Value::as_u64);
                let o = self.organisms.iter().find(|o| Some(o.id) == id);
                let mut v = page(o.map_or_else(Vec::new, |o| {
                    o.trace
                        .iter()
                        .map(|t| serde_json::to_value(t).unwrap())
                        .collect()
                }));
                v["id"] = json!(id);
                v["dropped"] = json!(o.map(|o| o.trace_dropped));
                v["missing"] = json!(o.is_none());
                Ok(v)
            }
            "events" => {
                let since = num("since", 0, 0, 1_000_000_000)?;
                let until = num("until", 1_000_000_000, 0, 1_000_000_000)?;
                if p.get("type")
                    .is_some_and(|v| v.as_str().is_none_or(|s| s.len() > 40))
                {
                    return Err("event type".into());
                }
                let id = p.get("id").and_then(Value::as_u64);
                let lineage = p.get("lineage").and_then(Value::as_u64);
                let typ = p.get("type").and_then(Value::as_str);
                let mut v = page(
                    self.events
                        .iter()
                        .filter(|e| {
                            e.tick >= since
                                && e.tick <= until
                                && typ.is_none_or(|t| e.kind == t)
                                && id.is_none_or(|id| e.id == Some(id))
                                && lineage.is_none_or(|l| e.lineage == Some(l))
                        })
                        .map(|e| serde_json::to_value(e).unwrap())
                        .collect(),
                );
                v["firstRetainedSeq"] =
                    json!(self.events.front().map_or(self.next_event_id, |e| e.seq));
                Ok(v)
            }
            "genome" => {
                let id = p.get("id").and_then(Value::as_u64);
                Ok(self.genomes.iter().find(|g|Some(g.id)==id).map_or(Value::Null,|g|json!({"id":g.id,"code":g.code,"disassembly":g.code.iter().enumerate().map(|(i,&op)|format!("{i}: {}",OPS[op as usize])).collect::<Vec<_>>()})))
            }
            "diff" => {
                let a = p.get("a").and_then(Value::as_u64);
                let b = p.get("b").and_then(Value::as_u64);
                let ga = self.genomes.iter().find(|g| Some(g.id) == a);
                let gb = self.genomes.iter().find(|g| Some(g.id) == b);
                if let (Some(ga), Some(gb)) = (ga, gb) {
                    let changes = (0..ga.code.len().max(gb.code.len()))
                        .filter(|&i| ga.code.get(i) != gb.code.get(i))
                        .map(|i| json!({"index":i,"a":ga.code.get(i),"b":gb.code.get(i)}))
                        .collect::<Vec<_>>();
                    Ok(json!({"a":a,"b":b,"changes":changes}))
                } else {
                    Ok(json!({"a":a,"b":b,"missing":true,"changes":[]}))
                }
            }
            "compare" => {
                let other = Self::from_value(p.get("snapshot").ok_or("missing snapshot")?.clone())?;
                let a = self.observe("summary", &json!({}))?;
                let b = other.observe("summary", &json!({}))?;
                let mut stats = json!({});
                for (k, v) in a["stats"].as_object().unwrap() {
                    stats[k] =
                        json!(v.as_u64().unwrap() as i64 - b["stats"][k].as_u64().unwrap() as i64);
                }
                Ok(
                    json!({"equal":self.to_value()==other.to_value(),"tickDelta":self.tick as i64-other.tick as i64,"populationDelta":self.organisms.len()as i64-other.organisms.len()as i64,"energyDelta":a["resources"]["energy"].as_f64().unwrap()-b["resources"]["energy"].as_f64().unwrap(),"resourceDelta":a["resources"]["total"].as_f64().unwrap()-b["resources"]["total"].as_f64().unwrap(),"stats":stats}),
                )
            }
            _ => Err("unknown observation".into()),
        }
    }
}
impl World {
    pub fn new(config: Value, seed: u32) -> Result<Self, String> {
        let c = Config::parse(config, true)?;
        let mut w = Self {
            version: 2,
            patches: vec![[c.resource_cap, c.resource_cap]; c.patches],
            flows: Flows {
                initial_resources: c.patches as f64 * c.resource_cap * 2.,
                initial_energy: if c.inoculate { c.initial_energy } else { 0. },
                ..Flows::default()
            },
            config: c,
            rng: seed.max(1),
            tick: 0,
            organisms: vec![],
            genomes: vec![],
            lineages: vec![],
            events: VecDeque::new(),
            next_event_id: 1,
            retention: Retention::default(),
            next_id: 1,
            next_genome_id: 1,
            next_lineage_id: 1,
            stats: Stats::default(),
            flow_compensation: Flows::default(),
            provenance: None,
            memory: 0,
            genome_index: HashMap::new(),
            lineage_index: HashMap::new(),
        };
        if w.config.inoculate {
            w.add(ANCESTOR.to_vec(), 0, w.config.initial_energy, None);
        }
        Ok(w)
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("validated finite world")
    }
    fn preflight(snapshot: &Value) -> Result<(), String> {
        fn required(v: &Value, keys: &str) -> Result<(), String> {
            let o = v.as_object().ok_or("expected object")?;
            for key in keys.split_whitespace() {
                if !o.contains_key(key) {
                    return Err(format!("missing {key}"));
                }
            }
            Ok(())
        }
        required(
            snapshot,
            "version config rng tick organisms genomes lineages events nextEventId retention nextId nextGenomeId nextLineageId patches stats flows flowCompensation provenance",
        )?;
        for o in snapshot["organisms"].as_array().ok_or("organisms")? {
            required(
                o,
                "id parentId lineage genomeId code energy patch ip readHead child age trace traceDropped register head",
            )?;
        }
        for l in snapshot["lineages"].as_array().ok_or("lineages")? {
            required(l, "id parentId genomeId founderId birthTick births deaths")?;
        }
        if !snapshot["provenance"].is_null() {
            required(
                &snapshot["provenance"],
                "action parentTick label organismId habitat",
            )?;
        }
        for e in snapshot["events"].as_array().ok_or("events")? {
            required(e, "seq tick type")?;
            for (k, v) in e.as_object().unwrap() {
                if k != "parentId" && v.is_null() {
                    return Err(format!("invalid event {k}"));
                }
            }
        }
        Ok(())
    }
    pub fn census(&self) -> Value {
        json!({"tick":self.tick,"config":{"patches":self.config.patches},"patches":self.patches,"organisms":self.organisms.iter().map(|o|json!({"id":o.id,"parentId":o.parent_id,"lineage":o.lineage,"genomeId":o.genome_id,"code":o.code,"energy":o.energy,"patch":o.patch,"register":o.register})).collect::<Vec<_>>()})
    }
    pub fn from_value(snapshot: Value) -> Result<Self, String> {
        // Bound arrays before walking or allocating a second copy of state.
        let obj = snapshot.as_object().ok_or("snapshot must be object")?;
        let cfg = obj
            .get("config")
            .and_then(Value::as_object)
            .ok_or("config must be object")?;
        if cfg.len() > 64
            || cfg.iter().any(|(k, v)| {
                if k == "inoculate" {
                    !v.is_boolean()
                } else {
                    !v.is_number()
                }
            })
        {
            return Err("invalid config scalar fields".into());
        }
        let c = Config::parse(obj.get("config").ok_or("missing config")?.clone(), false)?;
        for (k, max) in [
            ("organisms", c.max_population),
            ("genomes", c.archive_limit),
            ("lineages", c.lineage_limit),
            ("events", c.history_limit),
            ("patches", c.patches),
        ] {
            let a = obj
                .get(k)
                .and_then(Value::as_array)
                .ok_or_else(|| format!("missing array {k}"))?;
            if a.len() > max {
                return Err(format!("{k} array bound"));
            }
        }
        for o in snapshot["organisms"].as_array().unwrap() {
            for (k, max) in [("code", c.max_genome), ("trace", c.trace_limit)] {
                if o[k].as_array().ok_or("organism array")?.len() > max {
                    return Err("organism array bound".into());
                }
            }
            if !o["child"].is_null()
                && o["child"]["code"].as_array().ok_or("child code")?.len() > c.max_genome
            {
                return Err("child array bound".into());
            }
        }
        for g in snapshot["genomes"].as_array().unwrap() {
            if g["code"].as_array().ok_or("genome code")?.len() > c.max_genome {
                return Err("genome array bound".into());
            }
        }
        Self::preflight(&snapshot)?;
        let mut snapshot = snapshot;
        // Canonicalize integral JSON exponents (e.g. 2e0) without walking unknown subtrees.
        normalize_members(&mut snapshot);
        for key in ["config", "stats", "retention", "provenance"] {
            normalize_members(&mut snapshot[key]);
        }
        for key in ["organisms", "genomes", "lineages", "events"] {
            for row in snapshot[key].as_array_mut().unwrap() {
                normalize_members(row);
                if key == "organisms" || key == "genomes" {
                    normalize_members(&mut row["code"]);
                }
                if key == "organisms" {
                    if !row["child"].is_null() {
                        normalize_members(&mut row["child"]);
                        normalize_members(&mut row["child"]["code"]);
                    }
                    for trace in row["trace"].as_array_mut().unwrap() {
                        normalize_members(trace);
                    }
                }
                if key == "events"
                    && let Some(changes) = row.get_mut("changes")
                {
                    normalize_members(changes);
                }
            }
        }
        let mut w: Self = serde_json::from_value(snapshot).map_err(|e| format!("snapshot: {e}"))?;
        w.validate()?;
        w.rebuild();
        Ok(w)
    }
    fn rebuild(&mut self) {
        self.memory = self
            .organisms
            .iter()
            .map(|o| o.code.len() + o.child.as_ref().map_or(0, |c| c.capacity))
            .sum();
        self.genome_index = self
            .genomes
            .iter()
            .map(|g| (g.code.clone(), g.id))
            .collect();
        self.lineage_index = self
            .lineages
            .iter()
            .enumerate()
            .map(|(i, l)| (l.id, i))
            .collect();
    }
    fn validate(&self) -> Result<(), String> {
        if self.version != 2 {
            return Err("snapshot version 2 required".into());
        }
        self.config.validate()?;
        let c = &self.config;
        identity(self.rng as u64, u32::MAX as u64, "rng")?;
        count(self.tick, 1_000_000_000, "tick")?;
        for x in [
            self.next_id,
            self.next_genome_id,
            self.next_lineage_id,
            self.next_event_id,
        ] {
            identity(x, 1_000_000_000_000_000, "next identity")?;
        }
        for x in self
            .stats
            .values()
            .into_iter()
            .chain(self.retention.values())
        {
            count(x, 1_000_000_000_000_000, "counter")?;
        }
        for x in self.flows.values() {
            bound(x, 0., 1e18, "flow")?;
        }
        for x in self.flow_compensation.values() {
            bound(x, -1000., 1000., "compensation")?;
        }
        if self.patches.len() != c.patches {
            return Err("patch count".into());
        }
        for p in &self.patches {
            for &x in p {
                bound(x, 0., c.resource_cap, "resource")?;
            }
        }
        let mut gs = HashMap::new();
        let mut seqs = HashSet::new();
        for g in &self.genomes {
            identity(g.id, self.next_genome_id - 1, "genome id")?;
            self.code(&g.code, false)?;
            if gs.insert(g.id, g).is_some() || !seqs.insert(&g.code) {
                return Err("duplicate genome".into());
            }
        }
        let mut ls = HashMap::new();
        for l in &self.lineages {
            identity(l.id, self.next_lineage_id - 1, "lineage id")?;
            if let Some(p) = l.parent_id {
                identity(p, l.id - 1, "lineage parent")?;
            }
            identity(l.genome_id, self.next_genome_id - 1, "lineage genome")?;
            identity(l.founder_id, self.next_id - 1, "founder")?;
            count(l.birth_tick, self.tick, "birth tick")?;
            count(l.births, self.next_id - 1, "births")?;
            count(l.deaths, l.births, "deaths")?;
            if ls.insert(l.id, l).is_some() {
                return Err("duplicate lineage".into());
            }
        }
        let mut ids = HashSet::new();
        let mut memory = 0;
        for o in &self.organisms {
            identity(o.id, self.next_id - 1, "organism id")?;
            if !ids.insert(o.id) {
                return Err("duplicate organism".into());
            }
            if let Some(p) = o.parent_id {
                identity(p, o.id - 1, "parent")?;
            }
            let g = gs.get(&o.genome_id).ok_or("dangling genome")?;
            let l = ls.get(&o.lineage).ok_or("dangling lineage")?;
            if l.genome_id != o.genome_id || g.code.len() != o.code.len() {
                return Err("birth identity mismatch".into());
            }
            self.code(&o.code, false)?;
            bound(o.energy, 0., c.max_energy, "energy")?;
            if o.patch >= c.patches
                || o.ip >= o.code.len()
                || o.read_head > o.code.len()
                || o.age > 1000000
                || o.head >= c.max_genome
                || o.trace.len() > c.trace_limit
            {
                return Err("organism bounds".into());
            }
            count(
                o.trace_dropped,
                self.retention.traces_dropped,
                "trace dropped",
            )?;
            memory += o.code.len();
            if let Some(child) = &o.child {
                if child.capacity != c.capacity(o.code.len())
                    || child.code.len() > child.capacity
                    || child.code.len() > 2 * o.read_head
                {
                    return Err("invalid copy progress or reservation".into());
                }
                self.code(&child.code, true)?;
                memory += child.capacity;
            }
            for t in &o.trace {
                count(t.tick, self.tick, "trace tick")?;
                if t.ip >= o.code.len()
                    || t.opcode >= 17
                    || t.op != OPS[t.opcode as usize]
                    || t.patch >= c.patches
                {
                    return Err("invalid trace".into());
                }
                bound(t.energy, 0., c.max_energy, "trace energy")?;
            }
        }
        if memory > c.max_memory {
            return Err("memory capacity".into());
        }
        let mut last = 0;
        for e in &self.events {
            identity(e.seq, self.next_event_id - 1, "event seq")?;
            if e.seq <= last {
                return Err("event order".into());
            }
            last = e.seq;
            count(e.tick, self.tick, "event tick")?;
            if e.kind.len() > 40 {
                return Err("event type".into());
            }
            for (x, max) in [
                (e.id, self.next_id - 1),
                (e.lineage, self.next_lineage_id - 1),
                (e.genome_id, self.next_genome_id - 1),
                (e.partner_id, self.next_id - 1),
            ] {
                if let Some(x) = x {
                    identity(x, max, "event identity")?;
                }
            }
            if let Some(p) = &e.parent_id
                && !p.is_null()
            {
                identity(
                    p.as_u64().ok_or("event parent")?,
                    self.next_id - 1,
                    "event parent",
                )?;
            }
            if let Some(changes) = &e.changes {
                let obj = changes.as_object().ok_or("event changes object")?;
                let allowed: &[&str] = if e.action.as_deref() == Some("expand") {
                    &[
                        "patches",
                        "maxPopulation",
                        "maxMemory",
                        "archiveLimit",
                        "lineageLimit",
                    ]
                } else {
                    &[
                        "influx",
                        "harvestAmount",
                        "instructionCost",
                        "memoryCost",
                        "allocationCost",
                        "copyCost",
                        "editCost",
                        "moveCost",
                        "childEnergy",
                        "recycleFraction",
                        "mutationRate",
                        "insertionRate",
                        "deletionRate",
                        "maxAge",
                        "slice",
                    ]
                };
                let mut cfg = serde_json::to_value(c).unwrap();
                for (k, v) in obj {
                    if !allowed.contains(&k.as_str()) {
                        return Err("unknown event config change".into());
                    }
                    if !v.is_number() {
                        return Err("event config values must be numeric".into());
                    }
                    cfg[k] = v.clone();
                }
                Config::parse(cfg, false)?;
            }
            if e.capacity.is_some_and(|x| x == 0 || x > c.max_genome)
                || e.position.is_some_and(|x| x >= c.max_genome)
                || e.count.is_some_and(|x| x > 3)
                || e.before.is_some_and(|x| x >= 17)
                || e.after.is_some_and(|x| x >= 17)
                || e.action.as_ref().is_some_and(|s| s.len() > 20)
                || e.label.as_ref().is_some_and(|s| s.len() > 100)
                || e.reason.as_ref().is_some_and(|s| s.len() > 40)
            {
                return Err("event bounds".into());
            }
        }
        if self.next_event_id != self.retention.events_dropped + self.events.len() as u64 + 1 {
            return Err("event retention mismatch".into());
        }
        if let Some(p) = &self.provenance {
            if !["branch", "isolate"].contains(&p.action.as_str())
                || !["continued", "fresh"].contains(&p.habitat.as_str())
                || p.label.len() > 100
            {
                return Err("provenance".into());
            }
            count(p.parent_tick, 1_000_000_000, "parent tick")?;
            if let Some(id) = p.organism_id {
                identity(id, 1_000_000_000_000_000, "provenance organism")?;
            }
        }
        let (input, dissipated) = self.accounting();
        let remaining = self.patches.iter().fold(0., |n, p| n + p[0] + p[1])
            + self.organisms.iter().fold(0., |n, o| n + o.energy);
        if (input - remaining - dissipated).abs() > 1e-7 * input.max(1.) {
            return Err("energy ledger mismatch".into());
        }
        Ok(())
    }
    fn code(&self, code: &[u8], empty: bool) -> Result<(), String> {
        if code.len() > self.config.max_genome
            || (!empty && code.len() < self.config.min_genome)
            || code.iter().any(|&op| op >= 17)
        {
            Err("invalid code".into())
        } else {
            Ok(())
        }
    }
    fn accounting(&self) -> (f64, f64) {
        let f = &self.flows;
        (
            f.initial_resources + f.initial_energy + f.injected_energy + f.influx_accepted,
            f.spent_instruction
                + f.spent_memory
                + f.spent_allocation
                + f.spent_copy
                + f.spent_edit
                + f.spent_move
                + f.death_loss,
        )
    }
    fn event(&mut self, kind: &str, data: Value) {
        let mut v = data;
        v["seq"] = json!(self.next_event_id);
        v["tick"] = json!(self.tick);
        v["type"] = json!(kind);
        self.next_event_id += 1;
        let mut e: Event = serde_json::from_value(v).expect("internal event");
        // serde Option<Value> otherwise collapses explicit JSON null into absent.
        if matches!(kind, "inoculation" | "birth" | "death") && e.parent_id.is_none() {
            e.parent_id = Some(Value::Null);
        }
        self.events.push_back(e);
        if self.events.len() > self.config.history_limit {
            self.events.pop_front();
            self.retention.events_dropped += 1;
        }
    }
    fn add(&mut self, code: Vec<u8>, patch: usize, energy: f64, parent: Option<(u64, u64, u64)>) {
        let gid = if let Some(&id) = self.genome_index.get(&code) {
            id
        } else {
            let id = self.next_genome_id;
            self.next_genome_id += 1;
            self.genome_index.insert(code.clone(), id);
            self.genomes.push(Genome {
                id,
                code: code.clone(),
            });
            id
        };
        let id = self.next_id;
        self.next_id += 1;
        let lineage = if let Some((_, lineage, pg)) = parent {
            if pg == gid {
                lineage
            } else {
                let l = self.next_lineage_id;
                self.next_lineage_id += 1;
                l
            }
        } else {
            let l = self.next_lineage_id;
            self.next_lineage_id += 1;
            l
        };
        if !self.lineage_index.contains_key(&lineage) {
            self.lineage_index.insert(lineage, self.lineages.len());
            self.lineages.push(Lineage {
                id: lineage,
                parent_id: parent.map(|p| p.1),
                genome_id: gid,
                founder_id: id,
                birth_tick: self.tick,
                births: 0,
                deaths: 0,
            });
        }
        self.lineages[self.lineage_index[&lineage]].births += 1;
        self.memory += code.len();
        let parent_id = parent.map(|p| p.0);
        self.organisms.push(Organism {
            id,
            parent_id,
            lineage,
            genome_id: gid,
            code,
            energy,
            patch,
            ip: 0,
            read_head: 0,
            child: None,
            age: 0,
            trace: VecDeque::new(),
            trace_dropped: 0,
            register: 0,
            head: 0,
        });
        self.trim();
        self.event(
            if parent.is_some() {
                "birth"
            } else {
                "inoculation"
            },
            json!({"id":id,"lineage":lineage,"parentId":parent_id,"genomeId":gid}),
        );
    }
    fn trim(&mut self) {
        if self.genomes.len() > self.config.archive_limit {
            let pinned: HashSet<_> = self.organisms.iter().map(|o| o.genome_id).collect();
            while self.genomes.len() > self.config.archive_limit {
                let i = self
                    .genomes
                    .iter()
                    .position(|g| !pinned.contains(&g.id))
                    .expect("archive invariant");
                let g = self.genomes.remove(i);
                self.genome_index.remove(&g.code);
                self.retention.genomes_dropped += 1;
            }
        }
        if self.lineages.len() > self.config.lineage_limit {
            let pinned: HashSet<_> = self.organisms.iter().map(|o| o.lineage).collect();
            while self.lineages.len() > self.config.lineage_limit {
                let i = self
                    .lineages
                    .iter()
                    .position(|l| !pinned.contains(&l.id))
                    .expect("lineage invariant");
                self.lineages.remove(i);
                self.retention.lineages_dropped += 1;
            }
            self.lineage_index = self
                .lineages
                .iter()
                .enumerate()
                .map(|(i, l)| (l.id, i))
                .collect();
        }
    }
}
