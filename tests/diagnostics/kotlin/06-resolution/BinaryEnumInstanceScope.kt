//! verdict: kotlinc 2.4.20 reject h=7c45b78c85758378 UNRESOLVED_REFERENCE@2:40 UNRESOLVED_REFERENCE@5:30
val invalid = DeprecationLevel.WARNING.entries //~ K06004

enum class Source { A }
val sourceInvalid = Source.A.entries //~ K06004
