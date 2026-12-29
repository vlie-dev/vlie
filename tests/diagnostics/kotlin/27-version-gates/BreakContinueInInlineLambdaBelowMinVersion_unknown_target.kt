//! language-version: 2.1
//! tests: K27013 unknown-target
//! verdict: kotlinc 2.4.20 reject h=5f898c7f061cd807 UNRESOLVED_REFERENCE@6:9 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@6:35
fun scan(values: IntArray) {
    for (value in values) {
        missing { if (value == 0) break } //~ K06004
        //~^ K19010
    }
}
