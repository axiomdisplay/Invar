//! Name resolution of the Invar compiler.
//!
//! # Purpose
//!
//! This module builds the program wide module tree from the module
//! declarations of the parsed files, registers every item as a
//! definition, records and resolves imports, and answers path queries
//! for the type checker.
//!
//! # Responsibilities
//!
//! * [`Program`] owns the definition table, the module tree, the import
//!   bindings, and the flat enum variant table.
//! * [`resolve_file`] registers one parsed file and records its
//!   imports.
//! * [`finish_imports`] resolves every recorded import once all files
//!   are registered.
//! * [`resolve_path`] resolves one path from inside a module and
//!   returns the [`Res`] that the type checker consumes.
//!
//! # Architecture
//!
//! Each file declares one module path such as `app.net`. The tree grows
//! from a virtual root that owns no file: the first path segment names
//! a top level module and later segments name nested modules. A module
//! is owned by a file only when the full path matches, so a node that
//! one declaration created as an intermediate may be finalized by a
//! longer declaration of another file. Two files may not declare the
//! same full path.
//!
//! Imports are recorded during [`resolve_file`] but resolved during
//! [`finish_imports`], because an import may reference a file that the
//! driver registers later. A binding stores its full path as a symbol
//! run; once resolved it stores its target item, variant, builtin,
//! module, or builtin namespace.
//!
//! Path resolution from a module follows a fixed order. A single
//! segment binds to an import binding, then an item of the module, and
//! otherwise marks a local binding that the type checker binds. A
//! multi segment path binds its first segment to an import binding,
//! then an item of the module, then a top level module, and then a
//! builtin root name. The remaining segments walk child modules, items
//! with visibility checks, and finally the builtin registry, which
//! completes names such as `std::io::println` through the canonical
//! builtin paths.
//!
//! # Memory Management
//!
//! All dynamic memory lives in the arenas of `invar-arena`. Per module
//! lists grow by collecting the existing elements into a fixed stack
//! buffer of 256 entries and re-appending the whole run, which keeps
//! every [`List`] contiguous as the arena requires. A module that would
//! hold more than 256 items, import bindings, or child modules is
//! rejected with code 800. Path walks collect segments into fixed stack
//! buffers of 32 entries, so no resolution step allocates.
//!
//! # Error Handling
//!
//! Resolution failures are recorded as diagnostics and surface as
//! [`Reported`]: 301 for a duplicate module path, 302 for an
//! unresolvable path, 303 for a duplicate name in one module, and 304
//! for the access of a private item from another module. Storage
//! failures during registration are recorded as driver class errors
//! with code 800 and also surface as [`Reported`].
//!
//! # Testing
//!
//! The unit tests parse hand written sources through the real parser
//! and cover module registration, every import form, duplicate names,
//! visibility, builtin paths, module walks with builtin completion,
//! and enum variants.

use core::fmt;

use invar_arena::{Arena, ArenaError, Index, Interner, List, Symbol};
use invar_diagnostics::{Diagnostics, FileId, Reported, Span};
use invar_frontend::ast::{
    AstOutput, Ident, ImplItem, Item, ItemKind, UseBinding, UseItem, UseItems, Visibility,
};

use crate::builtins::{BuiltinId, BuiltinRegistry, is_builtin_type};

/// The result of resolving one path.
///
/// The type checker consumes this value. [`Res::Local`] marks a single
/// segment that names no import binding and no item; the type checker
/// binds it to a local slot or reports the missing name. Module and
/// namespace results also surface as [`Res::Local`], because the
/// taxonomy has no namespace variant and namespace positions are not
/// valid in expression or type positions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Res {
    /// A user item definition.
    Item(DefId),
    /// An enum variant constructor.
    Variant {
        /// The enum definition.
        adt: DefId,
        /// The variant ordinal inside the enum.
        index: u32,
    },
    /// A builtin type or value.
    Builtin(BuiltinId),
    /// A local binding; the type checker binds it.
    Local,
}

/// One item definition in the definition table.
#[derive(Clone, Copy, Debug)]
pub struct DefData {
    /// The definition name.
    pub name: Symbol,
    /// Where the declared name appears in the source.
    pub span: Span,
    /// The declared visibility.
    pub visibility: Visibility,
    /// The declaring module.
    pub module: ModuleId,
    /// The definition kind.
    pub kind: DefKind,
}

/// A definition identifier.
///
/// Identifiers are dense positions into the definition arena of
/// [`Program`], so every per definition table in the crate can address
/// its rows by position without a hash lookup.
pub type DefId = Index<DefData>;

/// The kind of one definition.
///
/// The resolver constructs the item kinds `Fn`, `Struct`, `Enum`,
/// `Trait`, and `Const` for named module items and `Impl` for
/// anonymous implementation blocks. The `Use`, `Variant`, and
/// `Builtin` variants exist for downstream consumers: use declarations
/// record import bindings instead of definitions, enum variants live
/// in the flat variant table addressed by [`Res::Variant`], and
/// builtins surface through [`Res::Builtin`] without definitions.
#[derive(Clone, Copy, Debug)]
pub enum DefKind {
    /// A function item.
    Fn {
        /// The declaring file.
        file: FileId,
        /// The function item node.
        item: Index<Item>,
    },
    /// A struct item.
    Struct {
        /// The declaring file.
        file: FileId,
        /// The struct item node.
        item: Index<Item>,
    },
    /// An enum item.
    Enum {
        /// The declaring file.
        file: FileId,
        /// The enum item node.
        item: Index<Item>,
    },
    /// A trait item.
    Trait {
        /// The declaring file.
        file: FileId,
        /// The trait item node.
        item: Index<Item>,
    },
    /// An implementation block.
    Impl {
        /// The declaring file.
        file: FileId,
        /// The implementation item node.
        item: Index<Item>,
    },
    /// A constant item.
    Const {
        /// The declaring file.
        file: FileId,
        /// The constant item node.
        item: Index<Item>,
    },
    /// A use declaration.
    Use {
        /// The declaring file.
        file: FileId,
        /// The use item node.
        item: Index<Item>,
    },
    /// An enum variant; the enum definition carries the payload shape.
    Variant {
        /// The enum definition.
        adt: DefId,
        /// The variant ordinal.
        index: u32,
    },
    /// A builtin surfaced as a definition.
    Builtin(BuiltinId),
}

/// A module identifier.
///
/// Zero names the virtual root. Identifiers are dense positions into
/// the module arena of [`Program`].
pub type ModuleId = u32;

/// Maximum number of symbols of one path held in a stack buffer.
///
/// Paths that exceed the bound cannot name a builtin, because builtin
/// completion only considers paths that fit the buffer. Module paths
/// are rejected with code 800 when they would exceed the bound, so the
/// buffer always holds a full module path.
const MAX_PATH_SEGMENTS: usize = 32;

/// Maximum number of entries of any one per module list.
///
/// A module may hold at most this many named items, import bindings,
/// and child modules. Exceeding the bound is rejected with code 800.
const MAX_MODULE_ENTRIES: usize = 256;

/// One row of the flat enum variant table.
struct VariantEntry {
    /// The enum definition.
    adt: DefId,
    /// The variant name.
    name: Symbol,
    /// The variant ordinal inside the enum.
    index: u32,
}

/// The target of one import binding.
#[derive(Clone, Copy, Debug)]
enum ImportTarget {
    /// A user item.
    Item(DefId),
    /// An enum variant.
    Variant {
        /// The enum definition.
        adt: DefId,
        /// The variant ordinal.
        index: u32,
    },
    /// A builtin value or type.
    Builtin(BuiltinId),
    /// A user module.
    Module(ModuleId),
    /// A builtin namespace; the binding keeps its own path for later
    /// completion.
    Namespace,
}

/// One import binding of a module.
#[derive(Clone, Copy, Debug)]
struct ImportEntry {
    /// The bound name.
    name: Symbol,
    /// The full import path as a symbol run.
    path: List<Symbol>,
    /// Where the use declaration appears in the source.
    span: Span,
    /// The resolved target, present after [`finish_imports`].
    target: Option<ImportTarget>,
}

/// One module of the tree.
struct ModuleData {
    /// The module path as a symbol run; empty for the root.
    path: List<Symbol>,
    /// The file that owns the full path, or `None` for intermediates.
    file: Option<FileId>,
    /// The named item definitions of this module.
    items: List<DefId>,
    /// The import binding positions of this module.
    imports: List<Index<ImportEntry>>,
    /// The child modules as pairs of name and identifier.
    children: List<(Symbol, ModuleId)>,
}

