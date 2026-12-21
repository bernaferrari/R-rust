#![forbid(unsafe_code)]
//! Direct O(1) generational heap.

use crate::id::ValueId;
use crate::object::{RObject, Slot};

mod alloc;
mod altrep;
mod constants;
mod duplicate;
mod finalizers;
mod intrinsic;
mod pressure;
mod roots;
mod scopes;
mod state;
mod storage;
pub use state::{
    Arena, ConditionState, EvalState, IoState, OutputDiversion, PackageState, ResourceLimits,
    ScriptStdin, SessionClock, SinkOwnership, StatsFortranCommon, TaskCallbackEntry,
};
pub(crate) use storage::spare;

pub use alloc::payload_estimate;
pub use altrep::AltrepMaterializeError;
pub use duplicate::disassemble_bytecode;
pub use pressure::DiagnosticCharge;
pub use pressure::WorkspaceCharge;
pub use roots::OpaquePrimitiveGuard;

/// The evaluation context frame exactly as GNU's RCNTXT data — the
/// heap-owned call-stack record eval pushes per closure invocation.
#[derive(Clone, Copy, Debug)]
pub struct ContextFrame {
    pub frame: ValueId,
    pub call: ValueId,
    pub closure: ValueId,
    pub nargs: usize,
    /// The environment the invocation was evaluated in exactly as GNU's
    /// calling environment — parent.frame() answers from this, not the
    /// parent closure's own execution frame.
    pub callenv: ValueId,
    /// Actual argument promises in caller order with original tags for
    /// S3 rematching.
    pub supplied: ValueId,
    /// Source reference active when this context was entered — GNU's
    /// `cptr->srcref` that `.traceback()` attaches to call entries.
    pub srcref: ValueId,
}

/// Slot occupancy: either a live object or a free-list link. Free slots
/// retain their generation counter so reuse bumps it and stale handles fail
/// the generation check.
#[derive(Debug)]
pub enum SlotState {
    Occupied(Slot),
    Free {
        generation: u32,
        next_free: Option<u32>,
    },
}

/// One withRestarts frame entry — the handler closure and its public
/// restart object exactly as GNU's restart record.
#[derive(Debug, Clone, Copy)]
pub struct RestartEntry {
    pub id: u64,
    pub handler: crate::id::ValueId,
    pub object: crate::id::ValueId,
}

/// Condition attribution for a transparent withRestarts extent. Its
/// scoped root frame keeps the call alive, including while shadowed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RestartContext {
    pub context_depth: usize,
    pub handler_depth: usize,
    pub call: ValueId,
}

/// One withCallingHandlers entry — a condition-class name and its closure.
#[derive(Debug, Clone, Copy)]
pub struct CallingHandlerEntry {
    pub exit: Option<u64>,
    pub context_depth: usize,
    /// The user-visible invocation of the dynamic handler form — the frame
    /// GNU's findCall would answer for a warning raised without entering a
    /// deeper closure. tryCatch exiting entries still use the synthesized
    /// doTryCatch frame exactly as GNU's R-level implementation does.
    pub call: crate::id::ValueId,
    pub class_name: crate::intern::InternedStr,
    pub handler: crate::id::ValueId,
}

/// One key in a GNU lazy-load database's persistent-reference inventory.
/// Most environments serialize as one eager five-field record. Source-file
/// environments can split large text fields into independently lazy records
/// exactly as tools:::makeLazyLoad's eagerKey/lazyKeys layout arranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LazyReferenceKey {
    Eager(u32, u32),
    Split {
        eager: (u32, u32),
        lazy: std::collections::HashMap<String, (u32, u32)>,
    },
}

/// Where one GNU lazy-load database's record bytes live. All reads go
/// through the session vfile layer; no database object owns host file
/// descriptors, so browser sessions use exactly the same representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LazyDatabaseBacking {
    SessionFile(String),
}

