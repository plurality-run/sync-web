use super::*;

#[derive(Clone)]
pub struct MemoryPersistor {
    pub(super) roots: Arc<RwLock<HashMap<Word, (Word, bool)>>>,
    pub(super) branches: Arc<RwLock<HashMap<Word, (Word, Word, Word)>>>,
    pub(super) leaves: Arc<RwLock<HashMap<Word, Vec<u8>>>>,
    pub(super) stumps: Arc<RwLock<HashMap<Word, Word>>>,
    pub(super) references: Arc<RwLock<HashMap<Word, usize>>>,
    maximum_leaf_bytes: Option<usize>,
    #[cfg(feature = "wasm-kernel")]
    imported: Arc<RwLock<HashSet<Word>>>,
}

impl MemoryPersistor {
    pub fn new() -> Self {
        Self {
            roots: Arc::new(RwLock::new(HashMap::new())),
            branches: Arc::new(RwLock::new(HashMap::new())),
            leaves: Arc::new(RwLock::new(HashMap::new())),
            stumps: Arc::new(RwLock::new(HashMap::new())),
            references: Arc::new(RwLock::new(HashMap::new())),
            maximum_leaf_bytes: None,
            #[cfg(feature = "wasm-kernel")]
            imported: Arc::new(RwLock::new(HashSet::new())),
        }
    }

    pub(crate) fn isolated(maximum_leaf_bytes: usize) -> Self {
        Self {
            maximum_leaf_bytes: Some(maximum_leaf_bytes),
            ..Self::new()
        }
    }

    fn check_leaf_length(&self, length: usize) -> Result<(), PersistorAccessError> {
        match self.maximum_leaf_bytes {
            Some(maximum) if length > maximum => {
                Err(PersistorAccessError("Leaf size exceeds maximum".into()))
            }
            Some(_) => Ok(()),
            None => check_leaf_length(length),
        }
    }

    #[cfg(feature = "wasm-kernel")]
    pub(crate) fn mark_imported(&self, word: Word) {
        self.imported
            .write()
            .expect("Failed to lock imports")
            .insert(word);
    }

    #[cfg(feature = "wasm-kernel")]
    pub(crate) fn encode_graph(&self, root: Word) -> Vec<u8> {
        let mut encoded = Vec::new();
        let imported = self.imported.read().expect("Failed to lock imports");
        let branches = self.branches.read().expect("Failed to lock branches");
        let leaves = self.leaves.read().expect("Failed to lock leaves");
        let stumps = self.stumps.read().expect("Failed to lock stumps");
        let mut pending = vec![root];
        let mut seen = HashSet::new();
        while let Some(word) = pending.pop() {
            if word == [0; SIZE] || !seen.insert(word) || imported.contains(&word) {
                continue;
            }
            use crate::graph_codec::{Node, encode};
            if let Some(&(left, right, digest)) = branches.get(&word) {
                encode(&mut encoded, word, Node::Branch(left, right, digest));
                pending.push(right);
                pending.push(left);
            } else if let Some(content) = leaves.get(&word) {
                encode(&mut encoded, word, Node::Leaf(content));
            } else if let Some(&digest) = stumps.get(&word) {
                encode(&mut encoded, word, Node::Stump(digest));
            }
        }
        encoded
    }

    fn reference_increment(&self, node: Word) {
        let mut references = self.references.write().expect("Failed to lock references");
        match references.get(&node) {
            Some(count) => {
                let count_ = *count;
                references.insert(node, count_ + 1);
            }
            None => {
                references.insert(node, 1);
            }
        };
    }

