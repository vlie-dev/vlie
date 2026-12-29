//! tests: K27009 report-once
//! tests: K27009 nested-type-alias-without-opt-in
//! tests: K27009 below-stable
//! language-version: 2.2
//! verdict: kotlinc 2.4.20 reject h=ac758673a2f6eb01 UNSUPPORTED_FEATURE@7:5
class Box {
    typealias Id = Int //~ K27009 nested-type-alias-without-opt-in
}
