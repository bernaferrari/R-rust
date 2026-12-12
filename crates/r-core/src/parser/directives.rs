//! GNU gram.y keeps official source lines separate from physical lines.
//! Only srcrefs and diagnostics are remapped. Parse data and input
//! slicing always refer to the original source.
use super::{ParseError, Parser, RObject, ValueId};

pub(super) struct Directive {
    pub offset: usize,
    first: usize,
    line: usize,
    // Index of the directive that actually changed the filename. A bare
    // line number or repeated filename must preserve environment identity.
    file: Option<usize>,
    name: Option<Vec<u8>>,
    alias: Option<ValueId>,
}

pub(super) fn record(
    entries: &mut Vec<Directive>,
    source: &[char],
    offset: usize,
    line: usize,
    name: Option<Vec<u8>>,
) {
    let (previous, base, file) = entries
        .last()
        .map_or((0, 2, None), |d| (d.offset, d.first, d.file));
    // Count each input character at most once across all directives.
    let first = base
        + source[previous..offset]
            .iter()
            .filter(|&&ch| ch == '\n')
            .count();
    let changed = name.is_some() && file.is_none_or(|i| entries[i].name != name);
    entries.push(Directive {
        offset,
        first,
        line,
        file: if changed { Some(entries.len()) } else { file },
        name: if changed { name } else { None },
        alias: None,
    });
}

impl Parser<'_, '_> {
    fn directive(&self, physical: usize) -> Option<&Directive> {
        let end = self.directives.partition_point(|d| d.first <= physical);
        self.directives[..end].last()
    }

    pub(super) fn starts_directive_range(&self, physical: usize) -> bool {
        self.directive(physical)
            .is_some_and(|d| d.first == physical)
    }

    pub(super) fn directive_location<'a>(
        &'a self,
        physical: usize,
        fallback: &'a str,
    ) -> (usize, &'a str) {
        let Some(entry) = self.directive(physical) else {
            return (physical, fallback);
        };
        let name = entry
            .file
            .and_then(|i| self.directives[i].name.as_deref())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or(fallback);
        (entry.line.saturating_add(physical - entry.first), name)
    }

    pub(super) fn srcfile_for_line(&mut self, physical: usize) -> Result<ValueId, ParseError> {
        let Some(index) = self.directive(physical).and_then(|d| d.file) else {
            return Ok(self.srcfile);
        };
        if let Some(alias) = self.directives[index].alias {
            return Ok(alias);
        }
        // Construct aliases on demand: parse(n=...) stops at its last
        // consumed terminator even if the lexer already read later lines.
        let bytes = self.directives[index]
            .name
            .as_deref()
            .expect("filename directive");
        let key = self.interner.intern_symbol("filename");
        if self.directives[..index]
            .last()
            .is_none_or(|d| d.file.is_none())
            && let Some(binding) = crate::env::lookup_in_frame(self.heap, self.srcfile, key)
            && let Some(RObject::String(values)) = self.heap.object(binding.value)
            && values
                .first()
                .is_some_and(|&v| self.interner.string_bytes(v) == bytes)
        {
            self.directives[index].alias = Some(self.srcfile);
            return Ok(self.srcfile);
        }
        let name = self
            .interner
            .intern_retained_bytes(self.heap, bytes)
            .map_err(|_| self.allocation_error())?;
        let value = self.heap.alloc(RObject::String(vec![name]));
        let alias = crate::env::new_environment(self.heap, ValueId::EMPTY_ENV);
        let original = self.interner.intern_symbol("original");
        crate::env::define(self.heap, alias, key, value).map_err(|_| self.allocation_error())?;
        crate::env::define(self.heap, alias, original, self.srcfile)
            .map_err(|_| self.allocation_error())?;
        let class = self.heap.alloc(RObject::String(vec![
            self.interner.intern_string("srcfilealias"),
            self.interner.intern_string("srcfile"),
        ]));
        let alias = crate::prim::copy_with_attrib(self.heap, self.interner, alias, "class", class)
            .map_err(|_| self.allocation_error())?;
        self.directives[index].alias = Some(alias);
        Ok(alias)
    }
}
