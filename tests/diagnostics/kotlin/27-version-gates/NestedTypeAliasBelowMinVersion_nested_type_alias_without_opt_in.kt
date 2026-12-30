//! tests: K27009 report-once
//! tests: K27009 nested-type-alias-without-opt-in
//! tests: K27009 below-stable
//! language-version: 2.2
//! verdict: kotlinc 2.5.0 reject h=a7553bc0d1610976 UNSUPPORTED_FEATURE@7:5
class Box {
    typealias Id = Int //~ K27009 nested-type-alias-without-opt-in
}