/// The program wide set of modules, definitions, and imports.
///
/// The driver creates one program per compilation session, registers
/// every parsed file through [`resolve_file`], calls
/// [`finish_imports`] once, and then hands the program to the type
/// checker, which queries it through [`resolve_path`] and the accessors
/// below.
pub struct Program {
    /// The definition table; positions are definition identifiers.
    pub defs: Arena<DefData>,
    /// The module tree; positions are module identifiers.
    modules: Arena<ModuleData>,
    /// Symbol runs of module paths and import paths.
    symbols: Arena<Symbol>,
    /// Storage of the per module item lists.
    def_runs: Arena<DefId>,
    /// Storage of the per module import lists.
    import_runs: Arena<Index<ImportEntry>>,
    /// Storage of the per module child lists.
    child_runs: Arena<(Symbol, ModuleId)>,
    /// The import bindings; positions are recorded in the module lists.
    imports: Arena<ImportEntry>,
    /// The flat enum variant table.
    variants: Arena<VariantEntry>,
    /// The virtual root.
    root: ModuleId,
}

impl Program {
    /// Creates an empty program.
    ///
    /// # How It Works
    ///
    /// Construction pushes the virtual root module, which owns no file
    /// and holds no items. Every later module grows below it.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the root allocation fails.
    pub fn new() -> Result<Self, ArenaError> {
        let mut modules = Arena::new();
        let symbols = Arena::new();
        let def_runs = Arena::new();
        let import_runs = Arena::new();
        let child_runs = Arena::new();
        let empty_symbols = List::<Symbol>::from_positions(symbols.next_index(), 0);
        let empty_items = List::<DefId>::from_positions(def_runs.next_index(), 0);
        let empty_imports = List::<Index<ImportEntry>>::from_positions(import_runs.next_index(), 0);
        let empty_children = List::<(Symbol, ModuleId)>::from_positions(child_runs.next_index(), 0);
        let root = modules.try_push(ModuleData {
            path: empty_symbols,
            file: None,
            items: empty_items,
            imports: empty_imports,
            children: empty_children,
        })?;
        Ok(Program {
            defs: Arena::new(),
            modules,
            symbols,
            def_runs,
            import_runs,
            child_runs,
            imports: Arena::new(),
            variants: Arena::new(),
            root: root.position(),
        })
    }

    /// Number of registered modules, including the virtual root.
    #[must_use]
    pub fn module_count(&self) -> u32 {
        self.modules.len()
    }

    /// The module identifier of the virtual root.
    #[must_use]
    pub fn root_module(&self) -> ModuleId {
        self.root
    }

    /// Renders a symbol through the session interner.
    ///
    /// The interner travels with the call, because the program owns no
    /// interner of its own: the driver session owns the one interner
    /// and every phase renders names through it. Symbols that the
    /// interner does not know render as the marker `<unknown>`; the
    /// resolver only queries symbols of the session, so the marker is
    /// a defensive fallback.
    #[must_use]
    pub fn name(interner: &Interner, symbol: Symbol) -> &str {
        interner.resolve(symbol).unwrap_or("<unknown>")
    }

    /// Looks up a named definition of a module.
    ///
    /// # Returns
    ///
    /// The definition of the name inside the module, or `None` when
    /// the module holds no item of that name or the module identifier
    /// is unknown. Import bindings are not visible through this
    /// lookup; they resolve through [`resolve_path`].
    #[must_use]
    pub fn def_in_module(&self, module: ModuleId, name: Symbol) -> Option<DefId> {
        let data = self.module_data(module)?;
        self.def_runs
            .iter_list(data.items)
            .map(|(_, &def)| def)
            .find(|def| self.defs.get(*def).is_some_and(|entry| entry.name == name))
    }

    /// Returns the definition data of one definition.
    #[must_use]
    pub fn def(&self, def: DefId) -> Option<&DefData> {
        self.defs.get(def)
    }

    /// Returns the declaring module of a definition.
    #[must_use]
    pub fn module_of(&self, def: DefId) -> Option<ModuleId> {
        self.defs.get(def).map(|data| data.module)
    }

    /// Returns the module data of a module identifier.
    fn module_data(&self, module: ModuleId) -> Option<&ModuleData> {
        self.modules.get(Index::<ModuleData>::from_position(module))
    }

    /// Returns the module data of a module identifier for mutation.
    fn module_data_mut(&mut self, module: ModuleId) -> Option<&mut ModuleData> {
        self.modules.get_mut(Index::from_position(module))
    }

    /// Finds a child module of a module by name.
    fn child_module(&self, parent: ModuleId, name: Symbol) -> Option<ModuleId> {
        let data = self.module_data(parent)?;
        self.child_runs
            .iter_list(data.children)
            .find(|(_, pair)| pair.0 == name)
            .map(|(_, pair)| pair.1)
    }

    /// Declares or adopts a nested module of one module.
    ///
    /// # How It Works
    ///
    /// A nested module carries the declarations of an inline module
    /// body: it owns no file of its own. A child of the name that
    /// exists already, whether a file module or another inline
    /// module, is adopted, because the tree shares intermediate
    /// nodes; its items keep registering into the shared child.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when the path run or a module table
    /// exceeds its storage.
    pub fn declare_nested_module(
        &mut self,
        parent: ModuleId,
        name: Symbol,
    ) -> Result<ModuleId, ArenaError> {
        if let Some(child) = self.child_module(parent, name) {
            return Ok(child);
        }
        let mut count = 0u32;
        let start = self.symbols.next_index();
        if let Some(parent_path) = self.module_path_buf(parent) {
            for &symbol in parent_path.as_slice() {
                self.symbols.try_push(symbol)?;
                count += 1;
            }
        }
        self.symbols.try_push(name)?;
        count += 1;
        let empty_items = List::<DefId>::from_positions(self.def_runs.next_index(), 0);
        let empty_imports =
            List::<Index<ImportEntry>>::from_positions(self.import_runs.next_index(), 0);
        let empty_children =
            List::<(Symbol, ModuleId)>::from_positions(self.child_runs.next_index(), 0);
        let child = self.modules.try_push(ModuleData {
            path: List::from_positions(start, count),
            file: None,
            items: empty_items,
            imports: empty_imports,
            children: empty_children,
        })?;
        let child_id = child.position();
        let no_children =
            List::<(Symbol, ModuleId)>::from_positions(self.child_runs.next_index(), 0);
        let existing = self
            .module_data(parent)
            .map_or(no_children, |data| data.children);
        let children = append_run(&mut self.child_runs, existing, (name, child_id))?;
        if let Some(data) = self.module_data_mut(parent) {
            data.children = children;
        }
        Ok(child_id)
    }

    /// Finds the import binding of a module by bound name.
    ///
    /// The entry is copied, because entries are small values and the
    /// copy avoids borrow conflicts with later mutation.
    fn import_binding(&self, module: ModuleId, name: Symbol) -> Option<ImportEntry> {
        let data = self.module_data(module)?;
        self.import_runs
            .iter_list(data.imports)
            .find_map(|(_, &index)| self.imports.get(index).filter(|entry| entry.name == name))
            .copied()
    }

    /// Finds the ordinal of a variant inside an enum.
    fn variant_ordinal(&self, adt: DefId, name: Symbol) -> Option<u32> {
        self.variants
            .iter()
            .find(|(_, entry)| entry.adt == adt && entry.name == name)
            .map(|(_, entry)| entry.index)
    }

    /// Reports whether a name is taken in a module by an item or an
    /// import binding.
    fn name_taken(&self, module: ModuleId, name: Symbol) -> bool {
        self.def_in_module(module, name).is_some() || self.import_binding(module, name).is_some()
    }

    /// Materializes a symbol run into a stack buffer.
    ///
    /// # Returns
    ///
    /// The path buffer, or `None` when the run is empty.
    fn run_path_buf(&self, run: List<Symbol>) -> Option<PathBuf> {
        let mut iter = self.symbols.iter_list(run);
        let (_, &first) = iter.next()?;
        let mut buffer = PathBuf::new(first);
        for (_, &symbol) in iter {
            buffer.push(symbol);
        }
        Some(buffer)
    }

    /// Materializes the path of a module into a stack buffer.
    ///
    /// # Returns
    ///
    /// The path buffer, or `None` for the root or an unknown module.
    fn module_path_buf(&self, module: ModuleId) -> Option<PathBuf> {
        self.run_path_buf(self.module_data(module)?.path)
    }
}

/// Fixed capacity stack buffer of symbols for one path.
///
/// The first symbol doubles as the array filler: [`Symbol`] values are
/// opaque copies and cannot be constructed without an interner, so the
/// buffer is always created with a real symbol in hand. Every creator
/// pushes at least that symbol, so the filler never surfaces.
struct PathBuf {
    /// The collected symbols; entries beyond `len` are fillers.
    symbols: [Symbol; MAX_PATH_SEGMENTS],
    /// Number of collected symbols.
    len: usize,
    /// Whether a push was dropped because the buffer was full.
    overflow: bool,
}

impl PathBuf {
    /// Creates a buffer that already holds `first`.
    fn new(first: Symbol) -> Self {
        PathBuf {
            symbols: [first; MAX_PATH_SEGMENTS],
            len: 1,
            overflow: false,
        }
    }

