//! verdict: javac 27.0.1.1 reject h=650cce2cf95bd3ea compiler.err.illegal.combination.of.modifiers@3:26 compiler.err.illegal.combination.of.modifiers@5:27
abstract class Foo {
    abstract static void f();
//           ^^^^^^ J02009 abstract-static-method
    abstract private void g();
//           ^^^^^^^ J02009 abstract-private-method
}
