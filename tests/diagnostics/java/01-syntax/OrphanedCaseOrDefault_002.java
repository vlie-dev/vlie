//! verdict: javac 27.0.1.1 reject h=8d6c08ae40ec7704 compiler.err.orphaned@2:29
class Foo { void f(int x) { default: } }
                         // ^^^^^^^ J01076 default-in-block
