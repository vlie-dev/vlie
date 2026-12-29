//! verdict: javac 27.0.1.1 reject h=449de0d106f386ac compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@2:105
class Base {} class Sub extends Base {} class A { Sub get() { return null; } } class B extends A { Base get() { return null; } }
                                                                                                     // ^^^ J13004 supertype-of-overridden-return
