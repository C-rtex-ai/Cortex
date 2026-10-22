# crates/cortex-application/src/context.rs

- Origin · enum · L14-L19 — pub enum Origin
- as_str · function · L22-L28 — pub fn as_str(self) -> &'static str
- Caller · enum · L33-L47 — pub enum Caller
- kind · function · L50-L56 — pub fn kind(&self) -> CallerKind
- describe · function · L60-L69 — pub(crate) fn describe(&self) -> String
- CallContext · struct · L76-L79 — pub struct CallContext
- DESKTOP · constant · L83-L86 — pub(crate) const DESKTOP: Self = Self
- new · function · L88-L90 — pub(crate) fn new(origin: Origin, caller: Caller) -> Self
- hook · function · L94-L99 — pub(crate) fn hook(origin: HookOrigin) -> Self
- hook_origin · function · L102-L107 — pub(crate) fn hook_origin(&self) -> Option<&HookOrigin>
- origin · function · L109-L111 — pub fn origin(&self) -> Origin
- caller · function · L113-L115 — pub fn caller(&self) -> &Caller
- reject_arguments · function · L123-L145 — pub fn reject_arguments(
