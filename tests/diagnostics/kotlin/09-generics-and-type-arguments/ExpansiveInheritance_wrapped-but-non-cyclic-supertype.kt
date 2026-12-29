//! verdict: kotlinc 2.4.20 accept h=79bc00afe389623c
//! tests: K09017 wrapped-but-non-cyclic-supertype
//! expect: none
open class Box<T>
class Wrapper<T> : Box<Box<T>>()
