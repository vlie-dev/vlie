//! verdict: javac 25.0.5 reject h=e414908e9455530c compiler.err.name.clash.same.erasure@2:69
class Holder<T> {} class D { int get(Holder<D> h) { return 0; } int get(Holder<C> h) { return 1; } } class C {}
                                                                 // ^^^ J13009 different-type-arguments
