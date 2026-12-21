//! verdict: javac 25.0.5 reject h=185cc2c23c35078e compiler.err.qualified.new.of.static.class@5:20
class Outer {
    static class Node {}
    Outer o;
    void build() { o.new Node(); }
                // ^^^^^^^^^^^^ J07004 static-member-class
}
