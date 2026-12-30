//! tests: K09002 non-capturing-member-scope
class Box<A>
class Outer<Box> {
    class Nested { fun f(x: Box<Int, String>) {} } //~ K09002
    companion object { fun g(x: Box<Int, String>) {} } //~ K09002
}
