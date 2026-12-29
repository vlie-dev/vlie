//! varies: top-level class member record
//! verdict: javac 27.0.1.1 reject h=827575c9679fd287 compiler.err.qualified.new.of.static.class@3:52
class Outer { record Node() {} Outer o; void f() { o.new Node(); } }
                                                // ^^^^^^^^^^^^ J07004 implicitly-static-record
