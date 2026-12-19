//! Stage 5b (Layout) — Target-Aware Type & Struct Memory Layout Engine.
//!
//! Computes C-ABI-compatible `sizeof`, `alignof`, byte field offsets, and Cranelift
//! scalar IR types for every Escrow [`Type`] and user-defined [`CoreStruct`].
//!
//! # Extendability
//! Future compound types (tuples, tagged enums/sum types, fixed-size arrays, slices,
//! monomorphized generic structs) plug in here without changing the CFG or borrow checker.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_ty_utils::layout` (`TyAndLayout`, `FieldsShape::Arbitrary`).

use cranelift_codegen::ir::types;

use crate::sema::core_tree::{CoreStruct, StructId, Type};

/// Memory layout of one field inside a heap-allocated struct.
#[derive(Debug, Clone)]
pub struct FieldLayout {
    pub name: String,
    pub ty: Type,
    pub offset: u32,
    pub size: u32,
    pub align: u32,
}

/// Complete byte layout of a user-defined struct.
#[derive(Debug, Clone)]
pub struct StructLayout {
    pub id: StructId,
    pub name: String,
    pub size: u32,
    pub align: u32,
    pub fields: Vec<FieldLayout>,
}

impl StructLayout {
    pub fn field(&self, name: &str) -> Option<&FieldLayout> {
        self.fields.iter().find(|f| f.name == name)
    }
}

/// Target-parameterized layout table shared across all functions in a compilation unit.
#[derive(Debug, Clone)]
pub struct LayoutEngine {
    pub ptr_type: types::Type,
    pub ptr_size: u32,
    structs: Vec<StructLayout>,
}

impl LayoutEngine {
    pub fn new(ptr_type: types::Type, core_structs: &[CoreStruct]) -> Self {
        let ptr_size = ptr_type.bytes();
        let mut engine = Self {
            ptr_type,
            ptr_size,
            structs: Vec::with_capacity(core_structs.len()),
        };

        for s in core_structs {
            let layout = engine.compute_struct_layout(s);
            engine.structs.push(layout);
        }
        engine
    }

    /// Map an Escrow [`Type`] to its Cranelift scalar representation (`None` for zero-sized `void`).
    pub fn clif_type(&self, ty: &Type) -> Option<types::Type> {
        match ty {
            Type::Void => None,
            Type::Bool => Some(types::I8),
            Type::Int => Some(types::I64),
            // Owned heap values (`Buffer`, `string`, `Struct`) and references (`View<T>`, `Edit<T>`)
            // are represented uniformly as machine-width pointers!
            Type::Buffer | Type::String | Type::Struct(_, _) | Type::View(_) | Type::Edit(_) => {
                Some(self.ptr_type)
            }
        }
    }

    /// Size in bytes of a value slot holding `ty` (in stack frames or struct fields).
    pub fn size_of(&self, ty: &Type) -> u32 {
        match ty {
            Type::Void => 0,
            Type::Bool => 1,
            Type::Int => 8,
            Type::Buffer | Type::String | Type::Struct(_, _) | Type::View(_) | Type::Edit(_) => {
                self.ptr_size
            }
        }
    }

    /// Natural alignment in bytes of a value slot holding `ty`.
    pub fn align_of(&self, ty: &Type) -> u32 {
        match ty {
            Type::Void => 1,
            Type::Bool => 1,
            Type::Int => 8,
            Type::Buffer | Type::String | Type::Struct(_, _) | Type::View(_) | Type::Edit(_) => {
                self.ptr_size
            }
        }
    }

    pub fn struct_layout(&self, id: StructId) -> &StructLayout {
        &self.structs[id.0 as usize]
    }

    fn compute_struct_layout(&self, s: &CoreStruct) -> StructLayout {
        let mut offset = 0u32;
        let mut max_align = 1u32;
        let mut fields = Vec::with_capacity(s.fields.len());

        for (fname, fty) in &s.fields {
            let size = self.size_of(fty);
            let align = self.align_of(fty);
            max_align = max_align.max(align);
            offset = align_up(offset, align);
            fields.push(FieldLayout {
                name: fname.clone(),
                ty: fty.clone(),
                offset,
                size,
                align,
            });
            offset += size;
        }

        let total_size = align_up(offset, max_align).max(1);
        StructLayout {
            id: s.id,
            name: s.name.clone(),
            size: total_size,
            align: max_align,
            fields,
        }
    }
}

fn align_up(value: u32, align: u32) -> u32 {
    if align <= 1 {
        value
    } else {
        (value + align - 1) & !(align - 1)
    }
}