    /// Appends a symbol, or records overflow when the buffer is full.
    fn push(&mut self, symbol: Symbol) {
        if self.len < MAX_PATH_SEGMENTS {
            self.symbols[self.len] = symbol;
            self.len += 1;
        } else {
            self.overflow = true;
        }
    }

    /// The collected symbols.
    fn as_slice(&self) -> &[Symbol] {
        &self.symbols[..self.len]
    }

    /// Whether an appended symbol was dropped.
    fn overflowed(&self) -> bool {
        self.overflow
    }
}

/// Fixed capacity buffer of registry symbols for one builtin query.
///
/// The registry compares symbols of its own interner, so a session
/// path must be translated before a lookup. The length check in the
/// translation keeps every push inside the buffer, which is why the
/// buffer tracks no overflow flag.
struct RegistryPath {
    /// The translated symbols; entries beyond `len` are fillers.
    symbols: [Symbol; MAX_PATH_SEGMENTS],
    /// Number of translated symbols.
    len: usize,
}

impl RegistryPath {
    /// Creates a buffer that already holds `first`.
    fn new(first: Symbol) -> Self {
        RegistryPath {
            symbols: [first; MAX_PATH_SEGMENTS],
            len: 1,
        }
    }

    /// Appends a translated symbol.
    ///
    /// The translation precheck guarantees capacity, so a drop here
    /// would be a resolver defect.
    fn push(&mut self, symbol: Symbol) {
        if self.len < MAX_PATH_SEGMENTS {
            self.symbols[self.len] = symbol;
            self.len += 1;
        }
    }

    /// The translated symbols.
    fn as_slice(&self) -> &[Symbol] {
        &self.symbols[..self.len]
    }
}

/// Fixed capacity rebuild buffer for one per module list.
///
/// The incoming element doubles as the array filler, which keeps the
/// buffer free of a `Default` bound on `T`.
struct RunBuffer<T> {
    /// The collected elements; entries beyond `len` are fillers.
    elements: [T; MAX_MODULE_ENTRIES],
    /// Number of collected elements.
    len: usize,
}

impl<T> RunBuffer<T>
where
    T: Copy,
{
    /// Creates an empty buffer filled with `fill`.
    fn new(fill: T) -> Self {
        RunBuffer {
            elements: [fill; MAX_MODULE_ENTRIES],
            len: 0,
        }
    }

    /// Pushes one element and reports whether it fit.
    fn push(&mut self, element: T) -> bool {
        if self.len >= MAX_MODULE_ENTRIES {
            return false;
        }
        self.elements[self.len] = element;
        self.len += 1;
        true
    }

    /// The collected elements.
    fn as_slice(&self) -> &[T] {
        &self.elements[..self.len]
    }

    /// Number of collected elements as an arena count.
    ///
    /// The bound keeps the conversion lossless; the fallback exists
    /// only to keep the function total.
    fn count(&self) -> u32 {
        u32::try_from(self.len).unwrap_or(u32::MAX)
    }
}

/// The per module list bound as an error limit.
fn module_entry_limit() -> u32 {
    u32::try_from(MAX_MODULE_ENTRIES).unwrap_or(u32::MAX)
}

/// The path buffer bound as an error limit.
fn path_segment_limit() -> u32 {
    u32::try_from(MAX_PATH_SEGMENTS).unwrap_or(u32::MAX)
}

/// Appends one element to a per module list.
///
/// # How It Works
///
/// The existing elements and the new element are collected into a
/// fixed stack buffer and re-appended to `arena` as one contiguous run,
/// which keeps the run contiguous as [`List`] requires. The previous
/// run stays behind in the arena as abandoned storage; the bound of
/// 256 entries per module keeps the waste small.
///
/// # Errors
///
/// Returns [`ArenaError`] when the list would exceed 256 entries or
/// when an arena push fails.
fn append_run<T>(arena: &mut Arena<T>, list: List<T>, element: T) -> Result<List<T>, ArenaError>
where
    T: Copy,
{
    let mut buffer = RunBuffer::new(element);
    let mut fits = true;
    for (_, existing) in arena.iter_list(list) {
        if !buffer.push(*existing) {
            fits = false;
        }
    }
    if !fits || !buffer.push(element) {
        return Err(ArenaError::CapacityExceeded {
            limit: module_entry_limit(),
        });
    }
    let start = arena.next_index();
    for collected in buffer.as_slice() {
        arena.try_push(*collected)?;
    }
    Ok(List::from_positions(start, buffer.count()))
}

/// The full resolution result, including namespace forms.
///
/// Namespace results are useful only for imports: a binding that
/// resolves to [`Full::Namespace`] keeps its own path, and a later path
/// through that binding completes through the builtin registry.
#[derive(Clone, Copy, Debug)]
enum Full {
    /// A user item.
    Item(DefId),
    /// An enum variant.
    Variant {
        /// The enum definition.
        adt: DefId,
        /// The variant ordinal.
        index: u32,
    },
    /// A builtin.
    Builtin(BuiltinId),
    /// A user module.
    Module(ModuleId),
    /// A builtin namespace.
    Namespace,
    /// A single segment that names no binding or item.
    Local,
}

/// The state of one resolution walk.
///
/// The walk holds the shared context of one query so that the helper
/// methods stay within the argument count limits of the workspace lint
/// configuration.
struct Walk<'p> {
    /// The session interner that renders names in diagnostics.
    interner: &'p Interner,
    /// The program being queried.
    program: &'p Program,
    /// The builtin registry.
    registry: &'p BuiltinRegistry,
    /// The module the path starts from.
    from_module: ModuleId,
    /// The original path, for diagnostics.
    full: &'p [Symbol],
    /// The span of the path, for diagnostics.
    span: Span,
}

impl Walk<'_> {
    /// Continues a path through an item definition.
    ///
    /// The item was matched at the current head; `rest` holds the
    /// segments after the item name. An enum accepts exactly one more
    /// segment, which names a variant. Every other item accepts no
    /// further segment, because the walk cannot continue through it.
    fn finish_item(
        &self,
        diags: &mut Diagnostics,
        def: DefId,
        rest: &[Symbol],
    ) -> Result<Full, Reported> {
        let Some(data) = self.program.def(def) else {
            return Err(self.report_unresolved(diags));
        };
        if rest.is_empty() {
            return Ok(Full::Item(def));
        }
        let is_enum = matches!(data.kind, DefKind::Enum { .. });
        if is_enum
            && rest.len() == 1
            && let Some(index) = self.program.variant_ordinal(def, rest[0])
        {
            return Ok(Full::Variant { adt: def, index });
        }
        Err(self.report_unresolved(diags))
    }

    /// Walks the remaining segments through a module.
    ///
    /// Child modules match first, then items of the module with the
    /// visibility rule that private items are visible only inside
    /// their own module, and finally the builtin registry completes the
    /// module path plus the remaining segments.
    fn walk_module(
        &self,
        diags: &mut Diagnostics,
        module: ModuleId,
        rest: &[Symbol],
    ) -> Result<Full, Reported> {
        let Some((&head, tail)) = rest.split_first() else {
            return Ok(Full::Module(module));
        };
        if let Some(child) = self.program.child_module(module, head) {
            return self.walk_module(diags, child, tail);
        }
        if let Some(def) = self.program.def_in_module(module, head) {
            let allowed = self.program.def(def).is_some_and(|data| {
                !matches!(data.visibility, Visibility::Private) || module == self.from_module
            });
            if !allowed {
                emit(
                    diags,
                    304,
                    self.span,
                    format_args!(
                        "`{}` is private to its module",
                        Program::name(self.interner, head)
                    ),
                )?;
                return Err(Reported);
            }
            return self.finish_item(diags, def, tail);
        }
        if let Some(mut path) = self.program.module_path_buf(module) {
            for &symbol in rest {
                path.push(symbol);
            }
            if !path.overflowed() {
                return self.builtin_or_namespace(diags, path.as_slice());
            }
        }
        Err(self.report_unresolved(diags))
    }

    /// Consults the builtin registry for a session path.
    fn builtin_or_namespace(
        &self,
        diags: &mut Diagnostics,
        segments: &[Symbol],
    ) -> Result<Full, Reported> {
        if let Some(path) = registry_path(self.interner, self.registry, segments) {
            if let Some(id) = self.registry.lookup(path.as_slice()) {
                return Ok(Full::Builtin(id));
            }
            if self.registry.is_namespace(path.as_slice()) {
                return Ok(Full::Namespace);
            }
        }
        Err(self.report_unresolved(diags))
    }

    /// Reports the original path as unresolvable and returns the
    /// sentinel.
    fn report_unresolved(&self, diags: &mut Diagnostics) -> Reported {
        let text = SliceText::new(self.interner, self.full);
        let _ = emit(
            diags,
            302,
            self.span,
            format_args!("path `{text}` cannot be resolved"),
        );
        Reported
    }
}

