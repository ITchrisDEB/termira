//! Minimal `bitflags!` replacement (the subset used by the vendored terminal code).

#[macro_export]
macro_rules! bitflags {
    (
        $(#[$outer:meta])*
        $vis:vis struct $Name:ident: $T:ty {
            $( $(#[$inner:meta])* const $Flag:ident = $value:expr; )*
        }
    ) => {
        $(#[$outer])*
        $vis struct $Name($T);

        #[allow(dead_code)]
        impl $Name {
            $( $(#[$inner])* pub const $Flag: $Name = $Name($value); )*
            pub const fn empty() -> Self { $Name(0) }
            pub const fn all() -> Self { $Name(0 $(| $value)*) }
            pub const fn bits(&self) -> $T { self.0 }
            pub const fn from_bits_truncate(b: $T) -> Self { $Name(b & Self::all().0) }
            pub const fn is_empty(&self) -> bool { self.0 == 0 }
            pub const fn contains(&self, o: Self) -> bool { self.0 & o.0 == o.0 }
            pub const fn intersects(&self, o: Self) -> bool { self.0 & o.0 != 0 }
            pub fn insert(&mut self, o: Self) { self.0 |= o.0; }
            pub fn remove(&mut self, o: Self) { self.0 &= !o.0; }
            pub const fn union(self, o: Self) -> Self { $Name(self.0 | o.0) }
            pub const fn difference(self, o: Self) -> Self { $Name(self.0 & !o.0) }
            pub fn toggle(&mut self, o: Self) { self.0 ^= o.0; }
            pub fn set(&mut self, o: Self, on: bool) { if on { self.insert(o) } else { self.remove(o) } }
        }
        impl ::std::ops::BitOr for $Name { type Output = Self; fn bitor(self, r: Self) -> Self { $Name(self.0 | r.0) } }
        impl ::std::ops::BitOrAssign for $Name { fn bitor_assign(&mut self, r: Self) { self.0 |= r.0; } }
        impl ::std::ops::BitAnd for $Name { type Output = Self; fn bitand(self, r: Self) -> Self { $Name(self.0 & r.0) } }
        impl ::std::ops::BitAndAssign for $Name { fn bitand_assign(&mut self, r: Self) { self.0 &= r.0; } }
        impl ::std::ops::BitXor for $Name { type Output = Self; fn bitxor(self, r: Self) -> Self { $Name(self.0 ^ r.0) } }
        impl ::std::ops::BitXorAssign for $Name { fn bitxor_assign(&mut self, r: Self) { self.0 ^= r.0; } }
        impl ::std::ops::Not for $Name { type Output = Self; fn not(self) -> Self { $Name(!self.0 & Self::all().0) } }
        impl ::std::ops::Sub for $Name { type Output = Self; fn sub(self, r: Self) -> Self { $Name(self.0 & !r.0) } }
    };
}
