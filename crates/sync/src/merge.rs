//! Last-writer-wins per record. An incoming op is applied only if its timestamp is newer than the
//! one the record already has (a deletion counts like any other write), so applying the same ops
//! in any order, any number of times, ends in the same state on every device.

use std::collections::HashMap;

use crate::{Entity, Hlc, Op};

/// Where the integration keeps the timestamp of the last write applied to each record, deletions
/// included (a tombstone keeps its timestamp until compaction).
pub trait VersionIndex {
    fn version(&self, entity: Entity, id: &str) -> Option<Hlc>;
}

impl VersionIndex for HashMap<(Entity, String), Hlc> {
    fn version(&self, entity: Entity, id: &str) -> Option<Hlc> {
        self.get(&(entity, id.to_string())).cloned()
    }
}

/// The ops that must be applied, at most one per record (the newest), in timestamp order.
pub fn winners(incoming: impl IntoIterator<Item = Op>, index: &impl VersionIndex) -> Vec<Op> {
    let mut best: HashMap<(Entity, String), Op> = HashMap::new();
    for op in incoming {
        let key = (op.entity, op.id.clone());
        match best.get(&key) {
            Some(cur) if cur.hlc >= op.hlc => {}
            _ => {
                best.insert(key, op);
            }
        }
    }
    let mut out: Vec<Op> = best
        .into_values()
        .filter(|op| index.version(op.entity, &op.id).is_none_or(|v| op.hlc > v))
        .collect();
    out.sort_by(|a, b| a.hlc.cmp(&b.hlc));
    out
}

/// In-memory replica, used by the tests and as the reference behaviour for the store.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Replica {
    pub versions: HashMap<(Entity, String), Hlc>,
    pub records: HashMap<(Entity, String), serde_json::Value>,
}

impl Replica {
    pub fn apply(&mut self, ops: impl IntoIterator<Item = Op>) {
        for op in winners(ops, &self.versions) {
            let key = (op.entity, op.id);
            self.versions.insert(key.clone(), op.hlc);
            match op.data {
                Some(v) => self.records.insert(key, v),
                None => self.records.remove(&key),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn h(ms: u64, device: &str) -> Hlc {
        Hlc {
            ms,
            counter: 0,
            device: device.into(),
        }
    }

    #[test]
    fn newest_write_wins_and_old_writes_are_ignored() {
        let mut r = Replica::default();
        r.apply([Op::put(
            Entity::Wallet,
            "w1",
            h(2, "a"),
            json!({"name": "new"}),
        )]);
        r.apply([Op::put(
            Entity::Wallet,
            "w1",
            h(1, "b"),
            json!({"name": "old"}),
        )]);
        assert_eq!(
            r.records[&(Entity::Wallet, "w1".into())],
            json!({"name": "new"})
        );
    }

    #[test]
    fn a_newer_delete_removes_and_an_older_put_does_not_resurrect() {
        let mut r = Replica::default();
        r.apply([Op::put(Entity::Transaction, "t", h(1, "a"), json!(1))]);
        r.apply([Op::delete(Entity::Transaction, "t", h(3, "b"))]);
        r.apply([Op::put(Entity::Transaction, "t", h(2, "a"), json!(2))]);
        assert!(r.records.is_empty());
        r.apply([Op::put(Entity::Transaction, "t", h(4, "a"), json!(4))]);
        assert_eq!(r.records[&(Entity::Transaction, "t".into())], json!(4));
    }

    #[test]
    fn same_id_in_different_entities_does_not_collide() {
        let mut r = Replica::default();
        r.apply([
            Op::put(Entity::Wallet, "x", h(1, "a"), json!("w")),
            Op::put(Entity::Asset, "x", h(1, "a"), json!("a")),
        ]);
        assert_eq!(r.records.len(), 2);
    }

    #[test]
    fn winners_keeps_one_op_per_record_in_time_order() {
        let ops = vec![
            Op::put(Entity::Wallet, "w", h(5, "a"), json!(5)),
            Op::put(Entity::Wallet, "w", h(7, "b"), json!(7)),
            Op::put(Entity::Asset, "s", h(6, "a"), json!(6)),
        ];
        let w = winners(ops, &HashMap::new());
        assert_eq!(w.iter().map(|o| o.hlc.ms).collect::<Vec<_>>(), vec![6, 7]);
    }

    fn op_strategy() -> impl Strategy<Value = Op> {
        (
            0..3usize,
            0..4usize,
            0..20u64,
            0..3usize,
            proptest::option::of(0..100i32),
        )
            .prop_map(|(e, id, ms, dev, val)| {
                let entity = [Entity::Wallet, Entity::Asset, Entity::Setting][e];
                let hlc = h(ms, ["a", "b", "c"][dev]);
                match val {
                    Some(v) => Op::put(entity, format!("r{id}"), hlc, json!(v)),
                    None => Op::delete(entity, format!("r{id}"), hlc),
                }
            })
    }

    proptest! {
        // Two devices that receive the same ops, in different orders and in different chunks,
        // end in the same state.
        #[test]
        fn replicas_converge_whatever_the_order(
            ops in proptest::collection::vec(op_strategy(), 0..40),
            seed in any::<u64>(),
            split in 0..40usize,
        ) {
            // Same stamp on two different payloads cannot happen in real use (one device issues
            // each stamp once); keep the first, as a device would.
            let mut seen = std::collections::HashSet::new();
            let ops: Vec<Op> = ops.into_iter().filter(|o| seen.insert((o.entity, o.id.clone(), o.hlc.clone()))).collect();

            let mut a = Replica::default();
            a.apply(ops.clone());

            let mut shuffled = ops.clone();
            let mut s = seed;
            for i in (1..shuffled.len()).rev() {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                shuffled.swap(i, (s >> 33) as usize % (i + 1));
            }
            let cut = split.min(shuffled.len());
            let mut b = Replica::default();
            b.apply(shuffled[cut..].to_vec());
            b.apply(shuffled[..cut].to_vec());
            b.apply(ops.clone()); // receiving everything again changes nothing

            prop_assert_eq!(a.records, b.records);
        }
    }
}
