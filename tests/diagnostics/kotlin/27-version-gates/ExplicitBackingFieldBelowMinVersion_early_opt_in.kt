//! tests: K27014 early-opt-in
//! language-version: 2.3
//! options: -Xexplicit-backing-fields
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e442ba6fa8bfd2da
class Names {
    val all: Any
        field = "none"
}
