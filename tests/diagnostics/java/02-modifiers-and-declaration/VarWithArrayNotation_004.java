//! verdict: javac 27.0.1.1 reject h=89bca8251819e643 compiler.err.restricted.type.not.allowed.array@2:26
class Foo { void foo() { var[] x = new int[]{1}; } }
                      // ^^^^^ J02003 var-array-element-type
