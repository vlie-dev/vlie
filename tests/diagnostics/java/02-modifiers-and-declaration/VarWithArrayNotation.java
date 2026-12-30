//! verdict: javac 27.0.1.1 reject h=8efa3306cb3b3f10 compiler.err.restricted.type.not.allowed.array@2:26
class Foo { void foo() { var x[] = new int[]{1}; } }
                      // ^^^^^^^^^^^^^^^^^^^^^^^ J02003 brackets-after-name
