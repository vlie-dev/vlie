//! language-version: 2.2
fun f(flag: Boolean): Int =
    if (flag) return 5 else 0 //~ K20002 explicit-return