/// Registers one parsed file into the program.
///
/// # How It Works
///
/// The module declaration of the file is inserted into the module
/// tree, every item becomes a definition, enum items also register
/// their variants in the flat variant table, implementation blocks
/// register anonymous definitions that occupy no module name, and the
/// use declarations of the file record import bindings for later
/// resolution by [`finish_imports`].
///
/// The registry is not consulted during registration: every builtin
/// consultation happens when imports finish and when paths resolve.
///
/// # Errors
///
/// Returns [`Reported`] after recording a diagnostic for a duplicate
/// module path (code 301), a duplicate name in one module (code 303),
/// or a storage failure (code 800).
pub fn resolve_file(
    interner: &Interner,
    program: &mut Program,
    _registry: &BuiltinRegistry,
    file: FileId,
    ast: &AstOutput,
    diags: &mut Diagnostics,
) -> Result<ModuleId, Reported> {
    let module = register_module(interner, program, file, ast, diags)?;
    register_items(interner, program, file, module, ast, ast.items, diags)?;
    Ok(module)
}

/// Resolves the imports of every registered module.
///
/// The driver calls this function once after every file has been
/// registered, so an import may reference any module regardless of
/// registration order. A binding that resolves to a private item of
/// another module is rejected with code 304, and an unresolvable
/// import is rejected with code 302.
///
/// # Errors
///
/// Returns [`Reported`] after recording a diagnostic for an
/// unresolvable import (code 302), a private item access (code 304),
/// or a storage failure (code 800).
pub fn finish_imports(
    interner: &Interner,
    program: &mut Program,
    registry: &BuiltinRegistry,
    diags: &mut Diagnostics,
) -> Result<(), Reported> {
    for module in 0..program.module_count() {
        let empty = List::<Index<ImportEntry>>::from_positions(program.import_runs.next_index(), 0);
        let imports = program
            .module_data(module)
            .map_or(empty, |data| data.imports);
        let mut indices = RunBuffer::new(Index::<ImportEntry>::from_position(0));
        for (_, &index) in program.import_runs.iter_list(imports) {
            if let Some(entry) = program.imports.get(index)
                && !indices.push(index)
            {
                return Err(arena_failed(
                    diags,
                    entry.span,
                    ArenaError::CapacityExceeded {
                        limit: module_entry_limit(),
                    },
                ));
            }
        }
        for &index in indices.as_slice() {
            let Some(entry) = program.imports.get(index) else {
                continue;
            };
            let (path, span) = (entry.path, entry.span);
            let Some(buffer) = program.run_path_buf(path) else {
                let text = RunText::new(interner, program, path, "::");
                emit(
                    diags,
                    302,
                    span,
                    format_args!("path `{text}` cannot be resolved"),
                )?;
                return Err(Reported);
            };
            let outcome = resolve_full(
                interner,
                program,
                registry,
                module,
                buffer.as_slice(),
                span,
                diags,
            )?;
            let target = match outcome {
                Full::Item(def) => ImportTarget::Item(def),
                Full::Variant { adt, index } => ImportTarget::Variant { adt, index },
                Full::Builtin(id) => ImportTarget::Builtin(id),
                Full::Module(child) => ImportTarget::Module(child),
                Full::Namespace => ImportTarget::Namespace,
                Full::Local => {
                    let text = RunText::new(interner, program, path, "::");
                    emit(
                        diags,
                        302,
                        span,
                        format_args!("path `{text}` cannot be resolved"),
                    )?;
                    return Err(Reported);
                }
            };
            if let Some(entry) = program.imports.get_mut(index) {
                entry.target = Some(target);
            }
        }
    }
    Ok(())
}

/// Resolves a path from inside a module for expression or type
/// positions.
///
/// Single segment paths that name no import binding and no module
/// item resolve to the builtin the segment spells when the builtin
/// names close with one, and otherwise to [`Res::Local`]; the type
/// checker binds the local names or reports the missing name. Multi
/// segment paths that resolve to a module or a builtin namespace also
/// surface as [`Res::Local`], because those positions are not valid in
/// expression or type contexts.
///
/// # Errors
///
/// Returns [`Reported`] after recording a diagnostic for an
/// unresolvable path (code 302) or a private item access (code 304).
pub fn resolve_path(
    interner: &Interner,
    program: &Program,
    registry: &BuiltinRegistry,
    from_module: ModuleId,
    segments: &[Symbol],
    span: Span,
    diags: &mut Diagnostics,
) -> Result<Res, Reported> {
    match resolve_full(
        interner,
        program,
        registry,
        from_module,
        segments,
        span,
        diags,
    )? {
        Full::Item(def) => Ok(Res::Item(def)),
        Full::Variant { adt, index } => Ok(Res::Variant { adt, index }),
        Full::Builtin(id) => Ok(Res::Builtin(id)),
        Full::Module(_) | Full::Namespace | Full::Local => Ok(Res::Local),
    }
}

/// The shared resolution walk behind the public entry points.
///
/// # How It Works
///
/// A single segment binds to an import binding, then an item of the
/// starting module, then the builtin the segment spells, and otherwise
/// marks a local. A multi segment path binds its first segment in
/// this order: an import binding, an item of the starting module, a
/// child module of the starting module, a top level module of the
/// root, a builtin root name, and a builtin type name, whose
/// associated functions the type checker resolves. The remaining
/// segments then walk modules and items or complete through the
/// builtin registry.
fn resolve_full(
    interner: &Interner,
    program: &Program,
    registry: &BuiltinRegistry,
    from_module: ModuleId,
    segments: &[Symbol],
    span: Span,
    diags: &mut Diagnostics,
) -> Result<Full, Reported> {
    if program.module_data(from_module).is_none() {
        let walk = Walk {
            interner,
            program,
            registry,
            from_module,
            full: segments,
            span,
        };
        return Err(walk.report_unresolved(diags));
    }
    let Some((&first, rest)) = segments.split_first() else {
        let walk = Walk {
            interner,
            program,
            registry,
            from_module,
            full: segments,
            span,
        };
        return Err(walk.report_unresolved(diags));
    };
    if rest.is_empty() {
        if let Some(entry) = program.import_binding(from_module, first)
            && let Some(target) = entry.target
        {
            return Ok(match target {
                ImportTarget::Item(def) => Full::Item(def),
                ImportTarget::Variant { adt, index } => Full::Variant { adt, index },
                ImportTarget::Builtin(id) => Full::Builtin(id),
                ImportTarget::Module(module) => Full::Module(module),
                ImportTarget::Namespace => Full::Namespace,
            });
        }
        if let Some(def) = program.def_in_module(from_module, first) {
            return Ok(Full::Item(def));
        }
        // The builtin names close the implicit prelude scope: a bare
        // segment that spells one names the builtin itself, so the
        // builtins are in scope without an import and every explicit
        // name shadows them.
        if let Some(id) = registry.lookup_bare(Program::name(interner, first)) {
            return Ok(Full::Builtin(id));
        }
        return Ok(Full::Local);
    }
    let walk = Walk {
        interner,
        program,
        registry,
        from_module,
        full: segments,
        span,
    };
    if let Some(entry) = program.import_binding(from_module, first)
        && let Some(target) = entry.target
    {
        return match target {
            ImportTarget::Item(def) => walk.finish_item(diags, def, rest),
            ImportTarget::Module(module) => walk.walk_module(diags, module, rest),
            // A builtin type head carries associated functions the
            // type checker resolves from the path; a builtin function
            // accepts no continuation.
            ImportTarget::Builtin(id) if is_builtin_type(id) => Ok(Full::Builtin(id)),
            ImportTarget::Builtin(_) | ImportTarget::Variant { .. } => {
                Err(walk.report_unresolved(diags))
            }
            ImportTarget::Namespace => {
                let Some(mut buffer) = program.run_path_buf(entry.path) else {
                    return Err(walk.report_unresolved(diags));
                };
                for &symbol in rest {
                    buffer.push(symbol);
                }
                if buffer.overflowed() {
                    return Err(walk.report_unresolved(diags));
                }
                walk.builtin_or_namespace(diags, buffer.as_slice())
            }
        };
    }
    if let Some(def) = program.def_in_module(from_module, first) {
        return walk.finish_item(diags, def, rest);
    }
    // A child module of the starting module names the module itself,
    // so an inline module of the current file serves its items, and
    // the walk reports the visibility of a private item with its own
    // code.
    if let Some(module) = program.child_module(from_module, first) {
        return walk.walk_module(diags, module, rest);
    }
    if let Some(module) = program.child_module(program.root_module(), first) {
        return walk.walk_module(diags, module, rest);
    }
    if registry.is_builtin_root(Program::name(interner, first)) {
        return walk.builtin_or_namespace(diags, segments);
    }
    // A bare builtin type head, such as `SystemAllocator` of
    // `SystemAllocator::new`, reaches the type checker with the path
    // intact, so the associated function resolves there.
    if let Some(id) = registry.lookup_bare(Program::name(interner, first))
        && is_builtin_type(id)
    {
        return Ok(Full::Builtin(id));
    }
    Err(walk.report_unresolved(diags))
}

