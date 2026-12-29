//! verdict: kotlinc 2.4.20 accept h=dd4d97f3f16d5e79
//! tests: K09015 top-level-extension-property-type-param
//! expect: none
val <T> List<T>.lastIndexOrZero: Int
    get() = size - 1
