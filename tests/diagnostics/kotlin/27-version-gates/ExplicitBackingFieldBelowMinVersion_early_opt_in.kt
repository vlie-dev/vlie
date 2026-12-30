//! tests: K27014 early-opt-in
//! language-version: 2.3
//! options: -Xexplicit-backing-fields
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=9b152b1360bf0d4f
class Names {
    val all: Any
        field = "none"
}