/// Registers the module declaration of one file in the tree.
///
/// # How It Works
///
/// The declared path is walked from the root. Missing nodes are
/// created as intermediates, and the final node is rejected with code
/// 301 when another file already owns it. A final node that exists
/// without an owner was created as an intermediate of another
/// declaration and is adopted by this file.
fn register_module(
    interner: &Interner,
    program: &mut Program,
    file: FileId,
    ast: &AstOutput,
    diags: &mut Diagnostics,
) -> Result<ModuleId, Reported> {
    let path = ast.module_path;
    if path.is_empty() {
        emit(
            diags,
            301,
            Span::point(file, 0),
            format_args!("a source file must declare a module path"),
        )?;
        return Err(Reported);
    }
    let total = path.len();
    let mut current = program.root_module();
    for (position, (_, segment)) in ast.module_symbols.iter_list(path).enumerate() {
        let last = u32::try_from(position).is_ok_and(|position| position + 1 == total);
        if let Some(child) = program.child_module(current, *segment) {
            current = child;
            if last {
                let already_owned = program
                    .module_data(current)
                    .is_some_and(|data| data.file.is_some());
                if already_owned {
                    let run = program.module_data(current).map_or(path, |data| data.path);
                    emit(
                        diags,
                        301,
                        Span::point(file, 0),
                        format_args!(
                            "module `{}` is declared by another file",
                            RunText::new(interner, program, run, ".")
                        ),
                    )?;
                    return Err(Reported);
                }
                if let Some(data) = program.module_data_mut(current) {
                    data.file = Some(file);
                }
            }
        } else {
            let parent = program.module_path_buf(current);
            if parent
                .as_ref()
                .is_some_and(|buffer| buffer.as_slice().len() >= MAX_PATH_SEGMENTS)
            {
                return Err(arena_failed(
                    diags,
                    Span::point(file, 0),
                    ArenaError::CapacityExceeded {
                        limit: path_segment_limit(),
                    },
                ));
            }
            let start = program.symbols.next_index();
            let mut count = 0u32;
            if let Some(parent_path) = parent {
                for &symbol in parent_path.as_slice() {
                    program
                        .symbols
                        .try_push(symbol)
                        .map_err(|error| arena_failed(diags, Span::point(file, 0), error))?;
                    count += 1;
                }
            }
            program
                .symbols
                .try_push(*segment)
                .map_err(|error| arena_failed(diags, Span::point(file, 0), error))?;
            count += 1;
            let empty_items = List::<DefId>::from_positions(program.def_runs.next_index(), 0);
            let empty_imports =
                List::<Index<ImportEntry>>::from_positions(program.import_runs.next_index(), 0);
            let empty_children =
                List::<(Symbol, ModuleId)>::from_positions(program.child_runs.next_index(), 0);
            let child = program
                .modules
                .try_push(ModuleData {
                    path: List::from_positions(start, count),
                    file: if last { Some(file) } else { None },
                    items: empty_items,
                    imports: empty_imports,
                    children: empty_children,
                })
                .map_err(|error| arena_failed(diags, Span::point(file, 0), error))?;
            let child_id = child.position();
            let no_children =
                List::<(Symbol, ModuleId)>::from_positions(program.child_runs.next_index(), 0);
            let existing = program
                .module_data(current)
                .map_or(no_children, |data| data.children);
            let children = append_run(&mut program.child_runs, existing, (*segment, child_id))
                .map_err(|error| arena_failed(diags, Span::point(file, 0), error))?;
            if let Some(data) = program.module_data_mut(current) {
                data.children = children;
            }
            current = child_id;
        }
    }
    Ok(current)
}

/// Registers the items of one file.
// The item walk mirrors the declaration vocabulary in one place; each
// branch is a short table entry, so the length is deliberate.
#[allow(clippy::too_many_lines)]
fn register_items(
    interner: &Interner,
    program: &mut Program,
    file: FileId,
    module: ModuleId,
    ast: &AstOutput,
    items: List<Item>,
    diags: &mut Diagnostics,
) -> Result<(), Reported> {
    for (item_index, item) in ast.items_arena.iter_list(items) {
        match item.kind {
            ItemKind::Fn(inner) => {
                register_def(
                    interner,
                    program,
                    module,
                    DefData {
                        name: inner.name.sym,
                        span: inner.name.span,
                        visibility: inner.visibility,
                        module,
                        kind: DefKind::Fn {
                            file,
                            item: item_index,
                        },
                    },
                    item.span,
                    diags,
                )?;
            }
            ItemKind::Struct(inner) => {
                register_def(
                    interner,
                    program,
                    module,
                    DefData {
                        name: inner.name.sym,
                        span: inner.name.span,
                        visibility: inner.visibility,
                        module,
                        kind: DefKind::Struct {
                            file,
                            item: item_index,
                        },
                    },
                    item.span,
                    diags,
                )?;
            }
            ItemKind::Enum(inner) => {
                let def = register_def(
                    interner,
                    program,
                    module,
                    DefData {
                        name: inner.name.sym,
                        span: inner.name.span,
                        visibility: inner.visibility,
                        module,
                        kind: DefKind::Enum {
                            file,
                            item: item_index,
                        },
                    },
                    item.span,
                    diags,
                )?;
                for (ordinal, variant) in ast.variant_defs.iter_list(inner.variants) {
                    program
                        .variants
                        .try_push(VariantEntry {
                            adt: def,
                            name: variant.name.sym,
                            index: ordinal.position(),
                        })
                        .map_err(|error| arena_failed(diags, variant.span, error))?;
                }
            }
            ItemKind::Trait(inner) => {
                register_def(
                    interner,
                    program,
                    module,
                    DefData {
                        name: inner.name.sym,
                        span: inner.name.span,
                        visibility: inner.visibility,
                        module,
                        kind: DefKind::Trait {
                            file,
                            item: item_index,
                        },
                    },
                    item.span,
                    diags,
                )?;
            }
            ItemKind::Const(inner) => {
                register_def(
                    interner,
                    program,
                    module,
                    DefData {
                        name: inner.name.sym,
                        span: inner.name.span,
                        visibility: inner.visibility,
                        module,
                        kind: DefKind::Const {
                            file,
                            item: item_index,
                        },
                    },
                    item.span,
                    diags,
                )?;
            }
            ItemKind::Impl(inner) => {
                if let Some(name) = impl_name_symbol(ast, &inner) {
                    let span = inner.span;
                    push_anonymous(
                        program,
                        DefData {
                            name,
                            span,
                            visibility: Visibility::Private,
                            module,
                            kind: DefKind::Impl {
                                file,
                                item: item_index,
                            },
                        },
                        diags,
                    )?;
                }
            }
            ItemKind::Use(inner) => {
                register_use(interner, program, module, ast, &inner, diags)?;
            }
            ItemKind::Module(inner) => {
                // The declarations of an inline module body belong to a
                // nested module of the program tree: the child module
                // is declared under the current module, and the body
                // registers into it, so module qualified paths resolve
                // through the tree and its visibility rule applies.
                let child = program
                    .declare_nested_module(module, inner.name.sym)
                    .map_err(|error| arena_failed(diags, item.span, error))?;
                register_items(interner, program, file, child, ast, inner.items, diags)?;
            }
        }
    }
    Ok(())
}

/// Registers one named definition in a module.
///
/// # How It Works
///
/// The name must be free in the module: neither an item nor an import
/// binding may already hold it. The definition is pushed into the
/// definition arena and its identifier is appended to the item list of
/// the module.
///
/// # Errors
///
/// Returns [`Reported`] after recording code 303 for a duplicate name
/// or code 800 for a storage failure.
fn register_def(
    interner: &Interner,
    program: &mut Program,
    module: ModuleId,
    data: DefData,
    span: Span,
    diags: &mut Diagnostics,
) -> Result<DefId, Reported> {
    if program.name_taken(module, data.name) {
        emit(
            diags,
            303,
            span,
            format_args!(
                "name `{}` is declared twice in this module",
                Program::name(interner, data.name)
            ),
        )?;
        return Err(Reported);
    }
    let name_span = data.span;
    let def = program
        .defs
        .try_push(data)
        .map_err(|error| arena_failed(diags, name_span, error))?;
    let empty = List::<DefId>::from_positions(program.def_runs.next_index(), 0);
    let items = program.module_data(module).map_or(empty, |data| data.items);
    let items = append_run(&mut program.def_runs, items, def)
        .map_err(|error| arena_failed(diags, span, error))?;
    if let Some(module_data) = program.module_data_mut(module) {
        module_data.items = items;
    }
    Ok(def)
}

