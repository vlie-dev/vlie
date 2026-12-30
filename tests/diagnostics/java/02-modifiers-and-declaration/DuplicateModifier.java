//! verdict: javac 27.0.1.1 reject h=9130070091bede55 compiler.err.repeated.modifier@2:20
class Foo { public public void f() {} }
                // ^^^^^^ J02008 repeated-on-method
