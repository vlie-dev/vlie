//! verdict: javac 27.0.1.1 reject h=fcf25782d520b5ec compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@2:73
interface A { default void m() {} } interface B { default void m() {} } class C implements A, B {}
                                                                     // ^^^^^^^ J13010 unrelated-defaults