/// Stores an anonymous definition that occupies no module name.
///
/// Implementation blocks register this way: the definition carries the
/// file and item coordinates so later phases can find every block by
/// scanning the public definition arena, while the module name space
/// stays untouched.
fn push_anonymous(
    program: &mut Program,
    data: DefData,
    diags: &mut Diagnostics,
) -> Result<(), Reported> {
    let span = data.span;
    program
        .defs
        .try_push(data)
        .map_err(|error| arena_failed(diags, span, error))?;
    Ok(())
}

/// Derives a display name for one implementation block.
///
/// The name comes from the first segment of the implemented type path
/// or, for trait implementations, the trait path. The definition is
/// anonymous, so the choice only affects diagnostics. An inherent
/// implementation on a non path type has no derivable name and is
/// not registered, which is a documented limitation for that
/// pathological shape.
fn impl_name_symbol(ast: &AstOutput, inner: &ImplItem) -> Option<Symbol> {
    let path = inner.target.or(inner.trait_path)?;
    let node = ast.paths.get(path)?;
    let (_, segment) = ast.idents.iter_list(node.segments).next()?;
    Some(segment.sym)
}

/// The data of one import binding being recorded.
struct BindingData {
    /// The path segments before the bound name, over the file ident
    /// arena.
    prefix: List<Ident>,
    /// The final imported segment, or `None` when the prefix already
    /// ends with it.
    extra: Option<Symbol>,
    /// The bound name.
    name: Symbol,
}

/// Records the import bindings of one use declaration.
///
/// The parser normalizes the three import forms so that every binding
/// is a name plus a full path: `use a::b;` binds `b` to `a::b`,
/// `use a::b::{c, d as e};` binds `c` to `a::b::c` and `e` to
/// `a::b::d`, and `use a::b as c;` binds `c` to `a::b`.
fn register_use(
    interner: &Interner,
    program: &mut Program,
    module: ModuleId,
    ast: &AstOutput,
    use_item: &UseItem,
    diags: &mut Diagnostics,
) -> Result<(), Reported> {
    // The parser always stores the path node of a use declaration, so
    // the lookup can only fail on a structural defect.
    let Some(path) = ast.paths.get(use_item.path) else {
        return Ok(());
    };
    match use_item.items {
        UseItems::LastSegment => {
            let Some(bound) = last_segment_symbol(ast, path.segments) else {
                return Ok(());
            };
            let binding = BindingData {
                prefix: path.segments,
                extra: None,
                name: bound,
            };
            append_binding(
                interner,
                program,
                module,
                ast,
                &binding,
                use_item.span,
                diags,
            )?;
        }
        UseItems::Selection(selection) => {
            for (_, binding) in ast.use_bindings.iter_list(selection) {
                let binding = match *binding {
                    UseBinding::Name(ident) => BindingData {
                        prefix: path.segments,
                        extra: Some(ident.sym),
                        name: ident.sym,
                    },
                    UseBinding::Renamed { name, alias } => BindingData {
                        prefix: path.segments,
                        extra: Some(name.sym),
                        name: alias.sym,
                    },
                };
                append_binding(
                    interner,
                    program,
                    module,
                    ast,
                    &binding,
                    use_item.span,
                    diags,
                )?;
            }
        }
    }
    Ok(())
}

/// Returns the final segment of a path.
fn last_segment_symbol(ast: &AstOutput, segments: List<Ident>) -> Option<Symbol> {
    let mut last = None;
    for (_, segment) in ast.idents.iter_list(segments) {
        last = Some(segment.sym);
    }
    last
}

/// Records one import binding of a module.
///
/// # How It Works
///
/// The bound name must be free in the module. The full path is stored
/// as a symbol run, the binding is pushed into the import arena, and
/// its position is appended to the import list of the module. The
/// target stays unset until [`finish_imports`] resolves it.
///
/// # Errors
///
/// Returns [`Reported`] after recording code 303 for a duplicate name
/// or code 800 for a storage failure.
fn append_binding(
    interner: &Interner,
    program: &mut Program,
    module: ModuleId,
    ast: &AstOutput,
    binding: &BindingData,
    span: Span,
    diags: &mut Diagnostics,
) -> Result<(), Reported> {
    if program.name_taken(module, binding.name) {
        emit(
            diags,
            303,
            span,
            format_args!(
                "name `{}` is declared twice in this module",
                Program::name(interner, binding.name)
            ),
        )?;
        return Err(Reported);
    }
    let start = program.symbols.next_index();
    let mut count = 0u32;
    for (_, segment) in ast.idents.iter_list(binding.prefix) {
        program
            .symbols
            .try_push(segment.sym)
            .map_err(|error| arena_failed(diags, span, error))?;
        count += 1;
    }
    if let Some(extra) = binding.extra {
        program
            .symbols
            .try_push(extra)
            .map_err(|error| arena_failed(diags, span, error))?;
        count += 1;
    }
    let entry = program
        .imports
        .try_push(ImportEntry {
            name: binding.name,
            path: List::from_positions(start, count),
            span,
            target: None,
        })
        .map_err(|error| arena_failed(diags, span, error))?;
    let empty = List::<Index<ImportEntry>>::from_positions(program.import_runs.next_index(), 0);
    let imports = program
        .module_data(module)
        .map_or(empty, |data| data.imports);
    let imports = append_run(&mut program.import_runs, imports, entry)
        .map_err(|error| arena_failed(diags, span, error))?;
    if let Some(data) = program.module_data_mut(module) {
        data.imports = imports;
    }
    Ok(())
}

/// Translates a session path into registry symbols.
///
/// # How It Works
///
/// The registry compares symbols of its own interner, so every segment
/// is resolved to its name in the session interner and re-interned in
/// the registry through [`BuiltinRegistry::segment`]. A segment whose
/// name no registered builtin path contains makes the whole
/// translation fail: such a path can name neither a builtin nor a
/// namespace prefix of one, because every prefix of a registered path
/// consists of registered segment names.
///
/// # Returns
///
/// The translated path, or `None` when the path is empty, exceeds the
/// buffer bound, or contains an unknown segment name.
fn registry_path(
    interner: &Interner,
    registry: &BuiltinRegistry,
    segments: &[Symbol],
) -> Option<RegistryPath> {
    if segments.is_empty() || segments.len() > MAX_PATH_SEGMENTS {
        return None;
    }
    let first = registry.segment(Program::name(interner, segments[0]))?;
    let mut path = RegistryPath::new(first);
    for &symbol in &segments[1..] {
        let translated = registry.segment(Program::name(interner, symbol))?;
        path.push(translated);
    }
    Some(path)
}

/// Records an error and maps a storage failure of the collector to the
/// sentinel.
///
/// When the diagnostics collector itself rejects the entry, the
/// compiler can no longer report, so the sentinel is returned without
/// a second attempt.
fn emit(
    diags: &mut Diagnostics,
    code: u32,
    span: Span,
    message: fmt::Arguments<'_>,
) -> Result<(), Reported> {
    diags.error(code, span, message).map_err(|_| Reported)
}

/// Records a storage failure as a driver class error and returns the
/// sentinel.
///
/// The recorded message carries the arena failure, so the rendered
/// diagnostic names the failing storage operation. When the collector
/// also rejects this entry, the sentinel is returned regardless.
fn arena_failed(diags: &mut Diagnostics, span: Span, error: ArenaError) -> Reported {
    let _ = diags.error(
        800,
        span,
        format_args!("resolution storage failed: {error}"),
    );
    Reported
}

/// Renders a symbol slice with `::` separators for diagnostics.
struct SliceText<'p> {
    /// The session interner that resolves the symbols.
    interner: &'p Interner,
    /// The symbols to render.
    symbols: &'p [Symbol],
}

impl<'p> SliceText<'p> {
    /// Creates the renderer for one symbol slice.
    fn new(interner: &'p Interner, symbols: &'p [Symbol]) -> Self {
        SliceText { interner, symbols }
    }
}

impl fmt::Display for SliceText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (position, symbol) in self.symbols.iter().enumerate() {
            if position > 0 {
                f.write_str("::")?;
            }
            f.write_str(Program::name(self.interner, *symbol))?;
        }
        Ok(())
    }
}

/// Renders a stored symbol run with a configurable separator for
/// diagnostics.
struct RunText<'p> {
    /// The session interner that resolves the symbols.
    interner: &'p Interner,
    /// The program that stores the symbol runs.
    program: &'p Program,
    /// The symbol run to render.
    run: List<Symbol>,
    /// The separator between segments.
    separator: &'static str,
}

impl<'p> RunText<'p> {
    /// Creates the renderer for one symbol run.
    fn new(
        interner: &'p Interner,
        program: &'p Program,
        run: List<Symbol>,
        separator: &'static str,
    ) -> Self {
        RunText {
            interner,
            program,
            run,
            separator,
        }
    }
}