/// Runtime state for one on-disk GNU `.rdx`/`.rdb` database. Unlike the
/// baked RBG1 conversion inventory this record preserves reference keys at
/// database granularity: `env::1` keys in code, sysdata and lazydata
/// databases are independent namespaces of persistent object identities.
#[derive(Debug, Default)]
pub struct LazyDatabaseState {
    pub backing: Option<LazyDatabaseBacking>,
    /// GNU's compression integer: zero uncompressed, one zlib with the
    /// system-independent length header, two bzip2, three raw LZMA2.
    pub compressed: i32,
    pub variables: std::collections::HashMap<String, (u32, u32)>,
    pub references: std::collections::HashMap<String, LazyReferenceKey>,
    /// Hidden fetch records for split source-file environments. Keys are
    /// internal tokens, never binding names; values are ordinary database
    /// offset/size pairs.
    pub lazy_entries: std::collections::HashMap<String, (u32, u32)>,
    pub reference_envs: std::collections::HashMap<String, ValueId>,
    pub materialized_references: std::collections::HashSet<String>,
}

/// A source package can register a method before the generic's package
/// loads. Keep names on the declaring namespace, without retaining another
/// package's objects or loading optional dependencies eagerly.
#[derive(Debug, Clone)]
pub struct NamespaceS3Method {
    pub provider: Option<String>,
    pub generic: String,
    pub class: String,
    pub method: Option<String>,
}

/// Runtime state for one baked/loaded package namespace. The registry
/// value is the namespace environment itself; this side table carries
/// the GNU namespace object's auxiliary environment identities and the
/// lazy database inventory without placing host-only metadata inside
/// user-visible bindings.
#[derive(Debug, Default)]
pub struct NamespaceRuntime {
    /// A fresh namespace and exports table can be constructed after unload.
    /// Dormant baked graphs and source registrations require separate teardown.
    pub rebuild_on_unload: bool,
    /// Library supplied to the source package hooks, retained across detach.
    pub source_library: Option<String>,
    pub deferred_s3_methods: Vec<NamespaceS3Method>,
    /// The namespace environment itself. Dormant baked namespaces are not
    /// in the user-visible loaded registry until loadNamespace, but their
    /// predecoded object graph must remain live and identity-stable.
    pub namespace_env: Option<ValueId>,
    pub imports_env: Option<ValueId>,
    pub exports_env: Option<ValueId>,
    pub lazydata_env: Option<ValueId>,
    pub s3methods_env: Option<ValueId>,
    pub attached_env: Option<ValueId>,
    pub variables: std::collections::HashMap<String, (u32, u32)>,
    pub references: std::collections::HashMap<String, (u32, u32)>,
    pub reference_envs: std::collections::HashMap<String, ValueId>,
    /// Reference keys whose record has already been decoded into the
    /// placeholder. Insertion happens before recursive materialization so
    /// environment cycles converge exactly as the lazy loader's envenv
    /// placeholder cache arranges.
    pub materialized_references: std::collections::HashSet<String>,
    pub references_materialized: bool,
    /// GNU on-disk databases attached to this namespace — the package code
    /// database first, with sysdata/lazydata databases appended when present.
    pub lazy_databases: Vec<LazyDatabaseState>,
}

/// The object heap: a flat slot vector with a free list. All access goes
/// through generation-checked `ValueId` handles — O(1) array indexing with
/// no reverse lookups, pinning, or unsafe projection.
/// The primitive dispatch inversion exactly as the DAG requires: eval
/// (in this crate) applies primitive implementations owned by the crates
/// above without a static reference — the upper crate installs its
/// dispatch function at session construction.
pub type PrimitiveDispatcher = fn(
    &mut Runtime,
    &mut crate::intern::SymbolInterner,
    crate::primitive_ids::PrimitiveId,
    ValueId,
    ValueId,
) -> crate::eval::EvalResult;

/// Runtime warnings use the host's standard condition machinery, so
/// handlers, restarts and options(warn=) see evaluator diagnostics too.
pub type WarningDispatcher = fn(
    &mut Runtime,
    &mut crate::intern::SymbolInterner,
    &str,
    ValueId,
    ValueId,
) -> Result<(), crate::eval::RSignal>;

/// S4 class registry entry — ordered slot declarations, primary `contains`
/// parent, and optional validity method closure.
#[derive(Debug, Clone)]
pub struct S4ClassEntry {
    pub slots: Vec<(String, String)>,
    pub parent: Option<String>,
    pub validity: Option<crate::id::ValueId>,
}

/// S4 class registry shape — name → [`S4ClassEntry`].
pub type S4ClassTable = std::collections::HashMap<String, S4ClassEntry>;