    fn reference_decrement(&self, node: Word) {
        let mut references = self.references.write().expect("Failed to lock references");
        match references.get(&node) {
            Some(count_old) => {
                let count_new = *count_old - 1;
                if count_new > 0 {
                    references.insert(node, count_new);
                } else {
                    references.remove(&node);
                    let mut branches = self.branches.write().expect("Failed to lock branches");
                    if let Some((left, right, _)) = branches.get(&node) {
                        let left_ = *left;
                        let right_ = *right;
                        branches.remove(&node);
                        drop(references);
                        drop(branches);
                        self.reference_decrement(left_);
                        self.reference_decrement(right_);
                    } else {
                        let mut leaves = self.leaves.write().expect("Failed to lock leaves");
                        let mut stumps = self.stumps.write().expect("Failed to lock stumps");
                        if let Some(_) = leaves.get(&node) {
                            leaves.remove(&node);
                        } else if let Some(_) = stumps.get(&node) {
                            stumps.remove(&node);
                        }
                    }
                }
            }
            None => {}
        };
    }

    fn merged_branch(
        &self,
        node: Word,
        plan: &MergePlan,
    ) -> Result<Option<(Word, Word, Word)>, PersistorAccessError> {
        if let Some(branch) = plan.branches.get(&node) {
            return Ok(Some(*branch));
        }

        match self
            .branches
            .read()
            .expect("Failed to lock branches")
            .get(&node)
        {
            Some((left, right, digest)) => Ok(Some((*left, *right, *digest))),
            None => Ok(None),
        }
    }

    fn base_refcount(&self, node: Word) -> isize {
        self.references
            .read()
            .expect("Failed to lock references")
            .get(&node)
            .copied()
            .unwrap_or(0) as isize
    }

    fn merge_collect(
        &self,
        source: &dyn Persistor,
        node: Word,
        plan: &mut MergePlan,
        seen: &mut HashSet<Word>,
    ) -> Result<(), PersistorAccessError> {
        if node == [0 as u8; SIZE] || !seen.insert(node) {
            return Ok(());
        }

        if plan.branches.contains_key(&node)
            || plan.leaves.contains_key(&node)
            || plan.stumps.contains_key(&node)
        {
            return Ok(());
        }

        if self
            .leaves
            .read()
            .expect("Failed to lock leaves")
            .contains_key(&node)
            || self
                .stumps
                .read()
                .expect("Failed to lock stumps")
                .contains_key(&node)
            || self
                .branches
                .read()
                .expect("Failed to lock branches")
                .contains_key(&node)
        {
            return Ok(());
        }

        if let Ok(content) = source.leaf_get(node) {
            plan.leaves.insert(node, content);
            return Ok(());
        }

        if let Ok(digest) = source.stump_get(node) {
            plan.stumps.insert(node, digest);
            return Ok(());
        }

        if let Ok((left, right, digest)) = source.branch_get(node) {
            self.merge_collect(source, left, plan, seen)?;
            self.merge_collect(source, right, plan, seen)?;
            plan.branches.insert(node, (left, right, digest));
            plan.delta_add(left, 1);
            plan.delta_add(right, 1);
            return Ok(());
        }

        Err(PersistorAccessError(format!(
            "Cannot materialize referenced node {:?}",
            node
        )))
    }

    fn release_plan(&self, node: Word, plan: &mut MergePlan) -> Result<(), PersistorAccessError> {
        if node == [0 as u8; SIZE] {
            return Ok(());
        }

        let effective = self.base_refcount(node) + plan.deltas.get(&node).copied().unwrap_or(0);
        if effective <= 0 {
            return Ok(());
        }

        plan.delta_add(node, -1);

        if effective == 1 {
            if !plan.deletes.insert(node) {
                return Ok(());
            }

            if let Some((left, right, _)) = self.merged_branch(node, plan)? {
                self.release_plan(left, plan)?;
                self.release_plan(right, plan)?;
            }
        }

        Ok(())
    }

    #[cfg(not(feature = "wasm-kernel"))]
    fn release_temporary(&self, handle: Word) -> Result<(), PersistorAccessError> {
        let mut roots = self.roots.write().expect("Failed to lock roots map");
        match roots.get(&handle) {
            Some(&(old, permanent)) if !permanent => {
                roots.remove(&handle);
                self.reference_decrement(old);
                Ok(())
            }
            _ => Err(PersistorAccessError(format!("Handle {handle:?} not found"))),
        }
    }