impl fmt::Display for RunText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (position, (_, symbol)) in self.program.symbols.iter_list(self.run).enumerate() {
            if position > 0 {
                f.write_str(self.separator)?;
            }
            f.write_str(Program::name(self.interner, *symbol))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins::BuiltinRegistry;
    use invar_diagnostics::SourceMap;
    use invar_frontend::parser::parse_file;

    /// One parsed file of a test program.
    struct Parsed {
        /// The registered file.
        file: FileId,
        /// The parsed tree.
        ast: AstOutput,
    }

    /// Parses one source file of a test program.
    fn parse(
        interner: &mut Interner,
        diags: &mut Diagnostics,
        sources: &mut SourceMap,
        name: &str,
        source: &str,
    ) -> Parsed {
        let file = sources.register(name, source).expect("file registers");
        let ast = parse_file(file, source, interner, diags).expect("source parses");
        Parsed { file, ast }
    }

    /// Resolves one parsed file of the test program.
    fn resolve(
        interner: &Interner,
        program: &mut Program,
        registry: &BuiltinRegistry,
        parsed: &Parsed,
        diags: &mut Diagnostics,
    ) -> Result<ModuleId, Reported> {
        resolve_file(interner, program, registry, parsed.file, &parsed.ast, diags)
    }

    /// Resolves a path of names from a module.
    fn resolve_names(
        interner: &Interner,
        program: &Program,
        registry: &BuiltinRegistry,
        module: ModuleId,
        file: FileId,
        names: &[&str],
        diags: &mut Diagnostics,
    ) -> Result<Res, Reported> {
        let (buffer, len) = segments(interner, names);
        resolve_path(
            interner,
            program,
            registry,
            module,
            &buffer[..len],
            Span::point(file, 0),
            diags,
        )
    }

    /// Interns every path name a test will query, so the `sym` helper
    /// resolves each name the sources share.
    fn preintern(interner: &mut Interner, names: &[&str]) {
        for name in names {
            interner
                .intern(name)
                .expect("interning a test name succeeds");
        }
    }

    /// Returns the symbol of a name that the sources interned.
    fn sym(interner: &Interner, name: &str) -> Symbol {
        interner
            .lookup(name)
            .expect("the sources interned the name")
    }

    /// Builds the segment slice for a path of at most eight names.
    fn segments(interner: &Interner, names: &[&str]) -> ([Symbol; 8], usize) {
        if names.is_empty() {
            return ([Symbol::from_ordinal(0); 8], 0);
        }
        let first = sym(interner, names[0]);
        let mut buffer = [first; 8];
        for (position, name) in names.iter().enumerate() {
            buffer[position] = sym(interner, name);
        }
        (buffer, names.len())
    }

    /// Renders every recorded diagnostic to text for assertions.
    fn rendered(diags: &Diagnostics, sources: &SourceMap) -> String {
        let mut out = String::new();
        diags.render(sources, &mut out).expect("rendering succeeds");
        out
    }