/// Per-session evaluator state. The session lends its symbol interner
/// separately so evaluation can mutate both disjoint owners.
#[derive(Debug, Default)]
pub struct Runtime {
    pub arena: Arena,
    pub eval: EvalState,
    pub conditions: ConditionState,
    pub io: IoState,
    pub packages: PackageState,
    pub limits: ResourceLimits,
    /// The session start instant backing proc.time's elapsed measure.
    pub timing: SessionClock,
    /// Graphics parameter state — GNU's par() machine, values as numeric
    /// vectors keyed by parameter name exactly as the device layer holds.
    /// The graphics device state exactly as GNU's per-device GPar —
    /// the layout cascade, dumb overrides, and frame progression.
    pub graphics: crate::graphics::GraphicsParState,
    /// The session-owned Mersenne stream — see value/rng.rs.
    pub rng: crate::rng::PureRng,
    /// Per-session sampler memoization — GNU's static setup state in
    /// rbinom.c/rpois.c/rgamma.c/rbeta.c/rhyper.c and the signrank/wilcox
    /// distribution caches, owned by the session instead of thread-locals.
    pub math: r_math::state::MathState,
    /// Session-owned statistics Fortran COMMON control state. This record is
    /// plain numeric data and owns no arena objects, so collection neither
    /// traces nor invalidates it.
    pub stats_fortran_common: StatsFortranCommon,
}

/// Historical public name used by evaluator and host APIs.
pub use Runtime as Heap;

impl Runtime {
    pub fn logical_option_enabled(&self, name: &str) -> bool {
        self.eval
            .options
            .iter()
            .find(|(key, _)| key == name)
            .is_some_and(
                |(_, id)| matches!(self.object(*id),Some(RObject::Logical(v)) if v.as_slice()==[1]),
            )
    }

    pub(crate) fn evaluator_warning(
        &mut self,
        interner: &mut crate::intern::SymbolInterner,
        text: &str,
        env: ValueId,
        call: ValueId,
    ) -> Result<(), crate::eval::RSignal> {
        if let Some(dispatch) = self.eval.warning_dispatcher {
            dispatch(self, interner, text, env, call)
        } else {
            self.defer_warning((text.to_owned(), None));
            Ok(())
        }
    }

    pub(crate) fn warn_partial_argument(
        &mut self,
        interner: &mut crate::intern::SymbolInterner,
        tag: &str,
        formal: &str,
        env: ValueId,
        call: ValueId,
    ) -> Result<(), crate::eval::RSignal> {
        if self.logical_option_enabled("warnPartialMatchArgs") {
            self.evaluator_warning(
                interner,
                &format!("partial argument match of '{tag}' to '{formal}'"),
                env,
                call,
            )?;
        }
        Ok(())
    }

    pub fn warning_limit(&self) -> usize {
        self.eval
            .options
            .iter()
            .find(|(key, _)| key == "nwarnings")
            .and_then(|(_, value)| match self.object(*value) {
                Some(RObject::Integer(v)) => v.first().copied().filter(|&n| n > 0),
                _ => None,
            })
            .unwrap_or(50) as usize
    }

    /// Limit retained warnings. Calling handlers still see every signal.
    pub fn defer_warning(&mut self, warning: (String, Option<String>)) {
        self.defer_warning_bytes((warning.0.into_bytes(), warning.1));
    }

    /// Native messages can contain undecodable bytes. Keep them intact for
    /// last.warning and the native output channel until the task boundary.
    pub fn defer_warning_bytes(&mut self, warning: (Vec<u8>, Option<String>)) {
        if self.conditions.pending_warnings.len() < self.warning_limit() {
            self.conditions.pending_warnings.push(warning);
            self.conditions.warnings_queued = self.conditions.warnings_queued.wrapping_add(1);
        }
    }