    #[cfg(not(feature = "wasm-kernel"))]
    fn apply_record_update(
        &self,
        old: Option<Word>,
        new: Option<Word>,
        source: Option<&dyn Persistor>,
    ) -> Result<(), PersistorAccessError> {
        let mut plan = MergePlan::new();
        if let Some(new) = new {
            if let Some(source) = source {
                self.merge_collect(source, new, &mut plan, &mut HashSet::new())?;
            }
            plan.delta_add(new, 1);
        }
        if let Some(old) = old {
            self.release_plan(old, &mut plan)?;
        }

        {
            let mut leaves = self.leaves.write().expect("Failed to lock leaves");
            for (node, content) in plan.leaves.iter() {
                leaves.insert(*node, content.clone());
            }
            for node in plan.deletes.iter() {
                leaves.remove(node);
            }
        }

        {
            let mut stumps = self.stumps.write().expect("Failed to lock stumps");
            for (node, digest) in plan.stumps.iter() {
                stumps.insert(*node, *digest);
            }
            for node in plan.deletes.iter() {
                stumps.remove(node);
            }
        }

        {
            let mut branches = self.branches.write().expect("Failed to lock branches");
            for (node, branch) in plan.branches.iter() {
                branches.insert(*node, *branch);
            }
            for node in plan.deletes.iter() {
                branches.remove(node);
            }
        }

        {
            let mut references =
                self.references.write().expect("Failed to lock references");
            for (node, delta) in plan.deltas.iter() {
                let base = references.get(node).copied().unwrap_or(0) as isize;
                let next = base + delta;
                if next > 0 {
                    references.insert(*node, next as usize);
                } else {
                    references.remove(node);
                }
            }
        }
        Ok(())
    }
}

impl Persistor for MemoryPersistor {
    fn root_list(&self) -> Vec<Word> {
        let mut keys: Vec<Word> = self
            .roots
            .read()
            .expect("Failed to get locked roots")
            .iter()
            .filter(|&(_, &(_, is_persistent))| is_persistent)
            .map(|(key, _)| key)
            .cloned()
            .collect();
        keys.sort();
        keys
    }

    fn root_get(&self, handle: Word) -> Result<Word, PersistorAccessError> {
        match self
            .roots
            .read()
            .expect("Failed to lock roots map")
            .get(&handle)
        {
            Some((root, _)) => Ok(*root),
            None => Err(PersistorAccessError(format!(
                "Handle {:?} not found",
                handle
            ))),
        }
    }

    fn branch_set(
        &self,
        left: Word,
        right: Word,
        digest: Word,
    ) -> Result<Word, PersistorAccessError> {
        let branch = branch_word(digest, left, right);
        let mut branches = self.branches.write().expect("Failed to lock branches map");
        branches.insert(branch, (left, right, digest));
        drop(branches);
        self.reference_increment(left);
        self.reference_increment(right);
        Ok(branch)
    }

    fn branch_get(&self, branch: Word) -> Result<(Word, Word, Word), PersistorAccessError> {
        let branches = self.branches.read().expect("Failed to lock branches map");
        match branches.get(&branch) {
            Some((left, right, digest)) => {
                assert_eq!(branch, branch_word(*digest, *left, *right));
                Ok((*left, *right, *digest))
            }
            None => Err(PersistorAccessError(format!(
                "Branch {:?} not found",
                branch
            ))),
        }
    }

    fn leaf_set(&self, content: Vec<u8>) -> Result<Word, PersistorAccessError> {
        self.check_leaf_length(content.len())?;
        let leaf = leaf_word(&content);
        self.leaves
            .write()
            .expect("Failed to lock leaves map")
            .insert(leaf, content);
        Ok(leaf)
    }