    /// Modules register in the tree and definitions become findable.
    #[test]
    fn modules_register_in_the_tree() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let first = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nfn helper() -> i32 { 0 }\nconst LIMIT: i32 = 7;\n",
        );
        let second = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "net.iv",
            "mod app.net;\nfn deep() -> i32 { 1 }\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        let app = resolve(&interner, &mut program, &registry, &first, &mut diags)
            .expect("first file resolves");
        let net = resolve(&interner, &mut program, &registry, &second, &mut diags)
            .expect("second file resolves");
        assert_eq!(program.root_module(), 0);
        assert_eq!(program.module_count(), 3);
        assert_ne!(app, net);
        assert!(
            program
                .def_in_module(app, sym(&interner, "helper"))
                .is_some()
        );
        let limit = program
            .def_in_module(app, sym(&interner, "LIMIT"))
            .expect("constant registers");
        assert_eq!(program.def(limit).map(|data| data.module), Some(app));
        assert!(program.def_in_module(net, sym(&interner, "deep")).is_some());
        assert!(program.def_in_module(app, sym(&interner, "deep")).is_none());
        assert_eq!(Program::name(&interner, sym(&interner, "helper")), "helper");
    }

    /// Two files that declare the same full path are rejected.
    #[test]
    fn duplicate_full_module_path_fails() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let first = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "a.iv",
            "mod app.dup;\nfn one() -> i32 { 0 }\n",
        );
        let second = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "b.iv",
            "mod app.dup;\nfn two() -> i32 { 1 }\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        resolve(&interner, &mut program, &registry, &first, &mut diags)
            .expect("first file resolves");
        let outcome = resolve(&interner, &mut program, &registry, &second, &mut diags);
        assert!(outcome.is_err());
        assert!(diags.has_errors());
        let text = rendered(&diags, &sources);
        assert!(text.contains("error[IVE301]"));
        assert!(text.contains("module `app.dup` is declared by another file"));
    }

    /// A module created as an intermediate is finalized by a longer
    /// declaration of another file.
    #[test]
    fn intermediate_modules_are_shared() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let short = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "short.iv",
            "mod app.inner;\nfn short() -> i32 { 0 }\n",
        );
        let long = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "long.iv",
            "mod app.inner.deep;\nfn long() -> i32 { 1 }\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        resolve(&interner, &mut program, &registry, &short, &mut diags)
            .expect("short file resolves");
        let deep = resolve(&interner, &mut program, &registry, &long, &mut diags)
            .expect("long file resolves");
        assert_eq!(program.module_count(), 4);
        assert!(
            program
                .def_in_module(deep, sym(&interner, "long"))
                .is_some()
        );
        assert!(!diags.has_errors());
    }

    /// The plain import form binds the final path segment.
    #[test]
    fn plain_import_resolves_to_item() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let library = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "lib.iv",
            "mod lib;\npub fn helper() -> i32 { 0 }\n",
        );
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse lib::helper;\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        let lib_module = resolve(&interner, &mut program, &registry, &library, &mut diags)
            .expect("library resolves");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        finish_imports(&interner, &mut program, &registry, &mut diags).expect("imports resolve");
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["helper"],
            &mut diags,
        )
        .expect("import resolves");
        let helper = program
            .def_in_module(lib_module, sym(&interner, "helper"))
            .expect("helper registers");
        assert_eq!(outcome, Res::Item(helper));
    }

    /// Selection and alias import forms bind the selected names.
    #[test]
    fn selection_and_alias_imports_resolve() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let library = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "lib.iv",
            "mod lib;\npub fn alpha() -> i32 { 0 }\npub fn beta() -> i32 { 1 }\npub fn helper() -> i32 { 2 }\n",
        );
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse lib::{alpha as a, beta};\nuse lib::helper as h;\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        let lib_module = resolve(&interner, &mut program, &registry, &library, &mut diags)
            .expect("library resolves");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        finish_imports(&interner, &mut program, &registry, &mut diags).expect("imports resolve");
        for (bound, target) in [("a", "alpha"), ("beta", "beta"), ("h", "helper")] {
            let outcome = resolve_names(
                &interner,
                &program,
                &registry,
                app_module,
                app.file,
                &[bound],
                &mut diags,
            )
            .expect("binding resolves");
            let wanted = program
                .def_in_module(lib_module, sym(&interner, target))
                .expect("target registers");
            assert_eq!(outcome, Res::Item(wanted));
        }
    }

    /// Imported enums resolve variants through their binding.
    #[test]
    fn imported_enum_variants_resolve() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let library = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "lib.iv",
            "mod lib;\npub enum Status { Idle, Active }\n",
        );
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse lib::Status;\nuse lib::Status::Idle;\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        let lib_module = resolve(&interner, &mut program, &registry, &library, &mut diags)
            .expect("library resolves");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        finish_imports(&interner, &mut program, &registry, &mut diags).expect("imports resolve");
        let status = program
            .def_in_module(lib_module, sym(&interner, "Status"))
            .expect("enum registers");
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["Status", "Active"],
            &mut diags,
        )
        .expect("variant resolves");
        assert_eq!(
            outcome,
            Res::Variant {
                adt: status,
                index: 1
            }
        );
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["Idle"],
            &mut diags,
        )
        .expect("variant binding resolves");
        assert_eq!(
            outcome,
            Res::Variant {
                adt: status,
                index: 0
            }
        );
    }

    /// Duplicate names in one module are rejected, both between items
    /// and between an item and an import binding.
    #[test]
    fn duplicate_names_fail() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let twice = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "twice.iv",
            "mod twice;\nfn f() -> i32 { 0 }\nfn f() -> i32 { 1 }\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        let outcome = resolve(&interner, &mut program, &registry, &twice, &mut diags);
        assert!(outcome.is_err());
        let text = rendered(&diags, &sources);
        assert!(text.contains("error[IVE303]"));
        assert!(text.contains("name `f` is declared twice in this module"));

        let mut diags = Diagnostics::new();
        let library = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "lib.iv",
            "mod lib;\npub fn g() -> i32 { 0 }\n",
        );
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse lib::g;\nfn g() -> i32 { 1 }\n",
        );
        let mut program = Program::new().expect("program builds");
        resolve(&interner, &mut program, &registry, &library, &mut diags)
            .expect("library resolves");
        let outcome = resolve(&interner, &mut program, &registry, &app, &mut diags);
        assert!(outcome.is_err());
        assert!(rendered(&diags, &sources).contains("error[IVE303]"));
    }

    /// Private items of another module are rejected, both through
    /// imports and through direct paths.
    #[test]
    fn private_items_are_rejected_across_modules() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let library = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "lib.iv",
            "mod lib;\nfn secret() -> i32 { 0 }\n",
        );
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse lib::secret;\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        resolve(&interner, &mut program, &registry, &library, &mut diags)
            .expect("library resolves");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        let outcome = finish_imports(&interner, &mut program, &registry, &mut diags);
        assert!(outcome.is_err());
        let text = rendered(&diags, &sources);
        assert!(text.contains("error[IVE304]"));
        assert!(text.contains("`secret` is private to its module"));
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["lib", "secret"],
            &mut diags,
        );
        assert!(outcome.is_err());
        assert_eq!(
            rendered(&diags, &sources).matches("error[IVE304]").count(),
            2
        );
    }

    /// Public and crate visible items import across modules, and
    /// private items resolve inside their own module.
    #[test]
    fn visible_items_import_across_modules() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let library = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "lib.iv",
            "mod lib;\npub fn open() -> i32 { 0 }\npub(crate) fn shared() -> i32 { 1 }\nfn local() -> i32 { 2 }\n",
        );
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse lib::open;\nuse lib::shared;\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        let lib_module = resolve(&interner, &mut program, &registry, &library, &mut diags)
            .expect("library resolves");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        finish_imports(&interner, &mut program, &registry, &mut diags).expect("imports resolve");
        for name in ["open", "shared"] {
            let outcome = resolve_names(
                &interner,
                &program,
                &registry,
                app_module,
                app.file,
                &[name],
                &mut diags,
            )
            .expect("import resolves");
            assert!(matches!(outcome, Res::Item(_)));
        }
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            lib_module,
            library.file,
            &["local"],
            &mut diags,
        )
        .expect("local item resolves");
        assert!(matches!(outcome, Res::Item(_)));
        assert!(!diags.has_errors());
    }

    /// Canonical builtin paths resolve from any module.
    #[test]
    fn builtin_paths_resolve() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nfn main() -> i32 { 0 }\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        preintern(
            &mut interner,
            &[
                "core",
                "alloc",
                "SystemAllocator",
                "std",
                "collections",
                "Vec",
                "marker",
                "Copy",
            ],
        );
        let mut program = Program::new().expect("program builds");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        let cases = [
            (
                ["core", "alloc", "SystemAllocator"].as_slice(),
                BuiltinId::SystemAllocator,
            ),
            (["std", "collections", "Vec"].as_slice(), BuiltinId::Vec),
            (["core", "marker", "Copy"].as_slice(), BuiltinId::Copy),
        ];
        for (names, wanted) in cases {
            let outcome = resolve_names(
                &interner, &program, &registry, app_module, app.file, names, &mut diags,
            )
            .expect("builtin resolves");
            assert_eq!(outcome, Res::Builtin(wanted));
        }
    }

    /// Namespace imports complete through the builtin registry when no
    /// user module provides the path.
    #[test]
    fn builtin_namespace_imports_complete() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse core::alloc;\nuse std::io;\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        preintern(&mut interner, &["SystemAllocator", "println"]);
        let mut program = Program::new().expect("program builds");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        finish_imports(&interner, &mut program, &registry, &mut diags).expect("imports resolve");
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["alloc", "SystemAllocator"],
            &mut diags,
        )
        .expect("namespace completes");
        assert_eq!(outcome, Res::Builtin(BuiltinId::SystemAllocator));
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["io", "println"],
            &mut diags,
        )
        .expect("namespace completes");
        assert_eq!(outcome, Res::Builtin(BuiltinId::Println));
    }

    /// A user module that shadows a builtin namespace completes
    /// through the registry.
    #[test]
    fn module_walk_completes_builtin() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let prelude = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "std_io.iv",
            "mod std.io;\npub fn note() -> i32 { 0 }\n",
        );
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse std::io;\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        preintern(&mut interner, &["println", "Vec"]);
        let mut program = Program::new().expect("program builds");
        resolve(&interner, &mut program, &registry, &prelude, &mut diags)
            .expect("prelude resolves");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        finish_imports(&interner, &mut program, &registry, &mut diags).expect("imports resolve");
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["io", "println"],
            &mut diags,
        )
        .expect("walk completes");
        assert_eq!(outcome, Res::Builtin(BuiltinId::Println));
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["std", "io", "println"],
            &mut diags,
        )
        .expect("full walk completes");
        assert_eq!(outcome, Res::Builtin(BuiltinId::Println));
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["std", "io", "note"],
            &mut diags,
        )
        .expect("user item resolves");
        assert!(matches!(outcome, Res::Item(_)));
    }

    /// Enum variants resolve in the declaring module and unknown
    /// variants are rejected.
    #[test]
    fn enum_variants_resolve_in_declaring_module() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nenum Status { Idle, Active }\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        preintern(&mut interner, &["Active", "Bogus"]);
        let mut program = Program::new().expect("program builds");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        let status = program
            .def_in_module(app_module, sym(&interner, "Status"))
            .expect("enum registers");
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["Status", "Idle"],
            &mut diags,
        )
        .expect("variant resolves");
        assert_eq!(
            outcome,
            Res::Variant {
                adt: status,
                index: 0
            }
        );
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["Status", "Active"],
            &mut diags,
        )
        .expect("variant resolves");
        assert_eq!(
            outcome,
            Res::Variant {
                adt: status,
                index: 1
            }
        );
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["Status", "Bogus"],
            &mut diags,
        );
        assert!(outcome.is_err());
        assert!(rendered(&diags, &sources).contains("error[IVE302]"));
    }

    /// Unresolvable paths report code 302 with the rendered path, and
    /// unknown single segments mark locals.
    #[test]
    fn unresolvable_paths_report_the_path() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nfn main() -> i32 { 0 }\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        preintern(&mut interner, &["no", "such", "path", "undefined", "left"]);
        let mut program = Program::new().expect("program builds");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["no", "such", "path"],
            &mut diags,
        );
        assert!(outcome.is_err());
        let text = rendered(&diags, &sources);
        assert!(text.contains("error[IVE302]"));
        assert!(text.contains("path `no::such::path` cannot be resolved"));
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &["undefined"],
            &mut diags,
        )
        .expect("local marked");
        assert_eq!(outcome, Res::Local);
        let outcome = resolve_names(
            &interner,
            &program,
            &registry,
            app_module,
            app.file,
            &[],
            &mut diags,
        );
        assert!(outcome.is_err());
        assert_eq!(diags.len(), 2);
    }

    /// An unresolvable import reports code 302 with the rendered path.
    #[test]
    fn unresolvable_import_fails() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nuse no::such;\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        let outcome = finish_imports(&interner, &mut program, &registry, &mut diags);
        assert!(outcome.is_err());
        let text = rendered(&diags, &sources);
        assert!(text.contains("error[IVE302]"));
        assert!(text.contains("path `no::such` cannot be resolved"));
    }

    /// Structs, traits, and implementation blocks register: the struct
    /// and trait occupy module names, the implementation registers
    /// anonymously.
    #[test]
    fn structs_traits_and_impls_register() {
        let mut interner = Interner::new();
        let mut diags = Diagnostics::new();
        let mut sources = SourceMap::new();
        let app = parse(
            &mut interner,
            &mut diags,
            &mut sources,
            "app.iv",
            "mod app;\nstruct Point { x: i32, y: i32 }\nimpl Point { fn zero_x() -> i32 { 0 } }\ntrait Shape { fn area() -> i32; }\n",
        );
        let registry = BuiltinRegistry::new().expect("registry builds");
        let mut program = Program::new().expect("program builds");
        let app_module =
            resolve(&interner, &mut program, &registry, &app, &mut diags).expect("app resolves");
        let point = program
            .def_in_module(app_module, sym(&interner, "Point"))
            .expect("struct registers");
        assert!(
            program
                .def_in_module(app_module, sym(&interner, "Shape"))
                .is_some()
        );
        assert!(matches!(
            program.def(point).map(|data| data.kind),
            Some(DefKind::Struct { .. })
        ));
        let mut impls = 0;
        for (_, data) in program.defs.iter() {
            if matches!(data.kind, DefKind::Impl { .. }) {
                impls += 1;
                assert_eq!(data.module, app_module);
            }
        }
        assert_eq!(impls, 1);
        assert!(
            program
                .def_in_module(app_module, sym(&interner, "zero_x"))
                .is_none()
        );
        assert!(!diags.has_errors());
    }
}