    pub fn new() -> Self {
        use crate::locale::formatting::{FormattingLocale, environment, selected};
        let env_vars = environment();
        let locale_monetary =
            FormattingLocale::parse(selected(&env_vars, "LC_MONETARY")).unwrap_or_default();
        let locale_time = selected(&env_vars, "LC_TIME").to_owned();
        let locale_messages = selected(&env_vars, "LC_MESSAGES").to_owned();
        let locale_ctype = crate::locale::initial_ctype_locale();
        let locale_collate = crate::locale::initial_collate_locale();
        let native_encoding = crate::locale::NativeEncoding::from_locale(&locale_ctype);
        let mut runtime = Self {
            arena: Arena {
                next_gc_threshold: 1024,
                next_gc_byte_threshold: 256 * 1024,
                ..Arena::default()
            },
            eval: EvalState {
                visible: true,
                ..EvalState::default()
            },
            io: IoState {
                umask_state: 0o022,
                locale_ctype,
                locale_collate,
                env_vars,
                locale_monetary,
                locale_time,
                locale_messages,
                native_encoding,
                ..IoState::default()
            },
            ..Self::default()
        };
        runtime.graphics.palette = crate::support::colors::DEFAULT_PALETTE
            .iter()
            .map(|s| s.to_string())
            .collect();
        runtime
    }

    pub fn register_loaded_namespace(&mut self, name: &str, namespace: ValueId) {
        self.packages.register_loaded_namespace(name, namespace);
    }

    pub fn emit(&mut self, text: &str) {
        self.io.emit(text);
    }

    /// Generation-checked immutable access. Returns `None` for stale or
    /// sentinel handles.
    pub fn get(&self, id: ValueId) -> Option<&Slot> {
        let index = id.slot_index()?;
        match self.arena.slots.get(index)? {
            SlotState::Occupied(slot) if slot.generation == id.generation() => Some(slot),
            _ => None,
        }
    }

    /// Update GNU R's base .Last.value binding. This is the only write
    /// allowed to bypass package invalidation. The collector reads the
    /// current binding on every pass, even on a package cache hit.
    pub fn set_last_value(&mut self, interner: &mut crate::intern::SymbolInterner, value: ValueId) {
        let Some(base) = self.packages.base_env_id else {
            return;
        };
        let sym = interner.intern_symbol(".Last.value");
        if self.arena.last_value_binding != Some((base, sym)) {
            self.arena.package_reachability = None;
            self.arena.last_value_binding = Some((base, sym));
        }
        if let Some(Slot {
            body: RObject::Environment { frame, .. },
            ..
        }) = self.slot_mut(base)
        {
            frame.insert(sym, value);
        }
    }

    /// Invalidate cached strong edges on slot or out-of-line body edits.
    fn invalidate_package_edges(&mut self, id: ValueId) {
        if self
            .arena
            .package_reachability
            .as_ref()
            .is_some_and(|cache| cache.contains(id))
        {
            self.arena.package_reachability = None;
        }
    }

    /// Generation-checked mutable access.
    pub fn get_mut(&mut self, id: ValueId) -> Option<&mut Slot> {
        self.invalidate_package_edges(id);
        self.slot_mut(id)
    }

    // Only use after invalidating package edges or for the separately traced binding.
    fn slot_mut(&mut self, id: ValueId) -> Option<&mut Slot> {
        let index = id.slot_index()?;
        self.settle_storage();
        match self.arena.slots.get_mut(index)? {
            SlotState::Occupied(slot) if slot.generation == id.generation() => {
                self.arena.borrowed_storage =
                    Some((index, payload_estimate(&slot.body), spare(&slot.body)));
                self.arena.atomic_leaf_generations[index] = 0;
                slot.flags.set_compact_integer_sequence(false);
                if matches!(slot.body, RObject::Integer(_) | RObject::Real(_)) {
                    self.arena.sequence_sums.remove(&id);
                }
                Some(slot)
            }
            _ => None,
        }
    }

    /// Immutable access to just the payload.
    pub fn object(&self, id: ValueId) -> Option<&RObject> {
        self.get(id).map(|slot| &slot.body)
    }

    pub fn is_dots(&self, id: ValueId) -> bool {
        self.get(id).is_some_and(|slot| slot.flags.dots())
    }

    /// Mutable access to just the payload.
    pub fn object_mut(&mut self, id: ValueId) -> Option<&mut RObject> {
        self.get_mut(id).map(|slot| &mut slot.body)
    }

    pub fn is_live(&self, id: ValueId) -> bool {
        if id.is_sentinel() {
            return true;
        }
        self.get(id).is_some()
    }
}