    fn leaf_get(&self, leaf: Word) -> Result<Vec<u8>, PersistorAccessError> {
        let leaves = self.leaves.read().expect("Failed to lock leaves map");
        match leaves.get(&leaf) {
            Some(content) => {
                self.check_leaf_length(content.len())?;
                if leaf != leaf_word(content) {
                    return Err(PersistorAccessError("Leaf digest mismatch".into()));
                }
                Ok(content.to_vec())
            }
            None => Err(PersistorAccessError(format!("Leaf {:?} not found", leaf))),
        }
    }

    fn stump_set(&self, digest: Word) -> Result<Word, PersistorAccessError> {
        let stump = stump_word(digest);
        self.stumps
            .write()
            .expect("Failed to lock stump map")
            .insert(stump, digest);
        Ok(stump)
    }

    fn stump_get(&self, stump: Word) -> Result<Word, PersistorAccessError> {
        let stumps = self.stumps.read().expect("Failed to lock stumps map");
        match stumps.get(&stump) {
            Some(digest) => {
                assert_eq!(stump, stump_word(*digest));
                Ok(*digest)
            }
            None => Err(PersistorAccessError(format!("Stump {:?} not found", stump))),
        }
    }
}

#[cfg(not(feature = "wasm-kernel"))]
impl HostRoots for MemoryPersistor {
    fn root_set(
        &self,
        handle: Word,
        new: Option<Word>,
        expected: RootExpectation,
        source: Option<&dyn Persistor>,
    ) -> Result<bool, PersistorAccessError> {
        let mut roots = self.roots.write().expect("Failed to lock roots map");
        let old = match roots.get(&handle) {
            Some(&(root, true)) => Some(root),
            Some(_) => return Err(PersistorAccessError(format!("Handle {handle:?} is temporary"))),
            None => None,
        };
        if !expected.matches(old) {
            return Ok(false);
        }
        if new != old {
            self.apply_record_update(old, new, source)?;
            if let Some(root) = new {
                roots.insert(handle, (root, true));
            } else {
                roots.remove(&handle);
            }
        }
        Ok(true)
    }

    fn root_unpin(&self, handle: Word) -> Result<(), PersistorAccessError> {
        self.release_temporary(handle)
    }

    fn root_pin(&self, handle: Word) -> Result<Option<(Word, RootPin<'_>)>, PersistorAccessError> {
        let mut roots = self.roots.write().expect("Failed to lock roots map");
        let Some(&(root, true)) = roots.get(&handle) else {
            return Ok(None);
        };
        let pin: Word = rand::random();
        if roots.contains_key(&pin) {
            return Err(PersistorAccessError(format!("Handle {pin:?} already exists")));
        }
        self.reference_increment(root);
        roots.insert(pin, (root, false));
        Ok(Some((root, RootPin { storage: self, handle: pin })))
    }
}

#[cfg(not(feature = "wasm-kernel"))]
impl BoundedPersistor for MemoryPersistor {
    fn root_list_bounded(&self, limit: usize) -> Result<Vec<Word>, PersistorAccessError> {
        let roots = self.roots.read().expect("Failed to get locked roots");
        if roots.len() > limit {
            return Err(PersistorAccessError("Bounded root scan exceeded".into()));
        }
        let mut keys = Vec::with_capacity(roots.len());
        for (key, (_, persistent)) in roots.iter() {
            if *persistent {
                if keys.len() == limit {
                    return Err(PersistorAccessError("Bounded root list exceeded".into()));
                }
                keys.push(*key);
            }
        }
        keys.sort();
        Ok(keys)
    }

    fn leaf_get_bounded(&self, leaf: Word, limit: usize) -> Result<Vec<u8>, PersistorAccessError> {
        match self
            .leaves
            .read()
            .expect("Failed to lock leaf map")
            .get(&leaf)
        {
            Some(content) if content.len() <= limit => {
                self.check_leaf_length(content.len())?;
                Ok(content.clone())
            }
            Some(_) => Err(PersistorAccessError("Bounded leaf read exceeded".into())),
            None => Err(PersistorAccessError(format!("Leaf {:?} not found", leaf))),
        }
    }
}
