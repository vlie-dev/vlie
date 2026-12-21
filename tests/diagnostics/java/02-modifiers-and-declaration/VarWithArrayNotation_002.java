//! verdict: javac 25.0.5 reject h=f65d82f087bca85e compiler.err.restricted.type.not.allowed.array@2:26
class Foo { void bar() { var s[] = new String[]{"a"}; } }
                      // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J02003 brackets-after-name
