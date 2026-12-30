//! tests: K27014 report-once
//! tests: K27014 backing-field-without-opt-in
//! tests: K27014 below-stable
//! language-version: 2.3
//! verdict: kotlinc 2.5.0 reject h=2608eeb3207f9b8d UNSUPPORTED_FEATURE@8:9
class Names {
    val all: Any
        field = "none" //~ K27014 backing-field-without-opt-in
}
