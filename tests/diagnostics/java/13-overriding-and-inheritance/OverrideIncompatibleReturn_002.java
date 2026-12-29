//! verdict: javac 27.0.1.1 reject h=ddf602a884a9eed8 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@2:97
class Animal {} class Dog {} class A { Animal make() { return null; } } class B extends A { Dog make() { return null; } }
                                                                                             // ^^^^ J13004 unrelated-return-type
