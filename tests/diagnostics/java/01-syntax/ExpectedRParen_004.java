//! verdict: javac 25.0.5 reject h=14e0c576b5f4ddd4 compiler.err.expected2@2:31
class Foo { void bar() { foo(1; } void foo(int x) {} }
//                            ^ J01002 call-arguments
