//! verdict: javac 27.0.1.1 reject h=7e4ec93ad60ebf61 compiler.err.qualified.new.of.static.class@5:19 compiler.err.illegal.qual.not.icls@5:36
class Outer {
    static class Node {}
    Outer other;
    Object node = other.new Node() {};
//~^ J07004 anonymous-class-of-static-member-class
}
