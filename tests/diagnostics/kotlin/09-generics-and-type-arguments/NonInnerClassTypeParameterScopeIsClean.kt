//! tests: K09003 non-capturing-member-scope
//! expect: none
class Box<A>
class Outer<Box> {
    class Nested { fun f(x: Box<Int>) {} }
    companion object { fun g(x: Box<Int>) {} }
}
