//! verdict: javac 25.0.5 reject h=f9742f5f072b332b compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@2:121
interface Greeter { default String greet() { return "a"; } } interface Namer { default String greet() { return "b"; } } class Person implements Greeter, Namer {}
                                                                                                                     // ^^^^^^^^^^^^ J13010 unrelated-defaults
