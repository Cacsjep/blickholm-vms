//! Turns the list of faults into the enum and its texts, so that a row is written once.

/// `Name { field: Type } => "code", Again, "sentence with {field}";`
///
/// `every` exists in tests only: one example of each variant, so no row can be left out.
macro_rules! faults {
    ($(
        $(#[$note:meta])*
        $name:ident $({ $($field:ident: $kind:ty),+ $(,)? })?
            => $code:literal, $again:ident, $sentence:literal;
    )+) => {
        /// Everything that can go wrong with a device, with the values its sentence needs. A
        /// value the device did not give is `None` and reads "not known".
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum Fault {
            $( $(#[$note])* $name $({ $($field: $kind),+ })?, )+
        }

        impl Fault {
            /// What a page looks its text up by. A released code never changes its meaning.
            pub fn code(&self) -> &'static str {
                match self {
                    $( Self::$name { .. } => $code, )+
                }
            }

            /// When it makes sense to try again.
            pub fn again(&self) -> Again {
                match self {
                    $( Self::$name { .. } => Again::$again, )+
                }
            }

            pub(super) fn template(&self) -> &'static str {
                match self {
                    $( Self::$name { .. } => $sentence, )+
                }
            }

            pub(super) fn values(&self) -> Values {
                match self {
                    $( Self::$name $({ $($field),+ })? => {
                        vec![$($((
                            stringify!($field).trim_start_matches("r#"),
                            $field.shown(),
                        )),+)?]
                    } )+
                }
            }

            #[cfg(test)]
            pub(crate) fn every() -> Vec<Self> {
                use super::value::Example;
                vec![$( Self::$name $({ $($field: <$kind>::example()),+ })? ),+]
            }
        }
    };
}
