//! verdict: javac 25.0.5 reject h=092257768aab3986 compiler.err.expected@3:30 compiler.err.expected@4:32
class A {
    void m(Runnable r) { m(()); } //~ J01010 empty-parentheses
    void n() { Runnable r = (()); } //~ J01010
}
